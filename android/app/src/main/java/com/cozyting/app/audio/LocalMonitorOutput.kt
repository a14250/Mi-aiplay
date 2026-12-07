package com.cozyting.app.audio

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTrack
import com.cozyting.app.diag.AppLog

/**
 * 手机本机同步出声（本地监听）。
 *
 * 采集到的 48 kHz / PCM16 / 立体声 interleaved 数据在交给 AAC 编码器的同一条链路上旁路一份到这里，
 * 由手机自己的扬声器/听筒播出，因此不依赖 MiPlay 协议、不需要重编 native 层。
 *
 * 两种用途：
 * - [Mode.FULL]：手机播放整条节目（中置/全轨），与音箱一起出声；
 * - [Mode.LOW]：手机只播 100 Hz 以下低频，把手机当作「.1」低音单元，与两只音箱组成 2.1。
 *
 * 对齐：音箱侧在 `playback_delay_us`（默认 800–1000 ms，由网络频段自动推断）之后才出声，
 * 手机侧几乎零延迟，所以启动前先写入 `delay - phoneLatency` 的静音做时间垫片，让两边起点接近。
 * 手机与音箱是两条独立时钟，长播会缓慢漂移（几十 ms 级），不做持续校正。
 */
class LocalMonitorOutput(
    private val sampleRate: Int = 48_000,
    private val level: Float = 0.7f,
) {
    enum class Mode { OFF, FULL, LOW }

    private var track: AudioTrack? = null
    private var mode: Mode = Mode.OFF
    private var started = false

    // 二阶低通（Butterworth，Q=0.7071）状态，用于 LOW 模式
    private var b0 = 0f
    private var b1 = 0f
    private var b2 = 0f
    private var a1 = 0f
    private var a2 = 0f
    private var x1 = 0f
    private var x2 = 0f
    private var y1 = 0f
    private var y2 = 0f
    private var gain = 1f

    val isRunning: Boolean
        get() = track != null

    /**
     * @param delayMs 与投送使用同一 `delay`（毫秒）：音箱出声被延后这么多，手机侧需要等量的垫片
     */
    fun start(mode: Mode, delayMs: Int, cutoffHz: Float = 100f): Boolean {
        if (mode == Mode.OFF) return false
        close()
        val minBuf = AudioTrack.getMinBufferSize(
            sampleRate,
            AudioFormat.CHANNEL_OUT_STEREO,
            AudioFormat.ENCODING_PCM_16BIT,
        )
        if (minBuf <= 0) {
            AppLog.w(TAG, "AudioTrack unavailable: minBuf=$minBuf")
            return false
        }
        val bufBytes = maxOf(minBuf, sampleRate / 10 * 4) // ≥100 ms
        val t = try {
            AudioTrack.Builder()
                .setAudioAttributes(
                    AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_MEDIA)
                        .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                        .build(),
                )
                .setAudioFormat(
                    AudioFormat.Builder()
                        .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                        .setSampleRate(sampleRate)
                        .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO)
                        .build(),
                )
                .setTransferMode(AudioTrack.MODE_STREAM)
                .setBufferSizeInBytes(bufBytes)
                .build()
        } catch (e: Exception) {
            AppLog.w(TAG, "AudioTrack build failed: $e")
            return false
        }
        if (t.state != AudioTrack.STATE_INITIALIZED) {
            runCatching { t.release() }
            return false
        }
        this.mode = mode
        if (mode == Mode.LOW) configureLowPass(cutoffHz)
        this.gain = level
        resetLowPassState()
        // 用静音垫片把手机侧推迟到与音箱相近的起点（手机扬声器本身还有约 30–45 ms 输出延迟）
        val padMs = (delayMs - PHONE_LATENCY_MS).coerceIn(0, 3000)
        if (padMs > 0) writeSilence(t, padMs)
        runCatching {
            t.play()
        }.onFailure {
            AppLog.w(TAG, "AudioTrack play failed: $it")
            runCatching { t.release() }
            return false
        }
        track = t
        started = true
        AppLog.i(TAG, "local monitor on mode=$mode delay=${delayMs}ms pad=${padMs}ms level=$level")
        return true
    }

    /** 采集线程回调：非阻塞写入，缓冲满时直接丢帧，绝不阻塞采集。 */
    fun write(buf: ByteArray, len: Int) {
        val t = track ?: return
        if (!started) return
        val out: ByteArray
        val outLen: Int
        when (mode) {
            Mode.OFF -> return
            Mode.FULL -> if (gain >= 0.999f) { out = buf; outLen = len } else { out = scale(buf, len, gain); outLen = out.size }
            Mode.LOW -> { out = lowPassMono(buf, len); outLen = out.size }
        }
        val written = runCatching {
            t.write(out, 0, outLen, AudioTrack.WRITE_NON_BLOCKING)
        }.getOrDefault(0)
        if (written < outLen) droppedBytes += (outLen - written).toLong()
    }

    fun pause() {
        val t = track ?: return
        runCatching { t.pause() }
    }

    fun resume() {
        val t = track ?: return
        runCatching { t.play() }
    }

    fun close() {
        val t = track
        track = null
        started = false
        if (t != null) {
            runCatching { t.pause() }
            runCatching { t.flush() }
            runCatching { t.stop() }
            runCatching { t.release() }
            AppLog.i(TAG, "local monitor off (dropped=${droppedBytes}B)")
        }
        droppedBytes = 0
    }

    private fun writeSilence(t: AudioTrack, padMs: Int) {
        val chunk = ByteArray(4096)
        var remaining = padMs * sampleRate / 1000 * 4
        while (remaining > 0) {
            val n = minOf(remaining, chunk.size)
            runCatching { t.write(chunk, 0, n) }
            remaining -= n
        }
    }

    private fun scale(buf: ByteArray, len: Int, g: Float): ByteArray {
        val out = ByteArray(len)
        var i = 0
        while (i + 1 < len) {
            val s = readShort(buf, i)
            writeShort(out, i, (s * g).toInt().coerceIn(-32768, 32767))
            i += 2
        }
        return out
    }

    /** 立体声下混为单声道 → 二阶低通 → 复制回左右两个声道（手机作为 .1 低频单元）。 */
    private fun lowPassMono(buf: ByteArray, len: Int): ByteArray {
        val out = ByteArray(len)
        var i = 0
        while (i + 3 < len) {
            val l = readShort(buf, i).toFloat()
            val r = readShort(buf, i + 2).toFloat()
            val x = (l + r) * 0.5f
            val y = b0 * x + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2
            x2 = x1; x1 = x
            y2 = y1; y1 = y
            val v = (y * gain).toInt().coerceIn(-32768, 32767)
            writeShort(out, i, v)
            writeShort(out, i + 2, v)
            i += 4
        }
        return out
    }

    private fun configureLowPass(cutoffHz: Float) {
        val w0 = 2.0 * Math.PI * cutoffHz / sampleRate
        val alpha = Math.sin(w0) / (2.0 * (1.0 / Math.sqrt(2.0)))
        val cosW = Math.cos(w0)
        val a0 = 1.0 + alpha
        b0 = ((1.0 - cosW) / 2.0 / a0).toFloat()
        b1 = ((1.0 - cosW) / a0).toFloat()
        b2 = b0
        a1 = (-2.0 * cosW / a0).toFloat()
        a2 = ((1.0 - alpha) / a0).toFloat()
    }

    private fun resetLowPassState() {
        x1 = 0f; x2 = 0f; y1 = 0f; y2 = 0f
    }

    private fun readShort(b: ByteArray, i: Int): Int =
        ((b[i].toInt() and 0xff) or (b[i + 1].toInt() shl 8)).toShort().toInt()

    private fun writeShort(b: ByteArray, i: Int, v: Int) {
        b[i] = (v and 0xff).toByte()
        b[i + 1] = ((v shr 8) and 0xff).toByte()
    }

    companion object {
        private const val TAG = "LocalMonitor"
        /** 手机扬声器链路自身约 30–45 ms 的输出延迟，垫片里先扣掉 */
        const val PHONE_LATENCY_MS = 40
    }

    private var droppedBytes = 0L

    /** 供设置页/状态卡展示，避免 UI 误以为一直有声。 */
    fun statsLine(): String = "本地监听 mode=$mode dropped=${droppedBytes}B"
}

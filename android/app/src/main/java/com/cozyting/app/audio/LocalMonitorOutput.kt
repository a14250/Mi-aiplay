package com.cozyting.app.audio

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import com.cozyting.app.diag.AppLog
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/**
 * 手机本机同步出声（本地监听 / 2.1 的低频单元）。
 *
 * 采集到的 48 kHz / PCM16 / 立体声 PCM 在交给 AAC 编码器的同一条链路上旁路一份进来。
 *
 * 同步策略（闭环，不是固定垫片）：
 * - 内部维护环形缓冲 + 独立喂送线程，喂送线程按 AudioTrack 的播放节奏取数据（阻塞写天然限速）；
 * - 每秒统计「已写入轨道未播出的帧 + 环形缓冲待播的帧」= 端点总缓冲 = 手机侧相对采集时刻的真实延迟；
 * - 与该投送的目标延迟（音箱侧 playback_delay）比较，超过 ±25 ms 时按每轮 ≤10 ms 的步长
 *   补静音（手机太早）或丢帧（手机太晚），连续微调而不是一次性大跳，避免可听爆点。
 */
class LocalMonitorOutput(
    private val sampleRate: Int = 48_000,
) {
    enum class Mode { OFF, FULL, LOW }

    private var track: AudioTrack? = null
    private var mode: Mode = Mode.OFF
    @Volatile private var running = false
    /** 音频增益固定 1.0：响度由系统媒体音量（STREAM_MUSIC）决定，应用内不再衰减。 */
    private val gain: Float = 1f
    private var feeder: Thread? = null

    private val capBytes = sampleRate * 3 * 4
    private val ring = ByteArray(capBytes)
    private var head = 0
    private var tail = 0
    private val lock = ReentrantLock()
    private var writtenFrames = 0L
    private var droppedBytes = 0L

    private var b0 = 0f
    private var b1 = 0f
    private var b2 = 0f
    private var a1 = 0f
    private var a2 = 0f
    private var x1 = 0f
    private var x2 = 0f
    private var y1 = 0f
    private var y2 = 0f

    @Volatile private var targetMs: Int = 1000

    /** 最近一次测得的手机侧真实缓冲延迟（毫秒）；未测得为 -1。 */
    @Volatile var measuredLatencyMs: Int = -1
        private set

    @Volatile var correctedMs: Int = 0
        private set

    val isRunning: Boolean
        get() = track != null

    fun start(mode: Mode, delayMs: Int, levelPct: Int, cutoffHz: Float = 100f): Boolean {
        if (mode == Mode.OFF) return false
        close()
        val minBuf = AudioTrack.getMinBufferSize(
            sampleRate,
            AudioFormat.CHANNEL_OUT_STEREO,
            AudioFormat.ENCODING_PCM_16BIT,
        )
        if (minBuf <= 0) {
            AppLog.w(TAG, "AudioTrack unavailable minBuf=$minBuf")
            return false
        }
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
                .setBufferSizeInBytes(maxOf(minBuf, sampleRate / 10 * 4))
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
        // 满幅输出，响度由系统媒体音量控制
        if (mode == Mode.LOW) configureLowPass(cutoffHz)
        resetLowPass()
        targetMs = delayMs.coerceIn(0, 3000)
        measuredLatencyMs = -1
        correctedMs = 0
        droppedBytes = 0
        writtenFrames = 0
        lock.withLock { head = 0; tail = 0 }
        // 先灌一段静音，让手机侧一开始就欠着音箱那部分延迟
        val padBytes = minOf(capBytes / 2, targetMs * BYTES_PER_MS)
        if (padBytes > 0) pushSilence(padBytes)
        runCatching { t.play() }.onFailure {
            AppLog.w(TAG, "AudioTrack play failed: $it")
            runCatching { t.release() }
            return false
        }
        track = t
        running = true
        feeder = Thread({ feederLoop(t) }, "local-monitor").apply {
            isDaemon = true
            start()
        }
        AppLog.i(TAG, "local monitor on mode=$mode target=${targetMs}ms level=$levelPct")
        return true
    }

    /** 运行期改目标延迟：跟随音箱侧实测端到端延迟，闭环会在若干秒内收敛。 */
    fun setTargetMs(ms: Int) {
        val v = ms.coerceIn(120, 3000)
        if (v == targetMs) return
        val delta = v - targetMs
        targetMs = v
        if (delta > 0) {
            pushSilence(minOf(delta * BYTES_PER_MS, capBytes / 4))
        } else {
            dropBytes(minOf(-delta * BYTES_PER_MS, capBytes / 4))
        }
        AppLog.i(TAG, "target <- ${v}ms (delta=$delta)")
    }

    /** 兼容旧调用：音量已在系统媒体流上处理，这里不再做增益。 */
    fun setLevel(levelPct: Int) {
        // no-op：见 CastService 的 setStreamVolume 控制
    }

    fun pause() { runCatching { track?.pause() } }

    fun resume() { runCatching { track?.play() } }

    fun close() {
        val t = track
        track = null
        running = false
        feeder?.let { runCatching { it.join(400) } }
        feeder = null
        if (t != null) {
            runCatching { t.pause() }
            runCatching { t.flush() }
            runCatching { t.stop() }
            runCatching { t.release() }
            AppLog.i(TAG, "local monitor off measured=${measuredLatencyMs}ms corrected=${correctedMs}ms")
        }
    }

    /** 采集线程调用：只做格式处理 + 入环，绝不阻塞采集。 */
    fun write(buf: ByteArray, len: Int) {
        if (!running) return
        when (mode) {
            Mode.OFF -> return
            Mode.FULL -> if (gain >= 0.999f) push(buf, len) else push(scale(buf, len, gain), len)
            Mode.LOW -> {
                val p = lowPassMono(buf, len)
                push(p, p.size)
            }
        }
    }

    private fun push(src: ByteArray, len: Int) {
        if (len <= 0) return
        lock.withLock {
            val used = tail - head
            val free = capBytes - used
            val n = minOf(len, free)
            var off = 0
            while (off < n) {
                val at = (head + used + off) % capBytes
                val chunk = minOf(n - off, capBytes - at)
                System.arraycopy(src, off, ring, at, chunk)
                off += chunk
            }
            tail += n
            if (free < len) droppedBytes += (len - free).toLong()
        }
    }

    private fun pushSilence(bytes: Int) {
        lock.withLock {
            val free = capBytes - (tail - head)
            val n = minOf(bytes, free)
            var i = 0
            while (i < n) {
                val at = (head + (tail - head) + i) % capBytes
                val chunk = minOf(n - i, capBytes - at)
                java.util.Arrays.fill(ring, at, at + chunk, 0)
                i += chunk
            }
            tail += n
        }
    }

    private fun dropBytes(n: Int) {
        lock.withLock { head = minOf(tail, head + n) }
    }

    private fun availableBytes(): Int = lock.withLock { tail - head }

    private fun readBytes(dst: ByteArray, max: Int): Int = lock.withLock {
        val avail = tail - head
        val n = minOf(avail, max)
        if (n <= 0) return@withLock 0
        var off = 0
        while (off < n) {
            val at = (head + off) % capBytes
            val chunk = minOf(n - off, capBytes - at)
            System.arraycopy(ring, at, dst, off, chunk)
            off += chunk
        }
        head += n
        n
    }

    private fun feederLoop(t: AudioTrack) {
        val chunk = ByteArray(4096)
        var lastCheck = System.nanoTime()
        while (running) {
            val n = readBytes(chunk, chunk.size)
            if (n <= 0) {
                Thread.sleep(5)
            } else {
                val w = runCatching { t.write(chunk, 0, n) }.getOrDefault(0)
                if (w > 0) writtenFrames += w / 4L
            }
            val now = System.nanoTime()
            if (now - lastCheck >= 1_000_000_000L) {
                lastCheck = now
                val headPos = runCatching { t.playbackHeadPosition.toLong() }.getOrDefault(0)
                val queuedInTrack = (writtenFrames - headPos).coerceAtLeast(0)
                val ringFrames = availableBytes() / 4L
                val totalMs = ((queuedInTrack + ringFrames) * 1000L / sampleRate).toInt()
                measuredLatencyMs = totalMs
                val err = targetMs - totalMs
                if (err > SYNC_TOLERANCE_MS) {
                    val addMs = minOf(kotlin.math.max(SYNC_STEP_MS, err / 4), err)
                    pushSilence(addMs * BYTES_PER_MS)
                    correctedMs += addMs
                } else if (err < -SYNC_TOLERANCE_MS) {
                    val cutMs = minOf(kotlin.math.max(SYNC_STEP_MS, -err / 4), -err)
                    dropBytes(cutMs * BYTES_PER_MS)
                    correctedMs -= cutMs
                }
                AppLog.i(TAG, "sync measured=${totalMs}ms target=${targetMs}ms err=${err}ms corrected=${correctedMs}ms")
            }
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

    private fun resetLowPass() {
        x1 = 0f; x2 = 0f; y1 = 0f; y2 = 0f
    }

    private fun readShort(b: ByteArray, i: Int): Int =
        ((b[i].toInt() and 0xff) or (b[i + 1].toInt() shl 8)).toShort().toInt()

    private fun writeShort(b: ByteArray, i: Int, v: Int) {
        b[i] = (v and 0xff).toByte()
        b[i + 1] = ((v shr 8) and 0xff).toByte()
    }

    fun statsLine(): String =
        "本地监听 mode=$mode 延迟=${measuredLatencyMs}ms 目标=${targetMs}ms 补偿=${correctedMs}ms 丢弃=${droppedBytes}B"

    companion object {
        private const val TAG = "LocalMonitor"
        /** 48 kHz / PCM16 / 立体声 = 192 字节每毫秒 */
        private const val BYTES_PER_MS = 192
        private const val SYNC_TOLERANCE_MS = 25
        private const val SYNC_STEP_MS = 10
    }
}

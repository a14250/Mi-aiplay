package com.cozyting.app

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import com.cozyting.app.diag.AppLog

/**
 * AAC-LC 48 kHz 立体声编码器；每输入 1024 帧 PCM 产出一个原始 AU（不含 ADTS）。
 *
 * 码率可配置（默认 256 kbps）：MiPlay 协议固定 `AAC0000000100`（AAC-LC / 48 kHz / 立体声），
 * 因此这里只调整 `KEY_BIT_RATE`，不改采样率 / 声道 / Profile——改这些会让音箱侧协商失败。
 *
 * ## 稳定性（0.9.20）
 * 1. **输入饥饿不再静默丢帧**：拿不到输入缓冲时先重试，仍失败则用一帧静音顶上去。
 *    以前是直接把这段 PCM 丢掉，时间线（按已入帧数推进）因此比真实时间短，
 *    丢的帧越多累计偏移越大——播几首歌之后就会出现「越播越对不上、一段段跳」。
 * 2. **编码器自愈**：连续多次拿不到缓冲 / 长时间无输出，判定 MediaCodec 卡死，
 *    原地重建编码器，避免卡到只能重开投送。
 * 3. `onAu` 现在跑在独立编码线程上，允许阻塞，不会把采集线程顶住。
 */
class AacEncoder(
    private val onAu: (ByteArray) -> Unit,
    bitrateKbps: Int = DEFAULT_BITRATE_KBPS,
) {
    /** 本次编码器实际生效码率（kbps）。 */
    val bitrateKbps: Int = bitrateKbps.coerceIn(MIN_BITRATE_KBPS, MAX_BITRATE_KBPS)

    private var codec: MediaCodec = newCodec()
    private val info = MediaCodec.BufferInfo()
    private var frames = 0L
    private var lastOutputAt = System.currentTimeMillis()

    /** 已产出的 AU 条数。 */
    var produced = 0L
        private set

    /** 用静音补帧的次数（诊断用）。 */
    var silentSubstitutions = 0L
        private set

    /** 编码器重建次数（诊断用）。 */
    var codecResets = 0
        private set

    /** 连续拿不到输入缓冲的计数，用于判定卡死。 */
    private var consecutiveInputMiss = 0

    /** 一帧静音（1024 帧 × 立体声 × 16bit），补帧时复用，不额外分配。 */
    private val silence = ByteArray(FRAME_BYTES)

    fun encode(pcm: ByteArray, len: Int) {
        if (len <= 0) return
        val fed = feedOnce(pcm, len)
        if (!fed) {
            consecutiveInputMiss++
            // 重试一次（编码线程允许短暂阻塞），仍失败则用静音保住时间线。
            if (!feedOnce(pcm, len)) {
                silentSubstitutions++
                if (silentSubstitutions % 50 == 1L) {
                    AppLog.w(
                        TAG,
                        "编码器输入饥饿，已用静音补帧 x$silentSubstitutions（累计补 ${silentSubstitutions * AU_MS}ms）",
                    )
                }
                feedOnce(silence, silence.size)
            }
        } else {
            consecutiveInputMiss = 0
        }
        drain()
        maybeRecover()
    }

    /** 写入一帧；成功返回 true。 */
    private fun feedOnce(pcm: ByteArray, len: Int): Boolean {
        val n = minOf(len, FRAME_BYTES, pcm.size)
        if (n <= 0) return false
        val inIdx = runCatching { codec.dequeueInputBuffer(INPUT_TIMEOUT_US) }.getOrDefault(-1)
        if (inIdx < 0) return false
        return runCatching {
            val buf = codec.getInputBuffer(inIdx)!!
            buf.clear()
            buf.put(pcm, 0, minOf(n, buf.capacity()))
            codec.queueInputBuffer(inIdx, 0, minOf(n, buf.capacity()), frames * 1_000_000 / SAMPLE_RATE, 0)
            frames += n / 4
            true
        }.getOrElse { false }
    }

    private fun drain() {
        while (true) {
            val out = runCatching { codec.dequeueOutputBuffer(info, 0) }.getOrDefault(-1)
            if (out < 0) break
            if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG == 0 && info.size > 0) {
                val b = ByteArray(info.size)
                codec.getOutputBuffer(out)!!.apply { position(info.offset); get(b) }
                produced++
                lastOutputAt = System.currentTimeMillis()
                onAu(b)
            }
            runCatching { codec.releaseOutputBuffer(out, false) }
        }
    }

    /** 长时间拿不到输入缓冲，或长时间没有任何输出 → 判定卡死，重建编码器。 */
    private fun maybeRecover() {
        val now = System.currentTimeMillis()
        val noOutputFor = now - lastOutputAt
        if (consecutiveInputMiss < WEDGED_INPUT_MISS && noOutputFor < WEDGED_NO_OUTPUT_MS) return
        AppLog.w(
            TAG,
            "编码器疑似卡死（连续未拿到输入 $consecutiveInputMiss 次，${noOutputFor}ms 无输出），重建",
        )
        runCatching { codec.stop() }
        runCatching { codec.release() }
        codec = newCodec()
        info.set(0, 0, -1, 0)
        consecutiveInputMiss = 0
        lastOutputAt = System.currentTimeMillis()
        codecResets++
    }

    private fun newCodec(): MediaCodec {
        val f = MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, SAMPLE_RATE, CHANNELS).apply {
            setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectLC)
            setInteger(MediaFormat.KEY_BIT_RATE, bitrateKbps * 1000)
            setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, FRAME_BYTES)
        }
        return MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_AUDIO_AAC).apply {
            configure(f, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            start()
        }
    }

    fun release() {
        runCatching { codec.stop() }
        runCatching { codec.release() }
    }

    companion object {
        private const val TAG = "AacEncoder"
        const val SAMPLE_RATE = 48_000
        const val CHANNELS = 2
        const val DEFAULT_BITRATE_KBPS = 256
        const val MIN_BITRATE_KBPS = 96
        const val MAX_BITRATE_KBPS = 320
        /** 一帧 1024 帧 × 2ch × 16bit。 */
        const val FRAME_BYTES = 4096
        /** 单帧时长（ms），仅用于日志换算。 */
        const val AU_MS = 21
        /** 等输入缓冲的上限：一个多帧周期，够编码线程排队。 */
        private const val INPUT_TIMEOUT_US = 30_000L
        /** 连续这么多次拿不到输入缓冲，判定编码器卡死。 */
        private const val WEDGED_INPUT_MISS = 44
        /** 或连续这么久没有任何输出。 */
        private const val WEDGED_NO_OUTPUT_MS = 3_000L
    }
}
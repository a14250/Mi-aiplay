package com.cozyting.app

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat

/**
 * AAC-LC 48 kHz 立体声编码器；每输入 1024 帧 PCM 产出一个原始 AU（不含 ADTS）。
 *
 * 码率可配置（默认 256 kbps）：MiPlay 协议固定 `AAC 00000001 00`（AAC-LC / 48 kHz / 立体声），
 * 因此这里只调整 `KEY_BIT_RATE`，不改采样率 / 声道 / Profile——改这些会让音箱侧协商失败。
 */
class AacEncoder(
    private val onAu: (ByteArray) -> Unit,
    bitrateKbps: Int = DEFAULT_BITRATE_KBPS,
) {
    /** 本次编码器实际生效码率（kbps）。 */
    val bitrateKbps: Int = bitrateKbps.coerceIn(MIN_BITRATE_KBPS, MAX_BITRATE_KBPS)

    private val codec: MediaCodec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_AUDIO_AAC).apply {
        val f = MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, SAMPLE_RATE, CHANNELS).apply {
            setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectLC)
            setInteger(MediaFormat.KEY_BIT_RATE, this@AacEncoder.bitrateKbps * 1000)
            setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, 1024 * 4 * 2)
        }
        configure(f, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        start()
    }
    private val info = MediaCodec.BufferInfo()
    private var frames = 0L
    var produced = 0L
        private set

    fun encode(pcm: ByteArray, len: Int) {
        val inIdx = codec.dequeueInputBuffer(20_000)
        if (inIdx >= 0) {
            codec.getInputBuffer(inIdx)!!.apply { clear(); put(pcm, 0, len) }
            codec.queueInputBuffer(inIdx, 0, len, frames * 1_000_000 / SAMPLE_RATE, 0)
            frames += len / 4
        }
        drain()
    }

    private fun drain() {
        while (true) {
            val out = codec.dequeueOutputBuffer(info, 0)
            if (out < 0) break
            if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG == 0 && info.size > 0) {
                val b = ByteArray(info.size)
                codec.getOutputBuffer(out)!!.apply { position(info.offset); get(b) }
                produced++
                onAu(b)
            }
            codec.releaseOutputBuffer(out, false)
        }
    }

    fun release() {
        runCatching { codec.stop() }
        codec.release()
    }

    companion object {
        const val SAMPLE_RATE = 48_000
        const val CHANNELS = 2
        const val DEFAULT_BITRATE_KBPS = 256
        const val MIN_BITRATE_KBPS = 96
        const val MAX_BITRATE_KBPS = 320
    }
}

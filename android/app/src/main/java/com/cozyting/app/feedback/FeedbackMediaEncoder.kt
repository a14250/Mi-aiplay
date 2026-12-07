package com.cozyting.app.feedback

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.Build
import android.util.Base64
import java.io.ByteArrayOutputStream
import kotlin.math.max
import kotlin.math.roundToInt

/**
 * 反馈截图压缩：多档缩边 + JPEG 质量回退，对齐边缘网关单张约 450KB 上限。
 * 高分辨率 / HEIC 截图在单档 1600px 下也可能压不进上限，必须继续降边长。
 */
object FeedbackMediaEncoder {
    private val EDGE_STEPS = intArrayOf(1600, 1280, 1024, 800, 640)
    private const val MAX_BYTES = 450 * 1024

    fun encode(context: Context, uri: Uri): FeedbackClient.MediaItem? {
        val decoded = decodeBitmap(context, uri) ?: return null
        try {
            for (edge in EDGE_STEPS) {
                val scaled = scaleToMaxEdge(decoded, edge)
                try {
                    val jpeg = compressJpeg(scaled, MAX_BYTES) ?: continue
                    return FeedbackClient.MediaItem(
                        contentType = "image/jpeg",
                        dataBase64 = Base64.encodeToString(jpeg, Base64.NO_WRAP),
                    )
                } finally {
                    if (scaled !== decoded) {
                        scaled.recycle()
                    }
                }
            }
            return null
        } finally {
            decoded.recycle()
        }
    }

    private fun decodeBitmap(context: Context, uri: Uri): Bitmap? {
        val resolver = context.contentResolver
        if (Build.VERSION.SDK_INT >= 28) {
            val viaDecoder = runCatching {
                val source = ImageDecoder.createSource(resolver, uri)
                ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
                    decoder.isMutableRequired = false
                    decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                    val longest = max(info.size.width, info.size.height)
                    val target = EDGE_STEPS.first()
                    if (longest > target) {
                        val sample = max(1, longest / target)
                        decoder.setTargetSampleSize(sample)
                    }
                }
            }.getOrNull()
            if (viaDecoder != null) return viaDecoder
        }

        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        resolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, bounds) }
            ?: return null
        if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null

        var sample = 1
        while (max(bounds.outWidth / sample, bounds.outHeight / sample) > EDGE_STEPS.first() * 2) {
            sample *= 2
        }
        val decodeOpts = BitmapFactory.Options().apply {
            inSampleSize = sample
            inPreferredConfig = Bitmap.Config.ARGB_8888
        }
        return resolver.openInputStream(uri)?.use {
            BitmapFactory.decodeStream(it, null, decodeOpts)
        }
    }

    private fun scaleToMaxEdge(src: Bitmap, maxEdge: Int): Bitmap {
        val longest = max(src.width, src.height)
        if (longest <= maxEdge) return src
        val ratio = maxEdge.toFloat() / longest.toFloat()
        val tw = max(1, (src.width * ratio).roundToInt())
        val th = max(1, (src.height * ratio).roundToInt())
        return Bitmap.createScaledBitmap(src, tw, th, true)
    }

    private fun compressJpeg(bitmap: Bitmap, maxBytes: Int): ByteArray? {
        var quality = 88
        while (quality >= 28) {
            val out = ByteArrayOutputStream()
            if (!bitmap.compress(Bitmap.CompressFormat.JPEG, quality, out)) {
                return null
            }
            val bytes = out.toByteArray()
            if (bytes.size <= maxBytes) return bytes
            quality -= 8
        }
        return null
    }
}

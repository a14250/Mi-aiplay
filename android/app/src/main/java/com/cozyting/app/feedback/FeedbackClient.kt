package com.cozyting.app.feedback

import com.cozyting.app.diag.DeviceEnvInfo
import org.json.JSONArray
import org.json.JSONObject
import java.io.BufferedReader
import java.io.InputStreamReader
import java.net.HttpURLConnection
import java.net.URL
import java.nio.charset.StandardCharsets

/**
 * 用户主动反馈上报客户端：仅 POST 到 Cloudflare 边缘网关，不落本地账号体系。
 * 设备字段与 [DeviceEnvInfo] 对齐，供 Issue 正文展示商品名与 OEM ROM。
 * 网关以 `feedback_id` 建一包资源（meta / logs / media），并与 GitHub Issue 双向可追溯。
 */
object FeedbackClient {

    data class MediaItem(
        val contentType: String,
        val dataBase64: String,
    )

    data class Payload(
        val category: String,
        val description: String,
        val env: DeviceEnvInfo,
        val logs: String?,
        val media: List<MediaItem> = emptyList(),
    )

    sealed class Result {
        data class Ok(
            val issueNumber: Int?,
            val htmlUrl: String?,
            val feedbackId: String?,
            val packUrl: String?,
            val logsUrl: String?,
        ) : Result()
        data class Err(val message: String) : Result()
    }

    fun submit(payload: Payload): Result {
        if (!FeedbackConfig.isAllowedHttpsUrl(FeedbackConfig.FEEDBACK_API_URL)) {
            return Result.Err("invalid feedback url")
        }
        val env = payload.env
        val bodyJson = JSONObject()
            .put("category", payload.category)
            .put("description", payload.description.trim())
            .put("platform", "android")
            .put("app_version", env.appVersion)
            .put("app_version_code", env.appVersionCode)
            .put("device_name", env.displayDeviceName)
            .put("market_name", env.marketName)
            .put("brand", env.brand)
            .put("manufacturer", env.manufacturer)
            .put("model", env.modelCode)
            .put("device_model", env.displayDeviceName) // 兼容旧 Worker 标题字段
            .put("oem_rom", env.oemRomLabel)
            .put("build_display", env.buildDisplay)
            .put("android_release", env.androidRelease)
            .put("android_sdk", env.androidSdk)
            .put("logs", payload.logs?.take(FeedbackConfig.MAX_FEEDBACK_LOG_CHARS) ?: JSONObject.NULL)

        if (payload.media.isNotEmpty()) {
            val arr = JSONArray()
            payload.media.take(FeedbackConfig.MAX_FEEDBACK_MEDIA_ITEMS).forEach { item ->
                arr.put(
                    JSONObject()
                        .put("content_type", item.contentType)
                        .put("data_base64", item.dataBase64),
                )
            }
            bodyJson.put("media", arr)
        }

        val body = bodyJson.toString().toByteArray(StandardCharsets.UTF_8)

        var conn: HttpURLConnection? = null
        return try {
            conn = (URL(FeedbackConfig.FEEDBACK_API_URL).openConnection() as HttpURLConnection).apply {
                requestMethod = "POST"
                connectTimeout = FeedbackConfig.CONNECT_TIMEOUT_MS
                readTimeout = FeedbackConfig.FEEDBACK_READ_TIMEOUT_MS
                doOutput = true
                setRequestProperty("Content-Type", "application/json; charset=utf-8")
                setRequestProperty("Accept", "application/json")
                setRequestProperty("User-Agent", FeedbackConfig.USER_AGENT)
                setFixedLengthStreamingMode(body.size)
            }
            conn.outputStream.use { it.write(body) }
            val code = conn.responseCode
            val stream = if (code in 200..299) conn.inputStream else conn.errorStream
            val text = stream?.use { inp ->
                BufferedReader(InputStreamReader(inp, StandardCharsets.UTF_8)).readText()
            }.orEmpty()
            if (code !in 200..299) {
                val msg = runCatching { JSONObject(text).optString("error").ifBlank { text } }
                    .getOrDefault(text)
                    .ifBlank { "HTTP $code" }
                return Result.Err(msg)
            }
            val json = JSONObject(text)
            Result.Ok(
                issueNumber = json.optInt("number").takeIf { it > 0 },
                htmlUrl = json.optString("html_url").takeIf { it.isNotBlank() },
                feedbackId = json.optString("feedback_id").takeIf { it.isNotBlank() },
                packUrl = json.optString("pack_url").takeIf { it.isNotBlank() },
                logsUrl = json.optString("logs_url").takeIf { it.isNotBlank() },
            )
        } catch (e: Exception) {
            Result.Err(e.message ?: "network error")
        } finally {
            conn?.disconnect()
        }
    }
}

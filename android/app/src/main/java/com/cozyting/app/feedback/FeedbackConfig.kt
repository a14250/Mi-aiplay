package com.cozyting.app.feedback

import java.net.URI

/**
 * 一键反馈网关配置（与更新模块解耦后独立存在）：只读 HTTPS，零 Token、零遥测，
 * 仅在用户主动提交反馈时出网。
 */
object FeedbackConfig {
    /** 一键反馈网关（服务端代开 Issue）；本 fork 未部署后端，置空时入口会提示不可用。 */
    const val FEEDBACK_API_URL = ""

    const val CONNECT_TIMEOUT_MS = 8_000
    const val FEEDBACK_READ_TIMEOUT_MS = 45_000
    const val MAX_FEEDBACK_LOG_CHARS = 1_500_000
    const val MAX_FEEDBACK_MEDIA_ITEMS = 3
    const val USER_AGENT = "CozyTing-Feedback"

    /** 强制 HTTPS：局域网明文放行不影响此处的元数据/附件上传校验。 */
    fun isAllowedHttpsUrl(rawUrl: String): Boolean {
        val trimmed = rawUrl.trim()
        if (trimmed.isEmpty()) return false
        return runCatching {
            val uri = URI(trimmed)
            uri.scheme.equals("https", ignoreCase = true) && !uri.host.isNullOrBlank()
        }.getOrDefault(false)
    }
}

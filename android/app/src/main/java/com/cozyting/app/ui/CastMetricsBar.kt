package com.cozyting.app.ui

import android.animation.ObjectAnimator
import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Color
import android.graphics.Typeface
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.animation.LinearInterpolator
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import com.cozyting.app.CastService
import com.cozyting.app.R
import org.json.JSONObject

/**
 * 投送技术指标条：`AAC-LC 48k` · `实时码率` · `端到端延迟`。
 *
 * - 三项均来自已有链路，不伪造数值：协议与码率档位来自编码器配置，实时码率由 `CastService`
 *   用各接收端 `bytes_written` 的每秒增量（EMA 平滑）算出，延迟消费 L1 Rust 归一化的 `e2e_est_ms`；
 * - 数值缺失时显示「—」而不是 0（与 `LatencyDisplay` 同一诚实口径）；
 * - 数值更新用 90ms 淡出 + 140ms 淡入的小交叉，避免每秒一次的生硬跳字；
 * - 「AAC-LC」胶囊可点击，用于切换码率档位（协议本身由 MiPlay 固定为 AAC-LC 48 kHz）。
 */
class CastMetricsBar @JvmOverloads constructor(
    context: Context,
    private val palette: UiPalette,
    private val compact: Boolean = false,
) : LinearLayout(context) {

    private val liveDot = View(context)
    private val protocolValue = TextView(context)
    private val bitrateValue = TextView(context)
    private val latencyValue = TextView(context)
    private val protocolChip: LinearLayout
    private val bitrateChip: LinearLayout
    private val latencyChip: LinearLayout

    private var pulse: ObjectAnimator? = null
    private var lastCasting: Boolean? = null

    var onCodecClick: ((View) -> Unit)? = null

    init {
        orientation = HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        layoutParams = LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.WRAP_CONTENT,
        )

        val dotSize = dp(if (compact) 5 else 6)
        liveDot.apply {
            background = UiComponents.roundedDrawable(palette.liveSignal, dotSize / 2f)
            layoutParams = LayoutParams(dotSize, dotSize).apply { marginEnd = dp(6) }
            visibility = View.GONE
        }

        protocolValue.apply {
            text = context.getString(R.string.metrics_codec_value_default)
            setTextColor(palette.textPrimary)
            textSize = if (compact) 10.5f else 11.5f
            typeface = Typeface.create(Typeface.SANS_SERIF, Typeface.BOLD)
            maxLines = 1
        }
        val chevron = ImageView(context).apply {
            setImageResource(R.drawable.ic_ui_chevron_down)
            setColorFilter(palette.textTertiary)
            layoutParams = LayoutParams(dp(10), dp(10)).apply { marginStart = dp(3) }
        }
        protocolChip = chip(clickable = true).apply {
            addView(liveDot)
            addView(protocolValue)
            addView(chevron)
            contentDescription = context.getString(R.string.metrics_codec_desc)
            setOnClickListener { onCodecClick?.invoke(this) }
        }

        bitrateValue.apply {
            text = context.getString(R.string.metrics_unknown)
            setTextColor(palette.metricChipText)
            textSize = if (compact) 10.5f else 11.5f
            typeface = Typeface.create(Typeface.SANS_SERIF, Typeface.NORMAL)
            fontFeatureSettings = "tnum"
            maxLines = 1
        }
        bitrateChip = chip().apply { addView(bitrateValue) }

        latencyValue.apply {
            text = context.getString(R.string.metrics_unknown)
            setTextColor(palette.metricChipText)
            textSize = if (compact) 10.5f else 11.5f
            typeface = Typeface.create(Typeface.SANS_SERIF, Typeface.NORMAL)
            fontFeatureSettings = "tnum"
            maxLines = 1
        }
        latencyChip = chip().apply { addView(latencyValue) }

        addView(protocolChip)
        addView(bitrateChip, LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { marginStart = dp(6) })
        addView(latencyChip, LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { marginStart = dp(6) })

        update(casting = CastService.running.get(), stats = null)
    }

    private fun chip(clickable: Boolean = false): LinearLayout = LinearLayout(context).apply {
        orientation = HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        background = if (clickable) {
            UiComponents.rippleSurface(
                fillColor = palette.metricChipBg,
                radiusPx = dpf(999f),
                rippleColor = palette.ripple,
                strokeColor = palette.metricChipBorder,
                strokeWidthPx = dp(1).coerceAtLeast(1),
            )
        } else {
            UiComponents.roundedDrawable(
                fillColor = palette.metricChipBg,
                radiusPx = dpf(999f),
                strokeColor = palette.metricChipBorder,
                strokeWidthPx = dp(1).coerceAtLeast(1),
            )
        }
        setPadding(dp(if (compact) 7 else 8), dp(3), dp(if (compact) 7 else 8), dp(3))
        isClickable = clickable
        isFocusable = clickable
        layoutParams = LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT)
    }

    /**
     * 刷新三项指标。
     * @param stats `CastService.lastStats` 解析后的对象；为 null 时按空闲态显示。
     */
    fun update(casting: Boolean, stats: JSONObject?) {
        val active = casting && stats != null
        val kbps = CastService.liveBitrateKbps
        val latencyMs = sessionLatencyMs(stats)

        val bitrateText = if (active && kbps > 0) "$kbps kbps" else context.getString(R.string.metrics_unknown)
        val latencyText = if (active && latencyMs != null) "$latencyMs ms" else context.getString(R.string.metrics_unknown)

        setAnimatedText(bitrateValue, bitrateText)
        setAnimatedText(latencyValue, latencyText)
        protocolValue.text = context.getString(
            R.string.metrics_codec_value,
            CastService.configuredBitrateKbps,
        )

        bitrateValue.setTextColor(if (active && kbps > 0) palette.textPrimary else palette.metricChipText)
        latencyValue.setTextColor(if (active && latencyMs != null) palette.textPrimary else palette.metricChipText)

        // 呼吸点：只在真正有流时出现，空闲不装饰
        val showDot = active && kbps > 0
        if (lastCasting != showDot) {
            lastCasting = showDot
            liveDot.visibility = if (showDot) View.VISIBLE else View.GONE
            if (showDot) startPulse() else stopPulse()
        }
    }

    /** 会话级延迟：优先 `latency.e2e_est_ms`，回退到各接收端 `display_latency_ms` 的最大值。 */
    private fun sessionLatencyMs(stats: JSONObject?): Long? {
        if (stats == null) return null
        runCatching {
            val latency = stats.optJSONObject("latency")
            if (latency != null) {
                val raw = latency.opt("e2e_est_ms") as? Number
                if (raw != null) {
                    val v = raw.toLong()
                    if (v >= 0 && raw.toDouble() == v.toDouble()) return v
                }
            }
            val receivers = stats.optJSONArray("receivers") ?: return null
            var best: Long? = null
            for (i in 0 until receivers.length()) {
                val r = receivers.optJSONObject(i) ?: continue
                val raw = r.opt("display_latency_ms") as? Number ?: continue
                val v = raw.toLong()
                if (v < 0 || raw.toDouble() != v.toDouble()) continue
                if (best == null || v > best!!) best = v
            }
            return best
        }
        return null
    }

    private fun setAnimatedText(tv: TextView, next: String) {
        if (tv.text?.toString() == next) return
        if (!ThemeTransition.shouldAnimate(context)) {
            tv.text = next
            return
        }
        tv.animate().cancel()
        tv.animate().alpha(0.35f).setDuration(90).withEndAction {
            tv.text = next
            tv.animate().alpha(1f).setDuration(140).setInterpolator(android.view.animation.PathInterpolator(0.22f, 0f, 0f, 1f)).start()
        }.start()
    }

    private fun startPulse() {
        stopPulse()
        pulse = ObjectAnimator.ofFloat(liveDot, View.ALPHA, 0.35f, 1f).apply {
            duration = 1100
            repeatMode = ValueAnimator.REVERSE
            repeatCount = ValueAnimator.INFINITE
            interpolator = LinearInterpolator()
            start()
        }
    }

    private fun stopPulse() {
        pulse?.cancel()
        pulse = null
        liveDot.alpha = 1f
    }

    override fun onDetachedFromWindow() {
        stopPulse()
        super.onDetachedFromWindow()
    }

    private fun dp(v: Int): Int = (v * resources.displayMetrics.density).toInt()
    private fun dpf(v: Float): Float = v * resources.displayMetrics.density
}

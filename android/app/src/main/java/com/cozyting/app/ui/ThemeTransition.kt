package com.cozyting.app.ui

import android.app.Activity
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.PointF
import android.os.Build
import android.provider.Settings
import android.view.View
import android.view.ViewAnimationUtils
import android.view.ViewGroup
import android.view.animation.PathInterpolator
import android.widget.FrameLayout
import android.widget.ImageView
import android.animation.Animator
import android.animation.AnimatorListenerAdapter
import android.animation.ValueAnimator
import kotlin.math.hypot
import kotlin.math.max

/**
 * 明暗主题切换过渡（按 Apple「材质化 / 以触发点为锚点展开」的思路实现）：
 *
 * 1. 换肤**之前**抓取当前画面快照，覆盖在 decorView 最上层——避免新旧两套配色瞬间硬切；
 * 2. 换肤（重建视图）在快照之下完成，用户看不到中间态；
 * 3. 以明暗快切按钮为圆心做**圆形揭示**（`createCircularReveal`），配合 0.25 起步的缓出曲线，
 *    让新主题像光从按钮位置铺开，空间关系与触发点一致（对称路径 + 锚定原点）；
 * 4. 动画期间任意点击可**立即结束**（可中断，不等固定时长）；
 * 5. 系统「动画时长缩放」为 0（开发者选项关闭动画）时**完全跳过**，不做半帧淡入。
 *
 * 只作用于当前 Activity 的窗口，不引入任何额外依赖；iOS 端由 SwiftUI `withAnimation(.smooth)` 对齐同一时长。
 */
object ThemeTransition {

    /** 揭示时长：足够读完一次"展开"的物理感，又不至于让用户等。 */
    const val REVEAL_MS = 480L

    /** Apple 式缓出：起步快、收尾柔，绝不回弹（damping = 1.0 的观感）。 */
    private val EASE_OUT = PathInterpolator(0.22f, 0f, 0f, 1f)

    private class Overlay(val view: ImageView, val bitmap: Bitmap, val origin: PointF)

    /** 系统是否允许播放主题过渡动画（遵循「减弱动态效果」系统开关）。 */
    fun shouldAnimate(context: Context): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.LOLLIPOP) return false
        return runCatching {
            val resolver = context.contentResolver
            val animator = Settings.Global.getFloat(resolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f)
            val transition = Settings.Global.getFloat(resolver, Settings.Global.TRANSITION_ANIMATION_SCALE, 1f)
            animator > 0f && transition > 0f
        }.getOrDefault(true)
    }

    /**
     * 换肤前调用：抓当前画面并挂到窗口顶层。
     * @param anchor 触发控件（明暗快切按钮 / 设置入口），揭示圆心取它的中心；为空时回退到右上角。
     * @return 需要传给 [reveal] 的句柄；返回 null 表示本次不做动画（调用方照常直接换肤）。
     */
    fun begin(activity: Activity, anchor: View?): Any? {
        if (!shouldAnimate(activity)) return null
        val decor = activity.window?.decorView as? ViewGroup ?: return null
        val w = decor.width
        val h = decor.height
        if (w <= 0 || h <= 0) return null
        val bitmap = runCatching {
            Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888).also { decor.draw(Canvas(it)) }
        }.getOrNull() ?: return null
        val overlayView = ImageView(activity).apply {
            setImageBitmap(bitmap)
            scaleType = ImageView.ScaleType.FIT_XY
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            isClickable = true
        }
        val lp = FrameLayout.LayoutParams(w, h)
        runCatching { decor.addView(overlayView, lp) }.onFailure {
            bitmap.recycle()
            return null
        }
        return Overlay(overlayView, bitmap, originOf(anchor, w, h))
    }

    /** 换肤完成后调用：以锚点为中心揭开快照。 */
    fun reveal(activity: Activity, token: Any?) {
        val overlay = token as? Overlay ?: return
        val v = overlay.view
        v.post {
            if (!v.isAttachedToWindow) {
                overlay.bitmap.recycle()
                return@post
            }
            val w = v.width.coerceAtLeast(1)
            val h = v.height.coerceAtLeast(1)
            val ox = overlay.origin.x.coerceIn(0f, w.toFloat())
            val oy = overlay.origin.y.coerceIn(0f, h.toFloat())
            val radius = hypot(max(ox, w - ox), max(oy, h - oy)).coerceAtLeast(1f)

            // 让遮罩在揭示结束前轻微提亮/淡出，边缘不至于像刀切
            val fade = ValueAnimator.ofFloat(1f, 0f).apply {
                startDelay = (REVEAL_MS * 0.72f).toLong()
                duration = (REVEAL_MS * 0.28f).toLong()
                interpolator = EASE_OUT
                addUpdateListener { v.alpha = it.animatedValue as Float }
            }

            val reveal = runCatching {
                ViewAnimationUtils.createCircularReveal(v, ox.toInt(), oy.toInt(), 0f, radius)
            }.getOrNull()
            if (reveal == null) {
                v.animate().alpha(0f).setDuration(REVEAL_MS).withEndAction { detach(v, overlay.bitmap) }.start()
                return@post
            }
            reveal.duration = REVEAL_MS
            reveal.interpolator = EASE_OUT
            reveal.addListener(object : AnimatorListenerAdapter() {
                override fun onAnimationEnd(animation: Animator) = detach(v, overlay.bitmap)
            })
            // 动画期间点一下立即结束，绝不让过渡挡住输入
            v.setOnClickListener {
                runCatching { reveal.end() }
                fade.end()
                detach(v, overlay.bitmap)
            }
            reveal.start()
            fade.start()
        }
    }

    /** 一步式：抓快照 → 执行换肤 → 揭示。 */
    fun run(activity: Activity, anchor: View?, swap: () -> Unit) {
        val token = begin(activity, anchor)
        try {
            swap()
        } finally {
            reveal(activity, token)
        }
    }

    private fun detach(v: View, bitmap: Bitmap) {
        runCatching { (v.parent as? ViewGroup)?.removeView(v) }
        if (!bitmap.isRecycled) runCatching { bitmap.recycle() }
    }

    private fun originOf(anchor: View?, w: Int, h: Int): PointF {
        if (anchor != null && anchor.isAttachedToWindow && anchor.width > 0) {
            val loc = IntArray(2)
            anchor.getLocationInWindow(loc)
            return PointF(loc[0] + anchor.width / 2f, loc[1] + anchor.height / 2f)
        }
        // 回退：右上角（顶栏按钮所在区域），仍符合「从触发处展开」的空间直觉
        return PointF(w.toFloat() * 0.86f, h.toFloat() * 0.10f)
    }
}

package com.cozyting.app

import android.app.Activity
import android.content.Context
import android.graphics.Outline
import android.graphics.Typeface
import android.os.Bundle
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.ViewOutlineProvider
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import com.cozyting.app.compat.WindowInsetsApplyCompat
import com.cozyting.app.ui.AppLocaleManager
import com.cozyting.app.ui.PrefsCastSettingsStore
import com.cozyting.app.ui.UiComponents
import com.cozyting.app.ui.UiPalette

/**
 * 「关于」页（精简版）：品牌头 + 版本 / 许可证两条只读信息。
 * 已按 fork 要求移除：在线更新检测、更新通道、发布页外链、赞助与作者信息。
 */
class AboutActivity : Activity() {

    private lateinit var settingsStore: PrefsCastSettingsStore
    private lateinit var palette: UiPalette
    private val scrollHost by lazy(LazyThreadSafetyMode.NONE) { UiComponents.ScrollContentHost(this) }

    override fun attachBaseContext(newBase: Context) {
        super.attachBaseContext(AppLocaleManager.wrapContext(newBase))
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        actionBar?.hide()
        settingsStore = PrefsCastSettingsStore(this)
        renderUi()
    }

    override fun onResume() {
        super.onResume()
        if (::settingsStore.isInitialized) renderUi()
    }

    private fun renderUi() {
        val isDark = settingsStore.isDark(this)
        palette = UiPalette.forMode(isDark)
        WindowInsetsApplyCompat.applyEdgeToEdge(this, isDark)

        val pad = dp(16)
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, dp(10), pad, dp(24))
        }

        // —— 顶栏 ——
        val topBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, 0, 0, dp(12))
        }
        topBar.addView(
            UiComponents.iconCircleButton(this, palette, R.drawable.ic_ui_back, getString(R.string.common_back)) {
                finish()
            },
        )
        topBar.addView(
            TextView(this).apply {
                text = getString(R.string.title_about)
                textSize = 18f
                setTypeface(null, Typeface.BOLD)
                setTextColor(palette.textPrimary)
                setPadding(dp(12), 0, 0, 0)
            },
        )
        root.addView(topBar)

        // —— 品牌头 ——
        val hero = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            setPadding(dp(12), dp(14), dp(12), dp(22))
        }
        val iconSize = dp(64)
        val iconRadius = UiComponents.dpf(this, 17f)
        hero.addView(
            ImageView(this).apply {
                setImageResource(R.mipmap.ic_launcher)
                scaleType = ImageView.ScaleType.CENTER_CROP
                contentDescription = getString(R.string.app_brand_name)
                layoutParams = LinearLayout.LayoutParams(iconSize, iconSize).apply { bottomMargin = dp(10) }
                outlineProvider = object : ViewOutlineProvider() {
                    override fun getOutline(view: View, outline: Outline) {
                        outline.setRoundRect(0, 0, view.width, view.height, iconRadius)
                    }
                }
                clipToOutline = true
            },
        )
        hero.addView(
            TextView(this).apply {
                text = getString(R.string.app_brand_name)
                textSize = 18f
                setTypeface(null, Typeface.BOLD)
                setTextColor(palette.textPrimary)
            },
        )
        hero.addView(
            TextView(this).apply {
                text = "v" + BuildConfig.VERSION_NAME
                textSize = 12.5f
                setTextColor(palette.textSecondary)
                setPadding(0, dp(3), 0, 0)
            },
        )
        root.addView(hero)

        // —— 只读信息卡（版本 / 许可证） ——
        val card = UiComponents.panelCard(this, palette, padDp = 14).apply {
            setPadding(dp(14), dp(4), dp(14), dp(4))
        }
        card.addView(infoRow(getString(R.string.about_version_label), "v" + BuildConfig.VERSION_NAME))
        card.addView(divider())
        card.addView(infoRow(getString(R.string.about_license_label), getString(R.string.about_license_value)))
        root.addView(card)

        root.addView(
            TextView(this).apply {
                text = getString(R.string.about_footer_note)
                textSize = 11.5f
                gravity = Gravity.CENTER
                setTextColor(palette.textTertiary)
                setPadding(dp(12), dp(16), dp(12), dp(8))
            },
        )

        scrollHost.setContent(root, palette.bgCanvas)
    }

    private fun infoRow(label: String, value: String): LinearLayout = LinearLayout(this).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        setPadding(dp(2), dp(13), dp(2), dp(13))
        addView(
            TextView(this@AboutActivity).apply {
                text = label
                textSize = 13.5f
                setTextColor(palette.textPrimary)
                layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
            },
        )
        addView(
            TextView(this@AboutActivity).apply {
                text = value
                textSize = 12f
                setTextColor(palette.textSecondary)
                maxLines = 1
            },
        )
    }

    private fun divider(): View = View(this).apply {
        setBackgroundColor(palette.panelBorder)
        layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(1))
    }

    private fun dp(v: Int) = UiComponents.dp(this, v)
}

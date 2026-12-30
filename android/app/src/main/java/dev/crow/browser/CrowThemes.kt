package dev.crow.browser

import android.graphics.Color

/** Desktop Crow's two theme modes. */
enum class ThemeMode(val key: String, val label: String) {
    DARK("dark", "Dark"),
    LIGHT("light", "Light");

    companion object {
        fun fromKey(value: String?): ThemeMode = entries.firstOrNull { it.key == value } ?: DARK
    }
}

/**
 * Color tokens ported from the desktop app's `src/theme.rs`. Every color the
 * chrome paints comes from one [CrowTheme]; dark and light share the calm
 * monochrome look with a blue accent for progress and protection states.
 */
data class CrowTheme(
    val mode: ThemeMode,
    val isLight: Boolean,
    /** Solid main panel. */
    val panel: Int,
    val panelBorder: Int,
    /** Translucent glass tint for the window and sidebar. */
    val glass: Int,
    val glassBorder: Int,
    /** Solid inner Settings surface and its section sidebar. */
    val modalSurface: Int,
    val modalSidebar: Int,
    val modalBorder: Int,
    /** Input fields (address bar, composer, search) and their borders. */
    val field: Int,
    val fieldBorder: Int,
    val fieldFocus: Int,
    val text: Int,
    val muted: Int,
    val faint: Int,
    /** Translucent hover and active row fills. */
    val hover: Int,
    val active: Int,
    val accent: Int,
    val onAccent: Int,
    /** Blue accent for progress, focus and protection highlights. */
    val blue: Int,
    val danger: Int,
    val success: Int,
    /** Soft card surface inside Settings sections. */
    val card: Int,
    val cardBorder: Int,
)

private fun rgb(hex: Int): Int = Color.rgb((hex shr 16) and 0xFF, (hex shr 8) and 0xFF, hex and 0xFF)

private fun rgba(hex: Int, alpha: Int): Int =
    Color.argb(alpha, (hex shr 16) and 0xFF, (hex shr 8) and 0xFF, hex and 0xFF)

internal fun alphaColor(color: Int, alpha: Int): Int =
    (color and 0x00FFFFFF) or ((alpha.coerceIn(0, 255)) shl 24)

internal fun mixColors(a: Int, b: Int, t: Float): Int {
    val k = t.coerceIn(0f, 1f)
    fun lerp(x: Int, y: Int): Int = (x + (y - x) * k).toInt().coerceIn(0, 255)
    return Color.argb(
        lerp(Color.alpha(a), Color.alpha(b)),
        lerp(Color.red(a), Color.red(b)),
        lerp(Color.green(a), Color.green(b)),
        lerp(Color.blue(a), Color.blue(b)),
    )
}

object CrowThemes {
    val DARK = CrowTheme(
        mode = ThemeMode.DARK,
        isLight = false,
        panel = rgb(0x0F0F11),
        panelBorder = rgba(0xFFFFFF, 16),
        glass = rgba(0x111318, 128),
        glassBorder = rgba(0xFFFFFF, 28),
        modalSurface = rgb(0x0F0F11),
        modalSidebar = rgb(0x161619),
        modalBorder = rgba(0xFFFFFF, 34),
        field = rgb(0x1B1B1E),
        fieldBorder = rgba(0xFFFFFF, 16),
        fieldFocus = rgba(0xFFFFFF, 72),
        text = rgb(0xF2F2F3),
        muted = rgb(0xA4A4A8),
        faint = rgb(0x747479),
        hover = rgba(0xFFFFFF, 20),
        active = rgba(0xFFFFFF, 38),
        accent = rgb(0xF2F2F3),
        onAccent = rgb(0x111113),
        blue = rgb(0x3B82F6),
        danger = rgb(0xF87171),
        success = rgb(0x4ADE80),
        card = rgba(0xFFFFFF, 9),
        cardBorder = rgba(0xFFFFFF, 18),
    )

    val LIGHT = CrowTheme(
        mode = ThemeMode.LIGHT,
        isLight = true,
        panel = rgb(0xF7F7F9),
        panelBorder = rgba(0x000000, 18),
        glass = rgba(0xE8EAF0, 178),
        glassBorder = rgba(0xFFFFFF, 160),
        modalSurface = rgb(0xFFFFFF),
        modalSidebar = rgb(0xF1F2F5),
        modalBorder = rgba(0x000000, 28),
        field = rgb(0xFFFFFF),
        fieldBorder = rgba(0x000000, 24),
        fieldFocus = rgba(0x000000, 96),
        text = rgb(0x141518),
        muted = rgb(0x52555E),
        faint = rgb(0x7E828C),
        hover = rgba(0x000000, 13),
        active = rgba(0x000000, 24),
        accent = rgb(0x141518),
        onAccent = rgb(0xFFFFFF),
        blue = rgb(0x2563EB),
        danger = rgb(0xDC2626),
        success = rgb(0x16A34A),
        card = rgba(0x000000, 6),
        cardBorder = rgba(0x000000, 16),
    )

    val default: CrowTheme get() = DARK

    fun resolve(mode: ThemeMode): CrowTheme = if (mode == ThemeMode.LIGHT) LIGHT else DARK
}

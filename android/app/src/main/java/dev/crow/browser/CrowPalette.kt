package dev.crow.browser

import java.util.concurrent.atomic.AtomicReference

/**
 * Shared color tokens for the chrome. Tokens come from the active [CrowTheme];
 * swapping the theme updates every token the next time a view reads them.
 */
internal object CrowPalette {

    private val current = AtomicReference(CrowThemes.DARK)

    /** The active theme. Changing it does not repaint existing views on its own. */
    val theme: CrowTheme get() = current.get()

    fun apply(theme: CrowTheme) {
        current.set(theme)
    }

    fun apply(mode: ThemeMode) {
        current.set(CrowThemes.resolve(mode))
    }

    val mode: ThemeMode get() = current.get().mode
    val isLight: Boolean get() = current.get().isLight

    val PANEL: Int get() = current.get().panel
    val PANEL_BORDER: Int get() = current.get().panelBorder
    val GLASS: Int get() = current.get().glass
    val GLASS_BORDER: Int get() = current.get().glassBorder
    val MODAL_SURFACE: Int get() = current.get().modalSurface
    val MODAL_SIDEBAR: Int get() = current.get().modalSidebar
    val MODAL_BORDER: Int get() = current.get().modalBorder
    val FIELD: Int get() = current.get().field
    val FIELD_BORDER: Int get() = current.get().fieldBorder
    val FIELD_FOCUS: Int get() = current.get().fieldFocus
    val TEXT: Int get() = current.get().text
    val MUTED: Int get() = current.get().muted
    val FAINT: Int get() = current.get().faint
    val HOVER: Int get() = current.get().hover
    val ACTIVE: Int get() = current.get().active
    val ACCENT: Int get() = current.get().accent
    val ON_ACCENT: Int get() = current.get().onAccent
    val BLUE: Int get() = current.get().blue
    val DANGER: Int get() = current.get().danger
    val SUCCESS: Int get() = current.get().success
    val CARD: Int get() = current.get().card
    val CARD_BORDER: Int get() = current.get().cardBorder

    // Names kept for code shared with the older mobile shell.
    val SURFACE: Int get() = PANEL
    val SURFACE_GLASS_TOP: Int get() = GLASS
    val SURFACE_GLASS_BOTTOM: Int get() = GLASS
    val SURFACE_STROKE: Int get() = GLASS_BORDER
    val LINE: Int get() = CARD_BORDER
    val RIPPLE: Int get() = HOVER
    val BASE: Int get() = PANEL
    val ACCENT_SOFT: Int get() = alphaColor(current.get().blue, 52)
    val SCRIM: Int get() = if (current.get().isLight) 0x50000000 else 0x78000000
    val ADDRESS_STROKE_DEFAULT: Int get() = FIELD_BORDER
    val FOCUSED_ADDRESS_STROKE: Int get() = FIELD_FOCUS
}

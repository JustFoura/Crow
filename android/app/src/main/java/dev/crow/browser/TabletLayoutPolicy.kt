package dev.crow.browser

/** Shell arrangement chosen from the window size and device class. */
enum class ShellLayout {
    /** Phone, any orientation: one main window and a drawer opened from the sidebar button. */
    MOBILE,

    /** Tablet upright: the same single-window layout as a phone. */
    TABLET_PORTRAIT,

    /** Tablet on its side: the sidebar docks beside the main window. */
    TABLET_LANDSCAPE;

    val docksSidebar: Boolean get() = this == TABLET_LANDSCAPE
}

/**
 * Picks the automatic tablet layout. A device is a tablet when Android's
 * smallest width is 600 dp or more. Docking the sidebar also needs at least
 * 720 dp of window width so the main window keeps a usable width. Phones,
 * including large phones, never dock.
 */
object TabletLayoutPolicy {
    const val TABLET_MIN_SMALLEST_WIDTH_DP = 600
    const val DOCKED_MIN_WINDOW_WIDTH_DP = 720
    const val DOCKED_SIDEBAR_MIN_WIDTH_DP = 240
    const val DOCKED_SIDEBAR_MAX_WIDTH_DP = 320
    const val DOCKED_SIDEBAR_WIDTH_FRACTION = 0.34f

    fun isTablet(smallestWidthDp: Int): Boolean =
        smallestWidthDp >= TABLET_MIN_SMALLEST_WIDTH_DP

    fun layout(windowWidthDp: Int, windowHeightDp: Int, smallestWidthDp: Int): ShellLayout {
        if (!isTablet(smallestWidthDp)) return ShellLayout.MOBILE
        val landscape = windowWidthDp > windowHeightDp && windowWidthDp >= DOCKED_MIN_WINDOW_WIDTH_DP
        return if (landscape) ShellLayout.TABLET_LANDSCAPE else ShellLayout.TABLET_PORTRAIT
    }

    fun dockedSidebarWidthDp(windowWidthDp: Int): Int =
        (windowWidthDp * DOCKED_SIDEBAR_WIDTH_FRACTION).toInt()
            .coerceIn(DOCKED_SIDEBAR_MIN_WIDTH_DP, DOCKED_SIDEBAR_MAX_WIDTH_DP)
}

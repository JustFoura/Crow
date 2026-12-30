package dev.crow.browser

enum class BackNavigationAction {
    DISMISS_IME,
    GO_BACK,
    SHOW_HOME,
    CLOSE_TAB,
    EXIT,
}

object BackNavigationPolicy {
    fun decide(
        isHome: Boolean,
        canGoBack: Boolean,
        tabCount: Int,
        imeVisible: Boolean = false,
        isSettings: Boolean = false,
    ): BackNavigationAction = when {
        imeVisible -> BackNavigationAction.DISMISS_IME
        isSettings -> BackNavigationAction.SHOW_HOME
        !isHome && !isSettings && canGoBack -> BackNavigationAction.GO_BACK
        !isHome && !isSettings -> BackNavigationAction.SHOW_HOME
        tabCount > 1 -> BackNavigationAction.CLOSE_TAB
        else -> BackNavigationAction.EXIT
    }
}

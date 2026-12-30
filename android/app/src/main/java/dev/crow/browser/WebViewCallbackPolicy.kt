package dev.crow.browser

object WebViewCallbackPolicy {
    fun shouldUpdateVisiblePage(isHome: Boolean, isSettings: Boolean = false): Boolean = !isHome && !isSettings
}

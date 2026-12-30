package dev.crow.browser

import android.widget.FrameLayout

class BrowserTab(
    val id: Long,
    val container: FrameLayout,
    var homeView: HomePage,
    var settingsView: SettingsView,
    val engine: GeckoPageEngine,
) {
    var url: String = ""
    var title: String = ""
    var loading: Boolean = false
    var progress: Float? = null
    var isHome: Boolean = true
    var isSettings: Boolean = false
    var settingsWasHome: Boolean = true
    val hasPage: Boolean get() = if (isSettings) !settingsWasHome else !isHome
    var desktopMode: Boolean = false
    var inspectEnabled: Boolean = false
    var isPrivate: Boolean = false
    var pinned: Boolean = false
    var folderId: Long? = null
}

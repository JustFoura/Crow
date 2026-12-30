package dev.crow.browser

import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.view.animation.DecelerateInterpolator
import android.widget.FrameLayout

class BrowserTabController(
    private val pageHost: FrameLayout,
    private val createTab: (Long) -> BrowserTab,
    private val onDispose: (BrowserTab) -> Unit = {},
) {
    private val openTabs = mutableListOf<BrowserTab>()
    private var nextId = 1L
    private var selectedId: Long? = null

    private enum class SelectionTransition {
        NONE,
        NEW_TAB,
        SWITCH,
    }

    val tabs: List<BrowserTab>
        get() = openTabs.toList()

    fun activeTab(): BrowserTab? = openTabs.firstOrNull { it.id == selectedId }

    /** [build] lets callers construct the tab differently, e.g. a private profile. */
    fun createBlank(build: ((Long) -> BrowserTab)? = null): BrowserTab {
        val previousId = selectedId
        val tab = (build ?: createTab)(nextId++)
        openTabs += tab
        tab.container.visibility = View.GONE
        pageHost.addView(
            tab.container,
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            ),
        )
        selectedId = tab.id
        updateVisibility(previousId, SelectionTransition.NEW_TAB)
        return tab
    }

    fun openUrl(url: String): BrowserTab {
        val tab = createBlank()
        loadUrl(tab, url)
        return tab
    }

    fun loadUrl(tab: BrowserTab, url: String) {
        if (openTabs.none { it.id == tab.id }) return
        showPage(tab)
        tab.url = url
        tab.engine.loadUrl(url)
    }

    fun showPage(tab: BrowserTab) {
        if (openTabs.none { it.id == tab.id }) return
        val outgoing = currentPage(tab)
        tab.isHome = false
        tab.isSettings = false
        transitionPage(outgoing, tab.engine.view)
        tab.engine.setActive(tab.id == selectedId)
    }

    fun showSettings(tab: BrowserTab) {
        if (openTabs.none { it.id == tab.id } || tab.isSettings) return
        val outgoing = currentPage(tab)
        tab.settingsWasHome = tab.isHome
        tab.engine.setActive(false)
        tab.isHome = false
        tab.isSettings = true
        tab.settingsView.refresh()
        transitionPage(outgoing, tab.settingsView)
    }

    fun dismissSettings(tab: BrowserTab) {
        if (!tab.isSettings || openTabs.none { it.id == tab.id }) return
        tab.isSettings = false
        tab.isHome = tab.settingsWasHome
        transitionPage(tab.settingsView, if (tab.isHome) tab.homeView else tab.engine.view)
        tab.engine.setActive(!tab.isHome && tab.id == selectedId)
        if (tab.isHome) tab.homeView.refresh()
    }

    fun select(id: Long): BrowserTab? {
        val tab = openTabs.firstOrNull { it.id == id } ?: return null
        val previousId = selectedId
        selectedId = id
        updateVisibility(
            previousId,
            if (previousId == id) SelectionTransition.NONE else SelectionTransition.SWITCH,
        )
        return tab
    }

    fun close(id: Long): BrowserTab? {
        val index = openTabs.indexOfFirst { it.id == id }
        if (index < 0) return activeTab()

        val closing = openTabs.removeAt(index)
        dispose(closing)

        if (openTabs.isEmpty()) {
            selectedId = null
            return createBlank()
        }

        val wasSelected = selectedId == id
        if (wasSelected) {
            selectedId = openTabs[index.coerceAtMost(openTabs.lastIndex)].id
        }
        updateVisibility(
            transition = if (wasSelected) SelectionTransition.SWITCH else SelectionTransition.NONE,
        )
        return activeTab()
    }

    /** Moves a tab one place up or down in the tab order. */
    fun moveTab(id: Long, delta: Int): Boolean {
        val index = openTabs.indexOfFirst { it.id == id }
        if (index < 0) return false
        val target = index + delta
        if (target !in openTabs.indices) return false
        val tab = openTabs.removeAt(index)
        openTabs.add(target, tab)
        return true
    }

    fun showHome(tab: BrowserTab) {
        if (openTabs.none { it.id == tab.id }) return
        val outgoing = currentPage(tab)
        tab.engine.stopLoading()
        tab.engine.setActive(false)
        tab.isHome = true
        tab.isSettings = false
        tab.homeView.refresh()
        transitionPage(outgoing, tab.homeView)
    }

    fun handleSystemBack(imeVisible: Boolean, dismissIme: () -> Unit): Boolean {
        val tab = activeTab() ?: return false
        return when (
            BackNavigationPolicy.decide(
                isHome = tab.isHome,
                canGoBack = tab.engine.canGoBack(),
                tabCount = openTabs.size,
                imeVisible = imeVisible,
                isSettings = tab.isSettings,
            )
        ) {
            BackNavigationAction.DISMISS_IME -> {
                dismissIme()
                true
            }
            BackNavigationAction.GO_BACK -> {
                tab.engine.goBack()
                true
            }
            BackNavigationAction.SHOW_HOME -> {
                if (tab.isSettings) dismissSettings(tab) else showHome(tab)
                true
            }
            BackNavigationAction.CLOSE_TAB -> {
                close(tab.id)
                true
            }
            BackNavigationAction.EXIT -> false
        }
    }

    fun saveState(outState: Bundle) {
        // Private tabs are never persisted: a process death must not
        // resurrect them, and definitely not as regular tabs.
        val persisted = openTabs.filterNot { it.isPrivate }
        val ids = persisted.map { it.id }.toLongArray()
        outState.putLongArray(KEY_TAB_IDS, ids)
        selectedId?.let { outState.putLong(KEY_SELECTED_ID, it) }

        persisted.forEach { tab ->
            val tabState = Bundle()
            tab.engine.saveState(tabState)
            tabState.putString(KEY_URL, tab.url)
            tabState.putString(KEY_TITLE, tab.title)
            // Settings is an overlay, not a restorable browsing destination.
            tabState.putBoolean(KEY_IS_HOME, if (tab.isSettings) tab.settingsWasHome else tab.isHome)
            outState.putBundle("$KEY_TAB_PREFIX${tab.id}", tabState)
        }
    }

    fun restoreState(savedState: Bundle): Boolean {
        val ids = savedState.getLongArray(KEY_TAB_IDS) ?: return false
        if (ids.isEmpty()) return false

        openTabs.clear()
        for (id in ids) {
            val tab = createTab(id)
            val tabState = savedState.getBundle("$KEY_TAB_PREFIX$id")
            val restoredHistory = tab.engine.restoreState(tabState ?: Bundle())
            tab.url = tabState?.getString(KEY_URL).orEmpty()
            tab.title = tabState?.getString(KEY_TITLE).orEmpty()
            tab.isHome = tabState?.getBoolean(KEY_IS_HOME, tab.url.isEmpty()) ?: true
            tab.isSettings = false

            pageHost.addView(
                tab.container,
                FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.MATCH_PARENT,
                ),
            )
            if (!restoredHistory && tab.url.isNotBlank() && tab.url != "about:blank") {
                tab.engine.loadUrl(tab.url)
            }
            tab.homeView.visibility = if (tab.isHome) View.VISIBLE else View.GONE
            tab.settingsView.visibility = if (tab.isSettings) View.VISIBLE else View.GONE
            tab.engine.view.visibility = if (!tab.isHome && !tab.isSettings) View.VISIBLE else View.GONE
            if (!tab.isHome) tab.engine.setActive(false)
            openTabs += tab
        }

        nextId = (ids.maxOrNull() ?: 0L) + 1L
        selectedId = savedState.getLong(KEY_SELECTED_ID, ids.first()).takeIf { selected ->
            openTabs.any { it.id == selected }
        } ?: ids.first()
        updateVisibility()
        return true
    }

    fun destroyAll() {
        openTabs.toList().forEach(::dispose)
        openTabs.clear()
        selectedId = null
    }

    private fun updateVisibility(
        previousSelectedId: Long? = null,
        transition: SelectionTransition = SelectionTransition.NONE,
    ) {
        val selectedIndex = openTabs.indexOfFirst { it.id == selectedId }
        val previousIndex = previousSelectedId?.let { previousId ->
            openTabs.indexOfFirst { it.id == previousId }
        } ?: -1
        val direction = if (previousIndex < 0 || selectedIndex >= previousIndex) 1f else -1f
        val travel = 8f * pageHost.resources.displayMetrics.density
        openTabs.forEach { tab ->
            val shouldBeActive = tab.id == selectedId
            val container = tab.container
            ViewMotion.cancel(container)
            when {
                shouldBeActive -> {
                    val shouldAnimateEntry = transition != SelectionTransition.NONE &&
                        (previousSelectedId != null || transition == SelectionTransition.SWITCH)
                    if (shouldAnimateEntry) {
                        container.alpha = 0f
                        container.translationX = if (transition == SelectionTransition.SWITCH) travel * direction else 0f
                        container.translationY = if (transition == SelectionTransition.NEW_TAB) travel else 0f
                        container.scaleX = if (transition == SelectionTransition.NEW_TAB) 0.98f else 1f
                        container.scaleY = if (transition == SelectionTransition.NEW_TAB) 0.98f else 1f
                        container.visibility = View.VISIBLE
                        ViewMotion.animate(
                            view = container,
                            durationMs = if (transition == SelectionTransition.NEW_TAB) {
                                NEW_TAB_TRANSITION_MS
                            } else {
                                TAB_TRANSITION_MS
                            },
                            interpolator = DecelerateInterpolator(1.4f),
                            alpha = 1f,
                            translationX = 0f,
                            translationY = 0f,
                            scaleX = 1f,
                            scaleY = 1f,
                        )
                    } else {
                        container.alpha = 1f
                        container.translationX = 0f
                        container.translationY = 0f
                        container.scaleX = 1f
                        container.scaleY = 1f
                        container.visibility = View.VISIBLE
                    }
                }
                transition != SelectionTransition.NONE && tab.id == previousSelectedId -> {
                    // Alpha-only exit: smoother, less jittery than horizontal travel
                    ViewMotion.animate(
                        view = container,
                        durationMs = TAB_EXIT_TRANSITION_MS,
                        interpolator = DecelerateInterpolator(),
                        alpha = 0f,
                        onEnd = {
                            if (tab.id != selectedId) {
                                container.visibility = View.GONE
                                container.alpha = 1f
                                container.translationX = 0f
                                container.translationY = 0f
                            }
                        },
                    )
                }
                else -> {
                    container.alpha = 1f
                    container.translationX = 0f
                    container.translationY = 0f
                    container.scaleX = 1f
                    container.scaleY = 1f
                    container.visibility = View.GONE
                }
            }
            if (shouldBeActive && !tab.isHome && !tab.isSettings) tab.engine.setActive(true) else tab.engine.setActive(false)
        }
    }

    private fun dispose(tab: BrowserTab) {
        ViewMotion.cancel(tab.container)
        ViewMotion.cancel(tab.homeView)
        ViewMotion.cancel(tab.settingsView)
        ViewMotion.cancel(tab.engine.view)
        tab.engine.destroy()
        pageHost.removeView(tab.container)
        onDispose(tab)
    }

    private fun currentPage(tab: BrowserTab): View = when {
        tab.isSettings -> tab.settingsView
        tab.isHome -> tab.homeView
        else -> tab.engine.view
    }

    private fun transitionPage(outgoing: View, incoming: View) {
        if (outgoing === incoming) return
        ViewMotion.cancel(outgoing)
        ViewMotion.cancel(incoming)
        incoming.alpha = 0f
        incoming.translationY = dp(PAGE_ENTER_OFFSET_DP)
        incoming.visibility = View.VISIBLE
        ViewMotion.animate(
            view = incoming,
            durationMs = PAGE_TRANSITION_MS,
            interpolator = DecelerateInterpolator(1.3f),
            alpha = 1f,
            translationY = 0f,
        )
        ViewMotion.animate(
            view = outgoing,
            durationMs = PAGE_TRANSITION_MS / 2,
            interpolator = DecelerateInterpolator(),
            alpha = 0f,
            translationY = -dp(PAGE_ENTER_OFFSET_DP / 2),
            onEnd = {
                outgoing.visibility = View.GONE
                outgoing.alpha = 1f
                outgoing.translationY = 0f
            },
        )
    }

    private fun dp(value: Int): Float = value * pageHost.resources.displayMetrics.density

    companion object {
        private const val KEY_TAB_IDS = "crow.browser.tabs.ids"
        private const val KEY_SELECTED_ID = "crow.browser.tabs.selected"
        private const val KEY_TAB_PREFIX = "crow.browser.tabs.state."
        private const val KEY_URL = "crow.browser.tab.url"
        private const val KEY_TITLE = "crow.browser.tab.title"
        private const val KEY_IS_HOME = "crow.browser.tab.home"
        private const val PAGE_TRANSITION_MS = 180L
        private const val PAGE_ENTER_OFFSET_DP = 8
        private const val NEW_TAB_TRANSITION_MS = 220L
        private const val TAB_TRANSITION_MS = 200L
        private const val TAB_EXIT_TRANSITION_MS = 120L
    }
}

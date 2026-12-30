package dev.crow.browser

import org.junit.Assert.assertEquals
import org.junit.Test

class BackNavigationPolicyTest {
    @Test
    fun visibleKeyboardDismissesBeforePageNavigation() {
        assertEquals(
            BackNavigationAction.DISMISS_IME,
            BackNavigationPolicy.decide(
                imeVisible = true,
                isHome = false,
                canGoBack = true,
                tabCount = 1,
            ),
        )
    }

    @Test
    fun settingsReturnsToItsUnderlyingViewWithoutClosingTheTab() {
        assertEquals(
            BackNavigationAction.SHOW_HOME,
            BackNavigationPolicy.decide(
                isHome = false,
                isSettings = true,
                canGoBack = false,
                tabCount = 2,
            ),
        )
    }

    @Test
    fun settingsInTheOnlyTabStillReturnsToTheBrowser() {
        assertEquals(
            BackNavigationAction.SHOW_HOME,
            BackNavigationPolicy.decide(isHome = false, isSettings = true, canGoBack = true, tabCount = 1),
        )
    }

    @Test
    fun pageWithHistoryGoesBack() {
        assertEquals(
            BackNavigationAction.GO_BACK,
            BackNavigationPolicy.decide(isHome = false, canGoBack = true, tabCount = 1),
        )
    }

    @Test
    fun pageWithoutHistoryReturnsToNewTabPage() {
        assertEquals(
            BackNavigationAction.SHOW_HOME,
            BackNavigationPolicy.decide(isHome = false, canGoBack = false, tabCount = 1),
        )
    }

    @Test
    fun newTabPageClosesWhenAnotherTabRemains() {
        assertEquals(
            BackNavigationAction.CLOSE_TAB,
            BackNavigationPolicy.decide(isHome = true, canGoBack = true, tabCount = 2),
        )
    }

    @Test
    fun lastNewTabPageLeavesTheApp() {
        assertEquals(
            BackNavigationAction.EXIT,
            BackNavigationPolicy.decide(isHome = true, canGoBack = false, tabCount = 1),
        )
    }
}

package dev.crow.browser

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class WebViewCallbackPolicyTest {
    @Test
    fun lateCallbacksCannotReplaceSettingsPage() {
        assertFalse(WebViewCallbackPolicy.shouldUpdateVisiblePage(isHome = false, isSettings = true))
    }

    @Test
    fun lateCallbacksCannotReplaceTheNewTabPage() {
        assertFalse(WebViewCallbackPolicy.shouldUpdateVisiblePage(isHome = true))
        assertTrue(WebViewCallbackPolicy.shouldUpdateVisiblePage(isHome = false))
    }
}

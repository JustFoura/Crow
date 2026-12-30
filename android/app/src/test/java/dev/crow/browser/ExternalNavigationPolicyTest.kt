package dev.crow.browser

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ExternalNavigationPolicyTest {
    @Test
    fun externalLaunchRequiresMainFrameUserGesture() {
        assertTrue(ExternalNavigationPolicy.shouldLaunch("mailto", isMainFrame = true, hasGesture = true))
        assertFalse(ExternalNavigationPolicy.shouldLaunch("mailto", isMainFrame = false, hasGesture = true))
        assertFalse(ExternalNavigationPolicy.shouldLaunch("mailto", isMainFrame = true, hasGesture = false))
        assertFalse(ExternalNavigationPolicy.shouldLaunch("javascript", isMainFrame = true, hasGesture = true))
    }

    @Test
    fun intentTargetsCannotUseLocalOrInlineSchemes() {
        assertTrue(ExternalNavigationPolicy.isSafeIntentTarget("market"))
        assertTrue(ExternalNavigationPolicy.isSafeIntentTarget("https"))
        assertFalse(ExternalNavigationPolicy.isSafeIntentTarget("file"))
        assertFalse(ExternalNavigationPolicy.isSafeIntentTarget("content"))
        assertFalse(ExternalNavigationPolicy.isSafeIntentTarget("javascript"))
        assertFalse(ExternalNavigationPolicy.isSafeIntentTarget(null))
    }
}

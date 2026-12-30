package dev.crow.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AdTrackerBlockerTest {
    @Test
    fun blocksKnownAdDomain() {
        assertTrue(AdTrackerBlocker.shouldBlock("https://googletagmanager.com/gtag/js?id=G-1"))
    }

    @Test
    fun blocksSubdomains() {
        assertTrue(AdTrackerBlocker.shouldBlock("https://sub.googlesyndication.com/ads/js"))
    }

    @Test
    fun blocksTrackerAnalytics() {
        assertTrue(AdTrackerBlocker.shouldBlock("https://connect.facebook.net/en_US/sdk.js"))
        assertTrue(AdTrackerBlocker.shouldBlock("https://api.segment.io/v1/track"))
    }

    @Test
    fun blocksExpandedAdAndTrackerNetworks() {
        assertTrue(AdTrackerBlocker.shouldBlock("https://cdn.taboola.com/libtrc/loader.js"))
        assertTrue(AdTrackerBlocker.shouldBlock("https://sb.scorecardresearch.com/beacon.js"))
        assertTrue(AdTrackerBlocker.shouldBlock("https://pixel.quantserve.com/pixel"))
        assertTrue(AdTrackerBlocker.shouldBlock("https://static.ads-twitter.com/uwt.js"))
        assertTrue(AdTrackerBlocker.shouldBlock("https://app-measurement.com/a"))
        assertTrue(AdTrackerBlocker.shouldBlock("https://cdn.branch.io/branch-lite.js"))
        assertTrue(AdTrackerBlocker.shouldBlock("https://events.taboola.com/x"))
    }

    @Test
    fun blocksFingerprintingEndpoints() {
        assertTrue(AdTrackerBlocker.shouldBlock("https://fpapi.com/propagate"))
        assertTrue(AdTrackerBlocker.shouldBlock("https://fingerprint.com/v1/fp"))
        assertTrue(AdTrackerBlocker.shouldBlock("https://cloud.iesnare.com/snare.js"))
        assertTrue(AdTrackerBlocker.shouldBlock("https://deviceatlas.com/da.js"))
    }

    @Test
    fun neverBlocksGoogleCaptchaAndStaticAssets() {
        // The "I am not a robot" check loads from google.com and gstatic.com;
        // these must always pass through or the checkbox wedges.
        assertFalse(AdTrackerBlocker.shouldBlock("https://www.google.com/recaptcha/api.js"))
        assertFalse(AdTrackerBlocker.shouldBlock("https://www.gstatic.com/recaptcha/releases/x/recaptcha__en.js"))
        assertFalse(AdTrackerBlocker.shouldBlock("https://accounts.google.com/"))
        assertFalse(AdTrackerBlocker.shouldBlock("https://www.gstatic.com/some-library.js"))
    }

    @Test
    fun allowsOrdinarySites() {
        assertFalse(AdTrackerBlocker.shouldBlock("https://www.google.com/search?q=test"))
        assertFalse(AdTrackerBlocker.shouldBlock("https://example.com/page"))
        assertFalse(AdTrackerBlocker.shouldBlock("https://github.com"))
    }

    @Test
    fun ignoresNonHttpAndBlanks() {
        assertFalse(AdTrackerBlocker.shouldBlock(null))
        assertFalse(AdTrackerBlocker.shouldBlock(""))
        assertFalse(AdTrackerBlocker.shouldBlock("about:blank"))
        assertFalse(AdTrackerBlocker.shouldBlock("blob:https://example.com/abc"))
        assertFalse(AdTrackerBlocker.shouldBlock("data:text/html,hi"))
    }

    @Test
    fun doesNotOverBlockContainingSubstring() {
        // mygoogletagmanager.com is not googletagmanager.com domain
        assertFalse(AdTrackerBlocker.shouldBlock("https://mygoogletagmanager.com/x.js"))
        assertFalse(AdTrackerBlocker.shouldBlock("https://notdoubleclick.net.example.com/x"))
    }

    @Test
    fun blockedRequestsAreCountedForTheSession() {
        val before = AdTrackerBlocker.blocksThisSession()
        AdTrackerBlocker.noteBlocked()
        AdTrackerBlocker.noteBlocked()
        assertEquals(before + 2, AdTrackerBlocker.blocksThisSession())
    }
}

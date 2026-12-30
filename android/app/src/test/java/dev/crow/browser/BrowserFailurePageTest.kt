package dev.crow.browser

import org.junit.Assert.*
import org.junit.Test
import org.mozilla.geckoview.WebRequestError

class BrowserFailurePageTest {
    @Test
    fun certificateAndNetworkFailuresAreNotMisreportedAsMalware() {
        assertEquals(BrowserFailurePage.Kind.HARMFUL, BrowserFailurePage.kind(WebRequestError.ERROR_CATEGORY_SAFEBROWSING))
        assertEquals(BrowserFailurePage.Kind.SECURITY, BrowserFailurePage.kind(WebRequestError.ERROR_CATEGORY_SECURITY))
        assertEquals(BrowserFailurePage.Kind.NETWORK, BrowserFailurePage.kind(WebRequestError.ERROR_CATEGORY_NETWORK))
    }

    @Test
    fun untrustedFailureAddressesCannotInjectPageContentOrRequests() {
        val html = BrowserFailurePage.html("Blocked", "Try again", "<script src='https://evil.test/'></script>")
        assertFalse(html.contains("<script"))
        assertTrue(html.contains("&lt;script"))
        assertFalse(html.contains("<a "))
        assertFalse(html.contains("<img"))
    }
}

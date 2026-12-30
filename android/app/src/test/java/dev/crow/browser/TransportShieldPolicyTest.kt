package dev.crow.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.mozilla.geckoview.GeckoRuntimeSettings

class TransportShieldPolicyTest {
    @Test
    fun enabledDnsRequiresEncryptionWithoutNativeFallback() {
        assertEquals(GeckoRuntimeSettings.TRR_MODE_ONLY, TransportShieldPolicy.dnsMode(true))
        assertEquals("https://mozilla.cloudflare-dns.com/dns-query", TransportShieldPolicy.resolverUri)
    }

    @Test
    fun disablingDnsExplicitlyDisablesAutomaticProviderSelection() {
        assertEquals(GeckoRuntimeSettings.TRR_MODE_DISABLED, TransportShieldPolicy.dnsMode(false))
    }

    @Test
    fun disablingRegularHttpsOnlyKeepsPrivateTabsProtected() {
        assertEquals(GeckoRuntimeSettings.HTTPS_ONLY, TransportShieldPolicy.httpsMode(true))
        assertEquals(GeckoRuntimeSettings.HTTPS_ONLY_PRIVATE, TransportShieldPolicy.httpsMode(false))
    }

    @Test
    fun defaultsProtectNewInstallationsAndPlainHttpDownloads() {
        assertTrue(TransportShieldPolicy.ENCRYPTED_DNS_DEFAULT)
        assertTrue(TransportShieldPolicy.HTTPS_ONLY_DEFAULT)
        assertFalse(TransportShieldPolicy.allowDownload("http://example.com/file", true, false))
        assertFalse(TransportShieldPolicy.allowDownload("http://example.com/file", false, true))
        assertTrue(TransportShieldPolicy.allowDownload("https://example.com/file", true, true))
        assertTrue(TransportShieldPolicy.allowDownload("http://example.com/file", false, false))
        assertFalse(TransportShieldPolicy.allowDownload("file:///etc/passwd", false, false))
    }
}

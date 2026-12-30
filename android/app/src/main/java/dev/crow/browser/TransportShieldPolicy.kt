package dev.crow.browser

import java.net.URI
import org.mozilla.geckoview.GeckoRuntimeSettings

object TransportShieldPolicy {
    const val ENCRYPTED_DNS_DEFAULT = true
    const val HTTPS_ONLY_DEFAULT = true
    const val resolverUri = "https://mozilla.cloudflare-dns.com/dns-query"

    fun dnsMode(enabled: Boolean): Int =
        if (enabled) GeckoRuntimeSettings.TRR_MODE_ONLY else GeckoRuntimeSettings.TRR_MODE_DISABLED

    fun httpsMode(enabled: Boolean): Int =
        if (enabled) GeckoRuntimeSettings.HTTPS_ONLY else GeckoRuntimeSettings.HTTPS_ONLY_PRIVATE

    fun allowDownload(url: String, httpsOnly: Boolean, privateTab: Boolean): Boolean {
        val scheme = runCatching { URI(url).scheme?.lowercase() }.getOrNull()
        return scheme == "https" || (scheme == "http" && !httpsOnly && !privateTab)
    }
}

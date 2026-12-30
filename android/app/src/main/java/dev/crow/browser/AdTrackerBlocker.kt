package dev.crow.browser

/**
 * Pure policy for blocking ad, tracker and fingerprinting hosts.
 *
 * Data is a compact hardcoded domain list derived from well-known EasyList / Disconnect
 * domains (Google ads, DoubleClick, Facebook tracking, etc.). Matching is domain-based
 * (endsWith ".domain" or equals) to avoid over-blocking about:/blob:/data: URLs.
 */
object AdTrackerBlocker {
    private val blockedDomains = setOf(
        "googletagmanager.com",
        "googlesyndication.com",
        "doubleclick.net",
        "googleadservices.com",
        "google-analytics.com",
        "stats.g.doubleclick.net",
        "app-measurement.com",
        "facebook.net",
        "connect.facebook.net",
        "an.facebook.com",
        "analytics.facebook.com",
        "ads.tiktok.com",
        "analytics.tiktok.com",
        "analytics.twitter.com",
        "ads-twitter.com",
        "ads.linkedin.com",
        "segment.com",
        "api.segment.io",
        "cdn.segment.com",
        "mixpanel.com",
        "api.mixpanel.com",
        "hotjar.com",
        "static.hotjar.com",
        "fullstory.com",
        "mouseflow.com",
        "amplitude.com",
        "chartbeat.com",
        "branch.io",
        "appsflyer.com",
        "adjust.com",
        "kochava.com",
        "amazon-adsystem.com",
        "aax.amazon-adsystem.com",
        "s.amazon-adsystem.com",
        "adnxs.com",
        "ads.yahoo.com",
        "analytics.yahoo.com",
        "bat.bing.com",
        "c.bing.com",
        "clarity.microsoft.com",
        "taboola.com",
        "outbrain.com",
        "criteo.com",
        "criteo.net",
        "scorecardresearch.com",
        "quantserve.com",
        "moatads.com",
        "rubiconproject.com",
        "pubmatic.com",
        "openx.net",
        "smartadserver.com",
        "casalemedia.com",
        "sharethrough.com",
        "bidswitch.net",
        "3lift.com",
        "media.net",
        "mgid.com",
        "adroll.com",
        "teads.tv",
        "adsafeprotected.com",
        "exelator.com",
        "agkn.com",
        "tapad.com",
        "krxd.net",
        "bluekai.com",
    )

    private val fingerDomains = setOf(
        "fingerprint.com",
        "fpapi.com",
        "fpcdn.io",
        "iovation.com",
        "iesnare.com",
        "perimeterx.net",
        "deviceatlas.com",
    )

    private val adDomains = blockedDomains + fingerDomains

    fun domains(): List<String> = adDomains.toList()

    private val blockedCount = java.util.concurrent.atomic.AtomicLong()

    /** How many requests this session Crow has blocked (ads, trackers, fingerprinters). */
    fun blocksThisSession(): Long = blockedCount.get()

    internal fun noteBlocked() {
        blockedCount.incrementAndGet()
    }

    fun shouldBlock(url: String?): Boolean {
        if (url.isNullOrBlank()) return false
        val trimmed = url.trim()
        // Use java.net.URI instead of android.net.Uri so unit tests can run on JVM
        val uri = try { java.net.URI(trimmed) } catch (_: Exception) { return false }
        val scheme = uri.scheme?.lowercase() ?: return false
        if (scheme != "http" && scheme != "https") return false
        val host = uri.host?.lowercase() ?: hostFromAuthority(uri)?.lowercase() ?: return false
        if (host.isBlank()) return false
        return adDomains.any { d ->
            val domain = d.trim()
            host == domain || host.endsWith(".$domain")
        }
    }

    private fun hostFromAuthority(uri: java.net.URI): String? {
        val auth = uri.rawAuthority ?: return null
        val hostPart = auth.substringAfterLast('@')
        if (hostPart.isBlank()) return null
        val hostPort = hostPart.substringBefore(':')
        return if (hostPort.isBlank()) null else hostPort
    }

    /** Empty image for img blocks; empty script for script blocks; null if not blocking. */
    fun blockedResponse(request: android.webkit.WebResourceRequest): android.webkit.WebResourceResponse? {
        if (!shouldBlock(request.url.toString())) return null
        noteBlocked()
        val type = request.requestHeaders.keys.firstOrNull { it.equals("Accept", ignoreCase = true) }
        val accept = type?.let { request.requestHeaders[it] } ?: ""
        return if (accept.contains("image") || request.url.toString().matches(Regex(".*\\.(png|jpg|jpeg|gif|svg|webp|ico).*")) ) {
            android.webkit.WebResourceResponse(
                "image/gif", "UTF-8", 200, "OK",
                mapOf("Content-Length" to "43"), java.io.ByteArrayInputStream(EMPTY_GIF),
            )
        } else {
            android.webkit.WebResourceResponse(
                "application/javascript", "UTF-8", 200, "OK",
                mapOf("Content-Length" to "0"), java.io.ByteArrayInputStream(ByteArray(0)),
            )
        }
    }

    private val EMPTY_GIF = byteArrayOf(
        0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x01, 0x00, 0x01, 0x00,
        0x80.toByte(), 0x00, 0x00, 0xFF.toByte(), 0xFF.toByte(), 0xFF.toByte(),
        0x21, 0xF9.toByte(), 0x04, 0x01, 0x00, 0x00, 0x00, 0x00, 0x2C.toByte(),
        0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x02, 0x02,
        0x4C.toByte(), 0x01, 0x00, 0x3B.toByte(),
    )
}

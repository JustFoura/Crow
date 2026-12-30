package dev.crow.browser

/**
 * Pure policy for the default mobile user agent. Android WebView labels itself
 * with a "Version/4.0" token; Google serves bot-check captchas to that marker,
 * so Crow presents the same string as the Chrome browser instead.
 */
object UserAgentPolicy {
    private val webViewMarker = Regex("""\s*Version/\d+(\.\d+)*""")

    fun mobile(defaultUserAgent: String): String =
        defaultUserAgent.replace(webViewMarker, "").trim()
}

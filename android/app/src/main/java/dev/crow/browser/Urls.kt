package dev.crow.browser

import java.net.URI
import java.net.URLDecoder

/** URL presentation helpers shared by the chrome, suggestions and stores. */
object Urls {

    /** The short address shown while the address field is unfocused. */
    fun compactAddress(url: String): String {
        val trimmed = url.trim()
        if (trimmed.isEmpty() || trimmed == "about:blank") return ""
        val lower = trimmed.lowercase()
        if (!lower.startsWith("http://") && !lower.startsWith("https://")) return trimmed
        return try {
            val uri = URI(trimmed)
            val host = uri.host?.lowercase()?.removePrefix("www.").orEmpty()
            if (host.isBlank()) trimmed else {
                val port = if (uri.port > 0 && uri.port != 80 && uri.port != 443) ":${uri.port}" else ""
                host + port
            }
        } catch (_: Exception) {
            trimmed
        }
    }

    /** Scheme + host + optional port for http(s) URLs; used as the site key. */
    fun originOf(raw: String?): String? {
        val trimmed = raw?.trim().orEmpty()
        if (trimmed.isEmpty()) return null
        return try {
            val uri = URI(trimmed)
            val scheme = uri.scheme?.lowercase() ?: return null
            if (scheme != "http" && scheme != "https") return null
            val host = uri.host?.lowercase()?.takeIf { it.isNotBlank() } ?: return null
            val port = if (uri.port > 0 && uri.port != 80 && uri.port != 443) ":${uri.port}" else ""
            "$scheme://$host$port"
        } catch (_: Exception) {
            null
        }
    }

    /** Host of an http(s) URL without a leading "www.", or null. */
    fun hostOf(raw: String?): String? = try {
        val trimmed = raw?.trim().orEmpty()
        if (trimmed.isEmpty()) return null
        URI(trimmed).host?.lowercase()?.removePrefix("www.")?.takeIf { it.isNotBlank() }
    } catch (_: Exception) {
        null
    }

    /** Decodes one query parameter from a URL without touching Android classes. */
    fun queryParameter(url: String, name: String): String? {
        val query = url.substringAfter('?', "").substringBefore('#')
        if (query.isEmpty()) return null
        for (pair in query.split('&')) {
            val key = pair.substringBefore('=', "")
            if (key.equals(name, ignoreCase = true)) {
                val value = pair.substringAfter('=', "")
                return try {
                    URLDecoder.decode(value, "UTF-8")
                } catch (_: Exception) {
                    value
                }
            }
        }
        return null
    }
}

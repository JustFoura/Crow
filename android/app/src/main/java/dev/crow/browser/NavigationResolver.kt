package dev.crow.browser

import java.net.IDN
import java.net.Inet6Address
import java.net.InetAddress
import java.net.URI

object NavigationResolver {
    private val ipv4Pattern = Regex("\\d{1,3}(?:\\.\\d{1,3}){3}")

    fun resolve(input: String, engine: SearchEngine): String? =
        resolve(input) { query -> engine.searchUrl(query) }

    fun resolve(input: String, choice: EngineChoice, customEngines: List<CustomSearchEngine>): String? =
        resolve(input) { query -> choice.searchUrl(query, customEngines) }

    private fun resolve(input: String, search: (String) -> String): String? {
        val value = input.trim()
        if (value.isEmpty()) return null

        if (value.startsWith("http://", ignoreCase = true) ||
            value.startsWith("https://", ignoreCase = true) ||
            value.startsWith("about:", ignoreCase = true)
        ) {
            return value
        }

        return directHostUrl(value) ?: search(value)
    }

    private fun directHostUrl(input: String): String? {
        if (input.any(Char::isWhitespace)) return null

        if (ipv4Pattern.matches(input)) {
            return if (isValidIpv4(input)) "https://$input" else null
        }

        val bracketedIpv6 = input.startsWith("[") && input.endsWith("]")
        val ipv6Literal = if (bracketedIpv6) input.substring(1, input.length - 1) else input
        if (ipv6Literal.contains(":") && !input.contains("/") && isIpv6(ipv6Literal)) {
            return "https://[$ipv6Literal]"
        }

        val candidate = "https://$input"
        val uri = try {
            URI(candidate)
        } catch (_: Exception) {
            return null
        }
        if (uri.port > 65535) return null

        val host = uri.host?.removeSurrounding("[", "]")
            ?: hostFromAuthority(uri.rawAuthority)
            ?: return null

        if (host.contains(":")) return if (isIpv6(host)) candidate else null
        if (ipv4Pattern.matches(host)) return if (isValidIpv4(host)) candidate else null

        return if (host.equals("localhost", ignoreCase = true) || host.contains(".")) {
            candidate
        } else {
            null
        }
    }

    private fun hostFromAuthority(authority: String?): String? {
        val hostAndPort = authority?.substringAfterLast('@') ?: return null
        val host: String
        val portSuffix: String

        if (hostAndPort.startsWith("[")) {
            val closingBracket = hostAndPort.indexOf(']')
            if (closingBracket < 0) return null
            host = hostAndPort.substring(1, closingBracket)
            portSuffix = hostAndPort.substring(closingBracket + 1)
        } else {
            val colon = hostAndPort.lastIndexOf(':')
            if (colon >= 0) {
                if (hostAndPort.indexOf(':') != colon) return null
                host = hostAndPort.substring(0, colon)
                portSuffix = hostAndPort.substring(colon)
            } else {
                host = hostAndPort
                portSuffix = ""
            }
        }

        if (portSuffix.isNotEmpty()) {
            if (!portSuffix.startsWith(":") ||
                portSuffix.drop(1).isNotEmpty() &&
                (!portSuffix.drop(1).all(Char::isDigit) ||
                    portSuffix.drop(1).toIntOrNull()?.let { it <= 65535 } != true)
            ) {
                return null
            }
        }

        return try {
            if (host.contains(":")) host else IDN.toASCII(host)
        } catch (_: IllegalArgumentException) {
            null
        }
    }

    private fun isValidIpv4(value: String): Boolean =
        value.split('.').all { part -> part.toIntOrNull()?.let { it in 0..255 } == true }

    private fun isIpv6(value: String): Boolean =
        value.contains(":") && runCatching { InetAddress.getByName(value) is Inet6Address }.getOrDefault(false)
}

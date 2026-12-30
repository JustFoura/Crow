package dev.crow.browser

import org.json.JSONArray
import java.net.URLEncoder
import java.nio.charset.StandardCharsets

/** Address-bar suggestions ported from the desktop app's `src/suggestions.rs`. */
enum class SuggestionKind { BOOKMARK, HISTORY, SEARCH }

data class SuggestionItem(
    val kind: SuggestionKind,
    val label: String,
    val subtitle: String,
    /** Value handed to navigation: a URL for bookmarks/history, a query for searches. */
    val target: String,
)

object Suggestions {

    /** True only when the input is a search query, never a URL or local address. */
    fun shouldFetchRemote(input: String): Boolean {
        val trimmed = input.trim()
        if (trimmed.length < 2 || trimmed.length > 120) return false
        val lower = trimmed.lowercase()
        if (lower.startsWith("http://") || lower.startsWith("https://") ||
            lower.startsWith("about:") || lower.startsWith("file:") || lower.startsWith("chrome:")
        ) {
            return false
        }
        if (!trimmed.any(Char::isWhitespace)) {
            if (lower == "localhost" || lower.startsWith("localhost:")) return false
            if (ipv4Literal(trimmed) || trimmed.parseIpv6OrNull() != null) return false
            val hostPart = trimmed.substringBefore('/')
            if (hostPart.contains('.') && !hostPart.endsWith('.') && !hostPart.startsWith('.')) return false
        }
        return true
    }

    fun suggestEndpoint(choice: EngineChoice, query: String): String? {
        val encoded = URLEncoder.encode(query, StandardCharsets.UTF_8.name())
        return when (choice) {
            is EngineChoice.Builtin -> when (choice.engine) {
                SearchEngine.GOOGLE ->
                    "https://suggestqueries.google.com/complete/search?client=firefox&q=$encoded"
                SearchEngine.DUCKDUCKGO -> "https://duckduckgo.com/ac/?q=$encoded&type=list"
                SearchEngine.BING -> "https://api.bing.com/osjson.aspx?query=$encoded"
                SearchEngine.BRAVE -> "https://search.brave.com/api/suggest?q=$encoded"
            }
            is EngineChoice.Custom -> null
        }
    }

    /** Parses the OpenSearch JSON array shape: `["query", ["a", "b"]]`. */
    fun parseOpenSearch(body: String): List<String> = try {
        val array = JSONArray(body)
        val list = array.optJSONArray(1) ?: return emptyList()
        (0 until list.length())
            .mapNotNull { index -> list.optString(index).trim().takeIf { it.isNotEmpty() } }
            .distinct()
    } catch (_: Exception) {
        emptyList()
    }

    fun build(
        rawQuery: String,
        bookmarks: List<BookmarksStore.Bookmark>,
        history: List<HistoryLog.Entry>,
        remoteSuggestions: List<String>,
        engineLabel: String,
        maxItems: Int,
    ): List<SuggestionItem> {
        val query = rawQuery.trim()
        if (query.isEmpty() || maxItems <= 0) return emptyList()
        val needle = query.lowercase()
        val seenUrls = HashSet<String>()
        val seenQueries = HashSet<String>()

        val local = mutableListOf<Triple<Int, Long, SuggestionItem>>()
        for (bookmark in bookmarks) {
            val score = scoreEntry(needle, bookmark.title, bookmark.url)
            if (score > 0 && seenUrls.add(normalizeUrl(bookmark.url))) {
                val label = bookmark.title.trim().ifEmpty { Urls.compactAddress(bookmark.url) }
                local.add(
                    Triple(
                        score + 20,
                        bookmark.createdAt,
                        SuggestionItem(
                            SuggestionKind.BOOKMARK,
                            label,
                            Urls.compactAddress(bookmark.url),
                            bookmark.url,
                        ),
                    ),
                )
            }
        }

        val historyQueries = mutableListOf<String>()
        for (entry in history.asReversed()) {
            val pastQuery = entry.query?.trim()
            if (!pastQuery.isNullOrEmpty()) {
                val lower = pastQuery.lowercase()
                if (lower.contains(needle) && lower != needle &&
                    seenQueries.add(lower) && historyQueries.size < 3
                ) {
                    historyQueries.add(pastQuery)
                }
                continue
            }
            val score = scoreEntry(needle, entry.title, entry.url)
            if (score > 0 && seenUrls.add(normalizeUrl(entry.url))) {
                val label = entry.title.trim().ifEmpty { Urls.compactAddress(entry.url) }
                local.add(
                    Triple(
                        score,
                        entry.visitedAtMs,
                        SuggestionItem(
                            SuggestionKind.HISTORY,
                            label,
                            Urls.compactAddress(entry.url),
                            entry.url,
                        ),
                    ),
                )
            }
        }

        local.sortWith(compareByDescending<Triple<Int, Long, SuggestionItem>> { it.first }.thenByDescending { it.second })

        val out = ArrayList<SuggestionItem>(maxItems)
        val localCap = minOf(maxItems, 4)
        local.take(localCap).forEach { out.add(it.third) }

        for (pastQuery in historyQueries) {
            if (out.size >= maxItems) break
            out.add(
                SuggestionItem(
                    SuggestionKind.SEARCH,
                    pastQuery,
                    "Recent $engineLabel search",
                    pastQuery,
                ),
            )
        }

        for (term in remoteSuggestions) {
            if (out.size >= maxItems) break
            val trimmed = term.trim()
            val lower = trimmed.lowercase()
            if (trimmed.isEmpty() || lower == needle || !seenQueries.add(lower)) continue
            out.add(SuggestionItem(SuggestionKind.SEARCH, trimmed, "$engineLabel suggestion", trimmed))
        }
        return out
    }

    private fun normalizeUrl(url: String): String = url.trim().trimEnd('/').lowercase()

    private fun scoreEntry(needle: String, title: String, url: String): Int {
        val titleLower = title.lowercase()
        val urlLower = url.lowercase()
        val hostLower = Urls.compactAddress(url).lowercase()
        val hostBare = hostLower.removePrefix("www.")
        return when {
            hostBare.startsWith(needle) || hostLower.startsWith(needle) -> 100
            titleLower.startsWith(needle) -> 80
            hostBare.contains(needle) -> 60
            titleLower.contains(needle) -> 45
            urlLower.contains(needle) -> 30
            else -> 0
        }
    }

    private fun ipv4Literal(value: String): Boolean {
        val parts = value.split('.')
        if (parts.size != 4) return false
        return parts.all { part -> part.isNotEmpty() && part.all(Char::isDigit) && part.toIntOrNull() in 0..255 }
    }

    private fun String.parseIpv6OrNull(): String? {
        if (!contains(':')) return null
        return runCatching { java.net.InetAddress.getByName(this).hostAddress }.getOrNull()
    }
}

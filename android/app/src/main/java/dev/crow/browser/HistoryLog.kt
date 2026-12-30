package dev.crow.browser

import java.net.URI
import java.util.TimeZone

/** Pure logic for the browsing history log: recording, pruning, filtering, day buckets. */
object HistoryLog {
    const val CAP = 500

    data class Entry(
        val id: Long,
        val url: String,
        val title: String,
        val visitedAtMs: Long,
        val query: String? = null,
    )

    /** Newest first; consecutive repeats of the same URL (reloads) are not recorded twice. */
    fun record(entries: List<Entry>, url: String, title: String, visitedAtMs: Long, nextId: Long): List<Entry> {
        if (url.isBlank()) return entries
        if (entries.firstOrNull()?.url == url) return entries
        val updated = ArrayList<Entry>(minOf(entries.size + 1, CAP))
        updated.add(Entry(nextId, url, title.ifBlank { url }, visitedAtMs, searchQueryFromUrl(url)))
        for (entry in entries) {
            if (updated.size >= CAP) break
            updated.add(entry)
        }
        return updated
    }

    fun deleteIds(entries: List<Entry>, ids: Set<Long>): List<Entry> =
        entries.filterNot { it.id in ids }

    fun search(entries: List<Entry>, query: String): List<Entry> {
        val q = query.trim()
        if (q.isEmpty()) return entries
        return entries.filter {
            it.title.contains(q, true) || it.url.contains(q, true) ||
                (it.query?.contains(q, true) == true)
        }
    }

    /** Extracts the query text from a known search-results URL, as desktop does. */
    fun searchQueryFromUrl(url: String): String? {
        val uri = try {
            URI(url)
        } catch (_: Exception) {
            return null
        }
        val scheme = uri.scheme?.lowercase()
        if (scheme != "http" && scheme != "https") return null
        val host = uri.host?.lowercase()?.removePrefix("www.") ?: return null
        val path = uri.path.orEmpty()
        val param = when (host) {
            "google.com" -> if (path.startsWith("/search")) "q" else null
            "duckduckgo.com" -> "q"
            "bing.com" -> if (path.startsWith("/search")) "q" else null
            "search.brave.com" -> if (path.startsWith("/search")) "q" else null
            else -> null
        } ?: return null
        val query = Urls.queryParameter(url, param)?.trim()?.takeIf { it.isNotEmpty() } ?: return null
        return query.take(160)
    }

    /** Whole-day bucket index: 0 = today, 1 = yesterday, 2 = two days ago, ... */
    fun dayBucket(visitedAtMs: Long, nowMs: Long, tz: TimeZone): Int {
        val localVisitedDays = (visitedAtMs + tz.getOffset(visitedAtMs)) / MILLIS_PER_DAY
        val localNowDays = (nowMs + tz.getOffset(nowMs)) / MILLIS_PER_DAY
        return (localNowDays - localVisitedDays).toInt()
    }

    private const val MILLIS_PER_DAY = 86_400_000L
}

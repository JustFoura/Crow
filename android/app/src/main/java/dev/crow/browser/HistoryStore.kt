package dev.crow.browser

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.concurrent.Executors

/**
 * File-backed browsing history: a JSON list in filesDir, newest first, capped by
 * [HistoryLog.CAP]. Writes happen on a background thread; reads are synchronized.
 */
class HistoryStore(context: Context) {
    private val file = File(context.filesDir, "history.json")
    private val io = Executors.newSingleThreadExecutor()
    private var entries: List<HistoryLog.Entry> = load()
    private var nextId: Long = (entries.maxOfOrNull { it.id } ?: 0L) + 1L

    @Synchronized
    fun all(): List<HistoryLog.Entry> = entries

    @Synchronized
    fun search(query: String): List<HistoryLog.Entry> = HistoryLog.search(entries, query)

    @Synchronized
    fun record(url: String, title: String, visitedAtMs: Long, query: String? = null) {
        var updated = HistoryLog.record(entries, url, title, visitedAtMs, nextId)
        if (query != null && updated !== entries && updated.firstOrNull()?.url == url && url.isNotBlank()) {
            // Callers that already resolved a search query keep it on the new entry.
            val head = updated.first()
            if (head.query == null && entries.firstOrNull()?.url != url) {
                updated = listOf(head.copy(query = query.trim().take(160).takeIf { it.isNotEmpty() })) + updated.drop(1)
            }
        }
        if (updated !== entries) {
            nextId++
            entries = updated
            scheduleSave()
        }
    }

    @Synchronized
    fun delete(ids: Set<Long>) {
        if (ids.isEmpty()) return
        entries = HistoryLog.deleteIds(entries, ids)
        scheduleSave()
    }

    @Synchronized
    fun clear() {
        if (entries.isEmpty()) return
        entries = emptyList()
        scheduleSave()
    }

    fun destroy() {
        val snapshot = synchronized(this) { entries }
        io.execute { save(snapshot) }
        io.shutdown()
    }

    private fun scheduleSave() {
        val snapshot = entries
        io.execute { save(snapshot) }
    }

    private fun load(): List<HistoryLog.Entry> = try {
        val array = JSONArray(file.readText())
        (0 until array.length()).map { index ->
            val item = array.getJSONObject(index)
            HistoryLog.Entry(
                id = item.getLong("id"),
                url = item.getString("url"),
                title = item.optString("title", item.getString("url")),
                visitedAtMs = item.getLong("visitedAt"),
                query = item.optString("query").takeIf { it.isNotBlank() },
            )
        }
    } catch (_: Exception) {
        emptyList()
    }

    private fun save(list: List<HistoryLog.Entry>) {
        try {
            val array = JSONArray()
            list.forEach { entry ->
                array.put(JSONObject().apply {
                    put("id", entry.id)
                    put("url", entry.url)
                    put("title", entry.title)
                    put("visitedAt", entry.visitedAtMs)
                    entry.query?.let { put("query", it) }
                })
            }
            // Write-then-rename so a crash mid-write can never truncate the log.
            val temp = File(file.parentFile, file.name + ".tmp")
            temp.writeText(array.toString())
            if (!temp.renameTo(file)) {
                file.writeText(array.toString())
                temp.delete()
            }
        } catch (_: Exception) {
            // a failed history save must never take the browser down
        }
    }
}

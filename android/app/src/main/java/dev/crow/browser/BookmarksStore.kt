package dev.crow.browser

import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.concurrent.Executors

/**
 * File-backed bookmarks with folders, ids and timestamps, mirroring the desktop
 * bookmark model. Old URL/title line files migrate into the default folder.
 */
class BookmarksStore(private val file: File) {
    data class Bookmark(
        val id: Long,
        val url: String,
        val title: String,
        val folder: String = DEFAULT_FOLDER,
        val createdAt: Long = 0L,
    )

    private val io = Executors.newSingleThreadExecutor()
    private var entries: List<Bookmark> = load()
    private var nextId: Long = (entries.maxOfOrNull { it.id } ?: 0L) + 1L

    @Synchronized
    fun all(): List<Bookmark> = entries

    @Synchronized
    fun isBookmarked(url: String): Boolean = entries.any { it.url == url }

    @Synchronized
    fun bookmarkForUrl(url: String): Bookmark? = entries.firstOrNull { it.url == url }

    @Synchronized
    fun add(url: String, title: String, folder: String = DEFAULT_FOLDER, createdAt: Long = 0L): Bookmark? {
        val clean = url.trim()
        if (clean.isEmpty()) return null
        entries.firstOrNull { it.url == clean }?.let { return it }
        val bookmark = Bookmark(
            id = nextId++,
            url = clean,
            title = title.trim(),
            folder = normalizeFolder(folder),
            createdAt = createdAt,
        )
        entries = entries + bookmark
        scheduleSave()
        return bookmark
    }

    @Synchronized
    fun update(id: Long, title: String, folder: String): Bookmark? {
        val index = entries.indexOfFirst { it.id == id }
        if (index < 0) return null
        val updated = entries[index].copy(title = title.trim(), folder = normalizeFolder(folder))
        entries = entries.toMutableList().also { it[index] = updated }
        scheduleSave()
        return updated
    }

    @Synchronized
    fun remove(id: Long) {
        if (entries.none { it.id == id }) return
        entries = entries.filterNot { it.id == id }
        scheduleSave()
    }

    @Synchronized
    fun remove(url: String) {
        if (entries.none { it.url == url }) return
        entries = entries.filterNot { it.url == url }
        scheduleSave()
    }

    @Synchronized
    fun folders(): List<String> = foldersFor(entries)

    @Synchronized
    fun search(query: String, folder: String? = null): List<Bookmark> =
        entries.filter { matches(it, folder, query) }

    fun destroy() {
        synchronized(this) { save(entries) }
        io.shutdown()
    }

    private fun scheduleSave() {
        // A queued writer must never overwrite a newer synchronous final save.
        io.execute { synchronized(this) { save(entries) } }
    }

    private fun load(): List<Bookmark> {
        val text = try {
            file.readText()
        } catch (_: Throwable) {
            return emptyList()
        }
        if (text.isBlank()) return emptyList()
        if (text.trimStart().startsWith("[")) {
            return try {
                decodeJson(text)
            } catch (_: Throwable) {
                emptyList()
            }
        }
        // Legacy format: one bookmark per line, URL then tab then title.
        return parseLegacy(text)
    }

    private fun save(list: List<Bookmark>) = try {
        val pending = File(file.parentFile, "${file.name}.tmp")
        pending.writeText(encodeJson(list))
        java.nio.file.Files.move(
            pending.toPath(),
            file.toPath(),
            java.nio.file.StandardCopyOption.ATOMIC_MOVE,
            java.nio.file.StandardCopyOption.REPLACE_EXISTING,
        )
    } catch (_: Throwable) {
    }

    companion object {
        const val DEFAULT_FOLDER = "Bookmarks Bar"

        fun normalizeFolder(folder: String): String =
            folder.trim().ifEmpty { DEFAULT_FOLDER }

        /** Default folder first, then custom folders sorted by lowercase name. */
        fun foldersFor(bookmarks: List<Bookmark>): List<String> {
            val extras = bookmarks
                .map { normalizeFolder(it.folder) }
                .filter { it != DEFAULT_FOLDER }
                .distinct()
                .sortedBy { it.lowercase() }
            return listOf(DEFAULT_FOLDER) + extras
        }

        fun matches(bookmark: Bookmark, folder: String?, query: String): Boolean {
            val selected = folder?.trim()?.takeIf { it.isNotEmpty() }
            if (selected != null && normalizeFolder(bookmark.folder) != selected) return false
            val q = query.trim()
            if (q.isEmpty()) return true
            return bookmark.title.contains(q, true) || bookmark.url.contains(q, true) ||
                normalizeFolder(bookmark.folder).contains(q, true)
        }

        internal fun encodeJson(bookmarks: List<Bookmark>): String {
            val array = JSONArray()
            bookmarks.forEach { bookmark ->
                array.put(JSONObject().apply {
                    put("id", bookmark.id)
                    put("url", bookmark.url)
                    put("title", bookmark.title)
                    put("folder", normalizeFolder(bookmark.folder))
                    put("createdAt", bookmark.createdAt)
                })
            }
            return array.toString()
        }

        internal fun decodeJson(text: String): List<Bookmark> {
            val array = JSONArray(text)
            return (0 until array.length()).mapNotNull { index ->
                val item = array.optJSONObject(index) ?: return@mapNotNull null
                val url = item.optString("url").trim().takeIf { it.isNotEmpty() } ?: return@mapNotNull null
                Bookmark(
                    id = item.optLong("id", (index + 1).toLong()),
                    url = url,
                    title = item.optString("title").trim(),
                    folder = normalizeFolder(item.optString("folder")),
                    createdAt = item.optLong("createdAt", 0L),
                )
            }
        }

        internal fun parseLegacy(text: String): List<Bookmark> =
            text.lines().filter { it.isNotBlank() }.mapIndexed { index, line ->
                val url = line.substringBefore('\t').trim()
                val title = line.substringAfter('\t', "").trim()
                Bookmark(
                    id = (index + 1).toLong(),
                    url = url,
                    title = title,
                    folder = DEFAULT_FOLDER,
                    createdAt = 0L,
                )
            }.filter { it.url.isNotEmpty() }
    }
}

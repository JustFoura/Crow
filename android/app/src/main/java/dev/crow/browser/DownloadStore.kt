package dev.crow.browser

import org.json.JSONArray
import org.json.JSONObject
import java.io.File

enum class DownloadState(val label: String) {
    IN_PROGRESS("Downloading"),
    FAILED("Failed"),
    DONE("Done"),
}

data class DownloadRecord(
    val guid: String,
    val url: String,
    val filename: String,
    val path: String? = null,
    val state: DownloadState,
    val receivedBytes: Long = 0L,
    val totalBytes: Long = 0L,
    val startedAtMs: Long,
    val error: String? = null,
) {
    val progress: Float
        get() = if (totalBytes > 0) (receivedBytes.toFloat() / totalBytes).coerceIn(0f, 1f) else 0f
}

object DownloadOrder {
    /** Current (in progress) at top, then failed, then done; newest first in each group. */
    fun sortedIndices(downloads: List<DownloadRecord>): List<Int> =
        downloads.indices.sortedWith(
            compareBy<Int> { index ->
                when (downloads[index].state) {
                    DownloadState.IN_PROGRESS -> 0
                    DownloadState.FAILED -> 1
                    DownloadState.DONE -> 2
                }
            }.thenByDescending { index -> downloads[index].startedAtMs }
                .thenByDescending { index -> index },
        )

    fun sorted(downloads: List<DownloadRecord>): List<DownloadRecord> =
        sortedIndices(downloads).map { downloads[it] }
}

/** File-backed download records, JSON in app-private storage. */
class DownloadStore(context: android.content.Context) {
    private val file = File(context.filesDir, "downloads.json")
    private var entries: List<DownloadRecord> = load()
    private val lock = Any()

    fun all(): List<DownloadRecord> = synchronized(lock) { entries }

    fun sorted(): List<DownloadRecord> = DownloadOrder.sorted(all())

    fun add(record: DownloadRecord) {
        synchronized(lock) {
            entries = entries.filterNot { it.guid == record.guid } + record
            saveLocked()
        }
    }

    fun update(guid: String, transform: (DownloadRecord) -> DownloadRecord) {
        synchronized(lock) {
            val index = entries.indexOfFirst { it.guid == guid }
            if (index < 0) return
            val updated = entries.toMutableList()
            updated[index] = transform(updated[index])
            entries = updated
            saveLocked()
        }
    }

    fun remove(guid: String) {
        synchronized(lock) {
            if (entries.none { it.guid == guid }) return
            entries = entries.filterNot { it.guid == guid }
            saveLocked()
        }
    }

    fun clearFinished() {
        synchronized(lock) {
            entries = entries.filter { it.state == DownloadState.IN_PROGRESS }
            saveLocked()
        }
    }

    private fun load(): List<DownloadRecord> = try {
        val text = file.readText()
        if (text.isBlank()) emptyList() else decode(text)
    } catch (_: Exception) {
        emptyList()
    }

    private fun saveLocked() = try {
        val pending = File(file.parentFile, "${file.name}.tmp")
        pending.writeText(encode(entries))
        java.nio.file.Files.move(
            pending.toPath(),
            file.toPath(),
            java.nio.file.StandardCopyOption.ATOMIC_MOVE,
            java.nio.file.StandardCopyOption.REPLACE_EXISTING,
        )
    } catch (_: Exception) {
    }

    companion object {
        fun encode(downloads: List<DownloadRecord>): String {
            val array = JSONArray()
            downloads.forEach { item ->
                array.put(JSONObject().apply {
                    put("guid", item.guid)
                    put("url", item.url)
                    put("filename", item.filename)
                    item.path?.let { put("path", it) }
                    put("state", item.state.name.lowercase())
                    put("receivedBytes", item.receivedBytes)
                    put("totalBytes", item.totalBytes)
                    put("startedAt", item.startedAtMs)
                    item.error?.let { put("error", it) }
                })
            }
            return array.toString()
        }

        fun decode(text: String): List<DownloadRecord> {
            val array = JSONArray(text)
            return (0 until array.length()).mapNotNull { index ->
                val item = array.optJSONObject(index) ?: return@mapNotNull null
                val guid = item.optString("guid").takeIf { it.isNotBlank() } ?: return@mapNotNull null
                val state = when (item.optString("state").lowercase()) {
                    "in_progress" -> DownloadState.IN_PROGRESS
                    "failed" -> DownloadState.FAILED
                    else -> DownloadState.DONE
                }
                DownloadRecord(
                    guid = guid,
                    url = item.optString("url"),
                    filename = item.optString("filename"),
                    path = item.optString("path").takeIf { it.isNotBlank() },
                    state = state,
                    receivedBytes = item.optLong("receivedBytes", 0L),
                    totalBytes = item.optLong("totalBytes", 0L),
                    startedAtMs = item.optLong("startedAt", 0L),
                    error = item.optString("error").takeIf { it.isNotBlank() },
                )
            }
        }
    }
}

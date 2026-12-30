package dev.crow.browser

import org.json.JSONArray
import org.json.JSONObject
import java.io.File

data class SavedTab(
    val tabId: Long,
    val url: String,
    val title: String,
    val pinned: Boolean = false,
    val folderId: Long? = null,
)

data class TabFolder(
    val id: Long,
    val name: String,
    val collapsed: Boolean = false,
)

data class SessionSnapshot(
    val tabs: List<SavedTab> = emptyList(),
    val folders: List<TabFolder> = emptyList(),
    val activeTab: Int = 0,
)

sealed class StartupPlan {
    data class AutoRestore(val snapshot: SessionSnapshot) : StartupPlan()
    data class CrashPrompt(val snapshot: SessionSnapshot) : StartupPlan()
    data class FreshWithLastSession(val last: SessionSnapshot) : StartupPlan()
    data object Fresh : StartupPlan()
}

/** Startup restore rules ported from desktop's `plan_startup_restore`. */
object SessionPlan {
    fun hasRestorableTabs(tabs: List<SavedTab>): Boolean =
        tabs.any { it.url.trim().isNotEmpty() && it.url.trim() != "about:blank" }

    fun sanitize(snapshot: SessionSnapshot): SessionSnapshot {
        val folderIds = snapshot.folders.map { it.id }.toSet()
        val tabs = snapshot.tabs.mapNotNull { tab ->
            if (tab.url.isBlank() && tab.title.isBlank()) null
            else tab.copy(folderId = tab.folderId?.takeIf { it in folderIds && !tab.pinned })
        }
        val usedFolders = tabs.mapNotNull { it.folderId }.toSet()
        val folders = snapshot.folders.filter { it.id in usedFolders }
        val active = snapshot.activeTab.coerceIn(0, (tabs.size - 1).coerceAtLeast(0))
        return SessionSnapshot(tabs = tabs, folders = folders, activeTab = active)
    }

    fun plan(
        cleanExit: Boolean,
        saved: SessionSnapshot,
        lastSession: SessionSnapshot?,
        reopenLastSession: Boolean,
    ): StartupPlan {
        val savedClean = sanitize(saved)
        val lastClean = lastSession?.let(::sanitize)?.takeIf { hasRestorableTabs(it.tabs) }
        if (!cleanExit && hasRestorableTabs(savedClean.tabs)) {
            return StartupPlan.CrashPrompt(savedClean)
        }
        if (reopenLastSession && hasRestorableTabs(savedClean.tabs)) {
            return StartupPlan.AutoRestore(savedClean)
        }
        if (lastClean != null) return StartupPlan.FreshWithLastSession(lastClean)
        return StartupPlan.Fresh
    }
}

data class StoredSession(
    val cleanExit: Boolean = true,
    val saved: SessionSnapshot = SessionSnapshot(),
    val lastSession: SessionSnapshot = SessionSnapshot(),
)

/** JSON file for the live session and the previous clean session. */
class SessionStore(private val file: File) {
    var cleanExit: Boolean = true
        private set
    var saved: SessionSnapshot = SessionSnapshot()
        private set
    var lastSession: SessionSnapshot = SessionSnapshot()
        private set

    init {
        load()
    }

    fun load() {
        val text = try {
            file.readText()
        } catch (_: Throwable) {
            return
        }
        if (text.isBlank()) return
        runCatching {
            val json = JSONObject(text)
            cleanExit = json.optBoolean("cleanExit", true)
            saved = SessionCodec.decodeSnapshot(json.optJSONObject("saved"))
            lastSession = SessionCodec.decodeSnapshot(json.optJSONObject("last"))
        }
    }

    /** Saves the running tabs while marking the exit as not yet clean. */
    fun saveRunning(snapshot: SessionSnapshot) {
        saved = snapshot
        cleanExit = false
        write()
    }

    /** Saves a clean exit; the previous session also points at these tabs. */
    fun saveClean(snapshot: SessionSnapshot) {
        saved = snapshot
        lastSession = snapshot
        cleanExit = true
        write()
    }

    fun rememberLastSession(snapshot: SessionSnapshot) {
        lastSession = snapshot
        cleanExit = true
        write()
    }

    private fun write() {
        runCatching {
            val pending = File(file.parentFile, "${file.name}.tmp")
            pending.writeText(SessionCodec.encode(StoredSession(cleanExit, saved, lastSession)))
            java.nio.file.Files.move(
                pending.toPath(),
                file.toPath(),
                java.nio.file.StandardCopyOption.ATOMIC_MOVE,
                java.nio.file.StandardCopyOption.REPLACE_EXISTING,
            )
        }
    }
}

internal object SessionCodec {
    fun encode(session: StoredSession): String = JSONObject().apply {
        put("cleanExit", session.cleanExit)
        put("saved", encodeSnapshot(session.saved))
        put("last", encodeSnapshot(session.lastSession))
    }.toString()

    fun encodeSnapshot(snapshot: SessionSnapshot): JSONObject = JSONObject().apply {
        val tabs = JSONArray()
        snapshot.tabs.forEach { tab ->
            tabs.put(JSONObject().apply {
                put("tabId", tab.tabId)
                put("url", tab.url)
                put("title", tab.title)
                put("pinned", tab.pinned)
                tab.folderId?.let { put("folderId", it) }
            })
        }
        put("tabs", tabs)
        val folders = JSONArray()
        snapshot.folders.forEach { folder ->
            folders.put(JSONObject().apply {
                put("id", folder.id)
                put("name", folder.name)
                put("collapsed", folder.collapsed)
            })
        }
        put("folders", folders)
        put("activeTab", snapshot.activeTab)
    }

    fun decodeSnapshot(json: JSONObject?): SessionSnapshot {
        if (json == null) return SessionSnapshot()
        val tabs = json.optJSONArray("tabs") ?: JSONArray()
        val savedTabs = (0 until tabs.length()).mapNotNull { index ->
            val item = tabs.optJSONObject(index) ?: return@mapNotNull null
            SavedTab(
                tabId = item.optLong("tabId", (index + 1).toLong()),
                url = item.optString("url"),
                title = item.optString("title"),
                pinned = item.optBoolean("pinned", false),
                folderId = if (item.has("folderId")) item.optLong("folderId") else null,
            )
        }
        val folders = json.optJSONArray("folders") ?: JSONArray()
        val savedFolders = (0 until folders.length()).mapNotNull { index ->
            val item = folders.optJSONObject(index) ?: return@mapNotNull null
            TabFolder(
                id = item.optLong("id", (index + 1).toLong()),
                name = item.optString("name"),
                collapsed = item.optBoolean("collapsed", false),
            )
        }
        return SessionSnapshot(savedTabs, savedFolders, json.optInt("activeTab", 0))
    }
}

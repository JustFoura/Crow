package dev.crow.browser

import org.json.JSONObject

/** Site capabilities Crow can ask about, matching the desktop Permissions section. */
enum class SitePermission(val key: String, val label: String) {
    CAMERA("camera", "Camera"),
    MICROPHONE("microphone", "Microphone"),
    LOCATION("location", "Location"),
    NOTIFICATIONS("notifications", "Notifications"),
    DOWNLOADS("downloads", "Downloads");

    companion object {
        val ALL: List<SitePermission> = entries
        fun fromKey(key: String?): SitePermission? = entries.firstOrNull { it.key == key }
    }
}

enum class PermissionDecision(val key: String, val label: String) {
    ASK("ask", "Ask"),
    ALLOW("allow", "Allow"),
    BLOCK("block", "Block");

    /** Per-site chips cycle Allow -> Block -> Ask on tap, as on desktop. */
    fun next(): PermissionDecision = when (this) {
        ALLOW -> BLOCK
        BLOCK -> ASK
        ASK -> ALLOW
    }

    companion object {
        fun fromKey(key: String?): PermissionDecision? = entries.firstOrNull { it.key == key }
    }
}

data class PermissionDefaults(
    val camera: PermissionDecision = PermissionDecision.ASK,
    val microphone: PermissionDecision = PermissionDecision.ASK,
    val location: PermissionDecision = PermissionDecision.ASK,
    val notifications: PermissionDecision = PermissionDecision.ASK,
    val downloads: PermissionDecision = PermissionDecision.ASK,
) {
    fun get(kind: SitePermission): PermissionDecision = when (kind) {
        SitePermission.CAMERA -> camera
        SitePermission.MICROPHONE -> microphone
        SitePermission.LOCATION -> location
        SitePermission.NOTIFICATIONS -> notifications
        SitePermission.DOWNLOADS -> downloads
    }

    fun with(kind: SitePermission, decision: PermissionDecision): PermissionDefaults = when (kind) {
        SitePermission.CAMERA -> copy(camera = decision)
        SitePermission.MICROPHONE -> copy(microphone = decision)
        SitePermission.LOCATION -> copy(location = decision)
        SitePermission.NOTIFICATIONS -> copy(notifications = decision)
        SitePermission.DOWNLOADS -> copy(downloads = decision)
    }
}

object Permissions {
    /** Desktop rule: a non-Ask per-site override wins, otherwise the default applies. */
    fun effective(
        origin: String?,
        kind: SitePermission,
        sitePermissions: Map<String, Map<SitePermission, PermissionDecision>>,
        defaults: PermissionDefaults,
    ): PermissionDecision {
        val key = origin?.trim()?.lowercase()?.takeIf { it.isNotEmpty() }
        if (key != null) {
            val override = sitePermissions[key]?.get(kind)
            if (override != null && override != PermissionDecision.ASK) return override
        }
        return defaults.get(kind)
    }

    /** Default choices offered per permission in Settings (desktop exposes Allow for downloads only). */
    fun defaultChoices(kind: SitePermission): List<PermissionDecision> =
        if (kind == SitePermission.DOWNLOADS) {
            listOf(PermissionDecision.ASK, PermissionDecision.ALLOW, PermissionDecision.BLOCK)
        } else {
            listOf(PermissionDecision.ASK, PermissionDecision.BLOCK)
        }

    fun setSite(
        sites: Map<String, Map<SitePermission, PermissionDecision>>,
        origin: String,
        kind: SitePermission,
        decision: PermissionDecision,
    ): Map<String, Map<SitePermission, PermissionDecision>> {
        val key = origin.trim().lowercase()
        if (key.isEmpty()) return sites
        val current = sites[key].orEmpty().toMutableMap()
        if (decision == PermissionDecision.ASK) current.remove(kind) else current[kind] = decision
        val updated = sites.toMutableMap()
        if (current.isEmpty()) updated.remove(key) else updated[key] = current
        return updated
    }

    fun resetSite(
        sites: Map<String, Map<SitePermission, PermissionDecision>>,
        origin: String,
    ): Map<String, Map<SitePermission, PermissionDecision>> =
        sites - origin.trim().lowercase()

    fun encodeDefaults(defaults: PermissionDefaults): String = JSONObject().apply {
        SitePermission.ALL.forEach { kind -> put(kind.key, defaults.get(kind).key) }
    }.toString()

    fun decodeDefaults(raw: String?): PermissionDefaults {
        if (raw.isNullOrBlank()) return PermissionDefaults()
        return try {
            val json = JSONObject(raw)
            var defaults = PermissionDefaults()
            SitePermission.ALL.forEach { kind ->
                PermissionDecision.fromKey(json.optString(kind.key))?.let { decision ->
                    defaults = defaults.with(kind, decision)
                }
            }
            defaults
        } catch (_: Exception) {
            PermissionDefaults()
        }
    }

    fun encodeSites(sites: Map<String, Map<SitePermission, PermissionDecision>>): String {
        val root = JSONObject()
        sites.toSortedMap().forEach { (origin, map) ->
            if (map.isEmpty()) return@forEach
            val entry = JSONObject()
            map.toSortedMap().forEach { (kind, decision) ->
                if (decision != PermissionDecision.ASK) entry.put(kind.key, decision.key)
            }
            if (entry.length() > 0) root.put(origin, entry)
        }
        return root.toString()
    }

    fun decodeSites(raw: String?): Map<String, Map<SitePermission, PermissionDecision>> {
        if (raw.isNullOrBlank()) return emptyMap()
        return try {
            val root = JSONObject(raw)
            val result = mutableMapOf<String, Map<SitePermission, PermissionDecision>>()
            val origins = root.keys()
            while (origins.hasNext()) {
                val origin = origins.next().trim().lowercase()
                val entry = root.optJSONObject(origin) ?: continue
                val map = mutableMapOf<SitePermission, PermissionDecision>()
                val keys = entry.keys()
                while (keys.hasNext()) {
                    val key = keys.next()
                    val permission = SitePermission.fromKey(key) ?: continue
                    val decision = PermissionDecision.fromKey(entry.optString(key)) ?: continue
                    if (decision != PermissionDecision.ASK) map[permission] = decision
                }
                if (map.isNotEmpty()) result[origin] = map
            }
            result
        } catch (_: Exception) {
            emptyMap()
        }
    }
}

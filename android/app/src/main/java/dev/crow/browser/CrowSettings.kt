package dev.crow.browser

import android.content.Context
import android.content.SharedPreferences

enum class SidebarSide(val key: String, val label: String) {
    RIGHT("right", "Right"),
    LEFT("left", "Left");

    companion object {
        fun fromKey(value: String?): SidebarSide = entries.firstOrNull { it.key == value } ?: RIGHT
    }
}

/**
 * Typed access to Crow's settings. Privacy keys keep the names the old mobile
 * app and [CrowRuntime] already use, so existing installs carry their
 * protection choices over.
 */
class CrowSettings(private val preferences: SharedPreferences) {

    var themeMode: ThemeMode
        get() {
            val stored = preferences.getString(KEY_THEME_MODE, null)
            if (stored != null) return ThemeMode.fromKey(stored)
            val migrated = migrateLegacyTheme()
            preferences.edit().putString(KEY_THEME_MODE, migrated.key).apply()
            return migrated
        }
        set(value) {
            preferences.edit().putString(KEY_THEME_MODE, value.key).apply()
        }

    private fun migrateLegacyTheme(): ThemeMode {
        val legacyTheme = preferences.getString(LEGACY_THEME, null)
        if (legacyTheme != null) {
            return if (legacyTheme == "glacier_day") ThemeMode.LIGHT else ThemeMode.DARK
        }
        if (preferences.contains(LEGACY_DARK_THEME)) {
            return if (preferences.getBoolean(LEGACY_DARK_THEME, true)) ThemeMode.DARK else ThemeMode.LIGHT
        }
        return ThemeMode.DARK
    }

    var sidebarSide: SidebarSide
        get() = SidebarSide.fromKey(preferences.getString(KEY_SIDEBAR_SIDE, null))
        set(value) = preferences.edit().putString(KEY_SIDEBAR_SIDE, value.key).apply()

    var sidebarVisible: Boolean
        get() = preferences.getBoolean(KEY_SIDEBAR_VISIBLE, true)
        set(value) = preferences.edit().putBoolean(KEY_SIDEBAR_VISIBLE, value).apply()

    var compactTabs: Boolean
        get() = preferences.getBoolean(KEY_COMPACT_TABS, false)
        set(value) = preferences.edit().putBoolean(KEY_COMPACT_TABS, value).apply()

    var bookmarksBarVisible: Boolean
        get() = preferences.getBoolean(KEY_BOOKMARKS_BAR, false)
        set(value) = preferences.edit().putBoolean(KEY_BOOKMARKS_BAR, value).apply()

    var reopenLastSession: Boolean
        get() = preferences.getBoolean(KEY_REOPEN_LAST, true)
        set(value) = preferences.edit().putBoolean(KEY_REOPEN_LAST, value).apply()

    var searchSuggestions: Boolean
        get() = preferences.getBoolean(KEY_SEARCH_SUGGESTIONS, true)
        set(value) = preferences.edit().putBoolean(KEY_SEARCH_SUGGESTIONS, value).apply()

    var defaultEngineKey: String
        get() = preferences.getString(KEY_DEFAULT_ENGINE, null) ?: legacyEngineKey() ?: "google"
        set(value) = preferences.edit().putString(KEY_DEFAULT_ENGINE, value).apply()

    private fun legacyEngineKey(): String? =
        preferences.getString(LEGACY_SEARCH_ENGINE, null)?.takeIf { it.isNotBlank() }

    var customEngines: List<CustomSearchEngine>
        get() = CustomEngines.decode(preferences.getString(KEY_CUSTOM_ENGINES, null))
        set(value) = preferences.edit().putString(KEY_CUSTOM_ENGINES, CustomEngines.encode(value)).apply()

    val engineChoice: EngineChoice
        get() = EngineChoice.parse(defaultEngineKey, customEngines)

    fun setEngineChoice(choice: EngineChoice) {
        defaultEngineKey = choice.key()
    }

    /** Adds a validated engine and returns it, or returns an error message. */
    fun addCustomEngine(name: String, urlTemplate: String): Pair<CustomSearchEngine?, String?> =
        when (val result = CustomEngines.validate(name, urlTemplate)) {
            is CustomEngines.Result.Valid -> {
                customEngines = customEngines + result.engine
                Pair(result.engine, null)
            }
            is CustomEngines.Result.Invalid -> Pair(null, result.message)
        }

    fun removeCustomEngine(id: String) {
        customEngines = customEngines.filterNot { it.id == id }
        if (defaultEngineKey == "custom:$id") defaultEngineKey = "google"
    }

    // Privacy keys shared with CrowRuntime and the previous Android app.

    var encryptedDns: Boolean
        get() = preferences.getBoolean(KEY_ENCRYPTED_DNS, TransportShieldPolicy.ENCRYPTED_DNS_DEFAULT)
        set(value) = preferences.edit().putBoolean(KEY_ENCRYPTED_DNS, value).apply()

    var httpsOnly: Boolean
        get() = preferences.getBoolean(KEY_HTTPS_ONLY, TransportShieldPolicy.HTTPS_ONLY_DEFAULT)
        set(value) = preferences.edit().putBoolean(KEY_HTTPS_ONLY, value).apply()

    var trackerBlocking: Boolean
        get() = preferences.getBoolean(KEY_TRACKER_BLOCKING, true)
        set(value) = preferences.edit().putBoolean(KEY_TRACKER_BLOCKING, value).apply()

    var thirdPartyCookieBlocking: Boolean
        get() = preferences.getBoolean(KEY_BLOCK_THIRD_PARTY_COOKIES, true)
        set(value) = preferences.edit().putBoolean(KEY_BLOCK_THIRD_PARTY_COOKIES, value).apply()

    var antiFingerprinting: Boolean
        get() = preferences.getBoolean(KEY_ANTI_FINGERPRINTING, true)
        set(value) {
            preferences.edit().putBoolean(KEY_ANTI_FINGERPRINTING, value).apply {
                if (!value) {
                    putBoolean(KEY_HARDWARE_SPOOFING, false)
                    putBoolean(KEY_LOCATION_PROTECTION, false)
                }
            }.apply()
        }

    var hardwareSpoofing: Boolean
        get() = antiFingerprinting && preferences.getBoolean(KEY_HARDWARE_SPOOFING, true)
        set(value) {
            preferences.edit().putBoolean(KEY_HARDWARE_SPOOFING, value).apply {
                if (value) putBoolean(KEY_ANTI_FINGERPRINTING, true)
            }.apply()
        }

    var locationProtection: Boolean
        get() = antiFingerprinting && preferences.getBoolean(KEY_LOCATION_PROTECTION, true)
        set(value) {
            preferences.edit().putBoolean(KEY_LOCATION_PROTECTION, value).apply {
                if (value) putBoolean(KEY_ANTI_FINGERPRINTING, true)
            }.apply()
        }

    var notifyUnsafe: Boolean
        get() = preferences.getBoolean(KEY_NOTIFY_UNSAFE, true)
        set(value) = preferences.edit().putBoolean(KEY_NOTIFY_UNSAFE, value).apply()

    var downloadNotify: Boolean
        get() = preferences.getBoolean(KEY_DOWNLOAD_NOTIFY, true)
        set(value) = preferences.edit().putBoolean(KEY_DOWNLOAD_NOTIFY, value).apply()

    var downloadMetered: Boolean
        get() = preferences.getBoolean(KEY_DOWNLOAD_METERED, false)
        set(value) = preferences.edit().putBoolean(KEY_DOWNLOAD_METERED, value).apply()

    var legacyPrivateCleaned: Boolean
        get() = preferences.getBoolean(KEY_LEGACY_PRIVATE_CLEANED, false)
        set(value) = preferences.edit().putBoolean(KEY_LEGACY_PRIVATE_CLEANED, value).apply()

    // Permissions.

    var permissionDefaults: PermissionDefaults
        get() = Permissions.decodeDefaults(preferences.getString(KEY_PERMISSION_DEFAULTS, null))
        set(value) = preferences.edit().putString(KEY_PERMISSION_DEFAULTS, Permissions.encodeDefaults(value)).apply()

    var sitePermissions: Map<String, Map<SitePermission, PermissionDecision>>
        get() = Permissions.decodeSites(preferences.getString(KEY_SITE_PERMISSIONS, null))
        set(value) = preferences.edit().putString(KEY_SITE_PERMISSIONS, Permissions.encodeSites(value)).apply()

    fun effectivePermission(origin: String?, kind: SitePermission): PermissionDecision =
        Permissions.effective(origin, kind, sitePermissions, permissionDefaults)

    fun setSitePermission(origin: String?, kind: SitePermission, decision: PermissionDecision) {
        val key = origin?.trim()?.lowercase()?.takeIf { it.isNotEmpty() } ?: return
        sitePermissions = Permissions.setSite(sitePermissions, key, kind, decision)
    }

    companion object {
        private const val KEY_THEME_MODE = "appearance.theme-mode"
        private const val LEGACY_THEME = "appearance.theme"
        private const val LEGACY_DARK_THEME = "appearance.dark-theme"
        private const val KEY_SIDEBAR_SIDE = "sidebar.side"
        private const val KEY_SIDEBAR_VISIBLE = "sidebar.visible"
        private const val KEY_COMPACT_TABS = "sidebar.compact-tabs"
        private const val KEY_BOOKMARKS_BAR = "sidebar.bookmarks-bar"
        private const val KEY_REOPEN_LAST = "startup.reopen-last-session"
        private const val KEY_SEARCH_SUGGESTIONS = "search.suggestions"
        private const val KEY_DEFAULT_ENGINE = "search.default-engine"
        private const val LEGACY_SEARCH_ENGINE = "search-engine"
        private const val KEY_CUSTOM_ENGINES = "search.custom-engines"
        private const val KEY_ENCRYPTED_DNS = "privacy.encrypted-dns"
        private const val KEY_HTTPS_ONLY = "privacy.https-only"
        private const val KEY_TRACKER_BLOCKING = "privacy.tracker-blocking"
        private const val KEY_BLOCK_THIRD_PARTY_COOKIES = "privacy.block-third-party-cookies"
        private const val KEY_ANTI_FINGERPRINTING = "privacy.anti-fingerprinting"
        private const val KEY_HARDWARE_SPOOFING = "privacy.hardware-spoofing"
        private const val KEY_LOCATION_PROTECTION = "privacy.location-protection"
        private const val KEY_NOTIFY_UNSAFE = "privacy.notify-unsafe"
        private const val KEY_DOWNLOAD_NOTIFY = "downloads.notify"
        private const val KEY_DOWNLOAD_METERED = "downloads.metered"
        private const val KEY_LEGACY_PRIVATE_CLEANED = "privacy.legacy-private-cleaned"
        private const val KEY_PERMISSION_DEFAULTS = "permissions.defaults"
        private const val KEY_SITE_PERMISSIONS = "permissions.sites"

        fun from(context: Context): CrowSettings {
            val prefs = context.getSharedPreferences(
                context.getString(R.string.preferences_name),
                Context.MODE_PRIVATE,
            )
            return CrowSettings(prefs)
        }
    }
}

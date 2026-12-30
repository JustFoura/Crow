package dev.crow.browser

import android.content.Context
import androidx.webkit.ProfileStore
import androidx.webkit.WebViewFeature
import java.io.File

/** Private engine sessions also get distinct cookie and storage contexts. */
object PrivateTabPolicy {
    internal val contexts = PrivateContextRegistry()
    fun isSupported(): Boolean = true

    fun contextId(privateTab: Boolean, token: String, inherited: String? = null): String? {
        require(privateTab || inherited == null)
        if (!privateTab) return null
        if (inherited != null) {
            require(inherited.startsWith("crow-private-") && inherited.length > "crow-private-".length)
            return inherited
        }
        require(token.isNotBlank())
        return "crow-private-$token"
    }

    fun isLegacyPrivateProfile(name: String): Boolean = name.matches(Regex("crow-private-[0-9]+"))

    /** Only removes Crow's old, app-local private profiles after an upgrade. */
    fun clearLegacyPrivateProfiles(context: Context): Boolean {
        if (!File(context.applicationInfo.dataDir, "app_webview").isDirectory) return true
        return try {
            if (!WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)) return false
            val store = ProfileStore.getInstance()
            store.getAllProfileNames().filter(::isLegacyPrivateProfile)
                .map { store.deleteProfile(it) }.all { it }
        } catch (_: Exception) {
            false
        }
    }
}

package dev.crow.browser

import org.json.JSONArray
import org.json.JSONObject
import java.net.URI
import java.net.URLEncoder
import java.nio.charset.StandardCharsets
import java.util.UUID

enum class SearchEngine(
    val preferenceValue: String,
    val label: String,
    private val queryPrefix: String,
) {
    GOOGLE("google", "Google", "https://www.google.com/search?q="),
    DUCKDUCKGO("duckduckgo", "DuckDuckGo", "https://duckduckgo.com/?q="),
    BING("bing", "Bing", "https://www.bing.com/search?q="),
    BRAVE("brave", "Brave", "https://search.brave.com/search?q=");

    fun searchUrl(query: String): String =
        queryPrefix + URLEncoder.encode(query, StandardCharsets.UTF_8.name())

    val hasOfficialLogo: Boolean get() = this == GOOGLE || this == DUCKDUCKGO || this == BING

    companion object {
        /** Engines with official logos in the address-bar picker, as on desktop. */
        val UI_ENGINES: List<SearchEngine> = listOf(GOOGLE, DUCKDUCKGO, BING)

        fun fromPreference(value: String?): SearchEngine =
            entries.firstOrNull { it.preferenceValue == value } ?: GOOGLE

        fun fromApiName(value: String?): SearchEngine? = when (value?.trim()?.lowercase()) {
            "google" -> GOOGLE
            "duckduckgo" -> DUCKDUCKGO
            "bing" -> BING
            "brave", "brave search" -> BRAVE
            else -> null
        }
    }
}

/** A user-defined search engine; `%s` or `{query}` marks where the query goes. */
data class CustomSearchEngine(
    val id: String,
    val name: String,
    val urlTemplate: String,
) {
    fun searchUrl(query: String): String {
        val encoded = URLEncoder.encode(query, StandardCharsets.UTF_8.name())
        return when {
            urlTemplate.contains("{query}") -> urlTemplate.replace("{query}", encoded)
            urlTemplate.contains("%s") -> urlTemplate.replace("%s", encoded)
            else -> urlTemplate + encoded
        }
    }
}

sealed class EngineChoice {
    data class Builtin(val engine: SearchEngine) : EngineChoice()
    data class Custom(val id: String) : EngineChoice()

    fun label(customEngines: List<CustomSearchEngine>): String = when (this) {
        is Builtin -> engine.label
        is Custom -> customEngines.firstOrNull { it.id == id }?.name ?: SearchEngine.GOOGLE.label
    }

    fun searchUrl(query: String, customEngines: List<CustomSearchEngine>): String = when (this) {
        is Builtin -> engine.searchUrl(query)
        is Custom -> customEngines.firstOrNull { it.id == id }?.searchUrl(query)
            ?: SearchEngine.GOOGLE.searchUrl(query)
    }

    /** The built-in engine behind this choice, or null for a custom engine. */
    val builtin: SearchEngine?
        get() = (this as? Builtin)?.engine

    /** The logo to show in the address bar; custom engines and Brave get a letter chip. */
    val logoEngine: SearchEngine
        get() = builtin ?: SearchEngine.GOOGLE

    fun key(): String = when (this) {
        is Builtin -> engine.preferenceValue
        is Custom -> CUSTOM_PREFIX + id
    }

    companion object {
        private const val CUSTOM_PREFIX = "custom:"
        val GOOGLE = Builtin(SearchEngine.GOOGLE)
        val DUCKDUCKGO = Builtin(SearchEngine.DUCKDUCKGO)
        val BING = Builtin(SearchEngine.BING)
        val BRAVE = Builtin(SearchEngine.BRAVE)

        fun parse(value: String?, customEngines: List<CustomSearchEngine>): EngineChoice {
            val raw = value?.trim().orEmpty()
            if (raw.startsWith(CUSTOM_PREFIX)) {
                val id = raw.removePrefix(CUSTOM_PREFIX)
                if (customEngines.any { it.id == id }) return Custom(id)
                return GOOGLE
            }
            return when (val engine = SearchEngine.fromPreference(raw)) {
                SearchEngine.GOOGLE -> GOOGLE
                SearchEngine.DUCKDUCKGO -> DUCKDUCKGO
                SearchEngine.BING -> BING
                SearchEngine.BRAVE -> BRAVE
            }
        }
    }
}

object CustomEngines {
    const val MAX_NAME = 40
    const val MAX_TEMPLATE = 400

    sealed class Result {
        data class Valid(val engine: CustomSearchEngine) : Result()
        data class Invalid(val message: String) : Result()
    }

    /** Mirrors desktop's custom engine rules: http(s) template with a query slot. */
    fun validate(name: String, urlTemplate: String, id: String = UUID.randomUUID().toString()): Result {
        val cleanName = name.trim()
        if (cleanName.isEmpty()) return Result.Invalid("Enter an engine name")
        if (cleanName.length > MAX_NAME) return Result.Invalid("Engine name is too long")
        val cleanUrl = urlTemplate.trim()
        if (cleanUrl.isEmpty()) return Result.Invalid("Enter a search URL")
        if (cleanUrl.length > MAX_TEMPLATE) return Result.Invalid("Search URL is too long")
        val candidate = cleanUrl.replace("{query}", "crow").replace("%s", "crow")
        val uri = try {
            URI(candidate)
        } catch (_: Exception) {
            return Result.Invalid("Enter a valid URL")
        }
        val scheme = uri.scheme?.lowercase()
        if (scheme != "https" && scheme != "http") return Result.Invalid("Search URL must start with https://")
        if (uri.host.isNullOrBlank()) return Result.Invalid("Enter a valid URL")
        if (!cleanUrl.contains("{query}") && !cleanUrl.contains("%s")) {
            return Result.Invalid("Use %s or {query} where the search term goes")
        }
        return Result.Valid(CustomSearchEngine(id = id, name = cleanName, urlTemplate = cleanUrl))
    }

    fun encode(engines: List<CustomSearchEngine>): String {
        val array = JSONArray()
        engines.forEach { engine ->
            array.put(JSONObject().apply {
                put("id", engine.id)
                put("name", engine.name)
                put("urlTemplate", engine.urlTemplate)
            })
        }
        return array.toString()
    }

    fun decode(raw: String?): List<CustomSearchEngine> {
        if (raw.isNullOrBlank()) return emptyList()
        return try {
            val array = JSONArray(raw)
            (0 until array.length()).mapNotNull { index ->
                val item = array.optJSONObject(index) ?: return@mapNotNull null
                val id = item.optString("id").takeIf { it.isNotBlank() } ?: return@mapNotNull null
                val name = item.optString("name").trim().takeIf { it.isNotBlank() } ?: return@mapNotNull null
                val template = item.optString("urlTemplate").takeIf { it.isNotBlank() } ?: return@mapNotNull null
                CustomSearchEngine(id = id, name = name.take(MAX_NAME), urlTemplate = template.take(MAX_TEMPLATE))
            }
        } catch (_: Exception) {
            emptyList()
        }
    }
}

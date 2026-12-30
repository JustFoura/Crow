package dev.crow.browser

enum class WebNavigationAction {
    INTERNAL,
    EXTERNAL,
    BLOCKED,
}

object WebNavigationPolicy {
    private val browserSchemes = setOf("http", "https", "about", "blob")
    private val blockedSchemes = setOf("file", "content", "javascript", "data")

    fun classify(scheme: String?): WebNavigationAction {
        val normalized = scheme?.lowercase() ?: return WebNavigationAction.BLOCKED
        return when {
            normalized in browserSchemes -> WebNavigationAction.INTERNAL
            normalized in blockedSchemes -> WebNavigationAction.BLOCKED
            else -> WebNavigationAction.EXTERNAL
        }
    }
}

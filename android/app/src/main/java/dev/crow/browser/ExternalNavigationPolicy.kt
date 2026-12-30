package dev.crow.browser

object ExternalNavigationPolicy {
    fun shouldLaunch(scheme: String?, isMainFrame: Boolean, hasGesture: Boolean): Boolean =
        isMainFrame && hasGesture && WebNavigationPolicy.classify(scheme) == WebNavigationAction.EXTERNAL

    fun isSafeIntentTarget(scheme: String?): Boolean {
        val normalized = scheme?.lowercase() ?: return false
        return normalized !in setOf("intent", "file", "content", "javascript", "data", "about", "blob")
    }
}

package dev.crow.browser

/**
 * Pure policy for the engine's fingerprinting protection targets. The engine's
 * own default target set ships with standard shielding; hardware spoofing
 * widens it to nearly everything while holding back the few targets that are
 * known to break pages (prompts, color scheme, UA, and event classes).
 * Timezone and locale formatting follow the separate location setting.
 */
object FingerprintShieldPolicy {
    /**
     * Targets read like hardware: CPU and GPU inventory, screens, sensors,
     * media devices, timers tied to the frame clock.
     */
    val HARDWARE_BREAKER_EXEMPTIONS = listOf(
        // Avoid a separate locale-permission prompt; the location setting controls formatting.
        "-JSLocalePrompt",
        // Forced color scheme fights the app's own dark theme.
        "-CSSPrefersColorScheme",
        // UA spoofing re-opens the bot-check captcha the engine avoids.
        "-NavigatorUserAgent",
        "-HttpUserAgent",
        // Event-class spoofing breaks keyboards, touch and IME.
        "-TouchEvents",
        "-KeyboardEvents",
        "-WidgetEvents",
        "-IMEStyle",
    )

    /** Override entries equivalent to "everything except the exemptions". */
    fun hardwareSpoofingOverrides(): List<String> =
        listOf("+AllTargets") + HARDWARE_BREAKER_EXEMPTIONS

    /** Empty string keeps the engine's own curated default target set. */
    fun overridesFor(antiFingerprinting: Boolean, hardwareSpoofing: Boolean, locationProtection: Boolean = true): String {
        if (!antiFingerprinting) return ""
        val targets = if (hardwareSpoofing) hardwareSpoofingOverrides() else emptyList()
        val location = if (locationProtection) listOf("+JSDateTimeUTC", "+JSLocale")
            else listOf("-JSDateTimeUTC", "-JSLocale")
        return (targets + location).joinToString(",")
    }
}

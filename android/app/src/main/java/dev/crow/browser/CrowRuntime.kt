package dev.crow.browser

import android.content.Context
import org.mozilla.geckoview.ContentBlocking
import org.mozilla.geckoview.GeckoRuntime
import org.mozilla.geckoview.GeckoRuntimeSettings

/**
 * Process-wide Gecko engine. Holds the runtime with Crow's security baseline:
 * engine-level tracking, fingerprinting and cryptomining protection, strict
 * total-cookie-partitioning, and safe browsing. Per-tab behavior lives on
 * [GeckoPageEngine].
 */
object CrowRuntime {
    @Volatile
    private var runtime: GeckoRuntime? = null

    fun get(context: Context): GeckoRuntime =
        runtime ?: synchronized(this) {
            runtime ?: GeckoRuntime.create(context.applicationContext, buildSettings(context)).also {
                runtime = it
                CrowWebTools.initialize(context, it)
            }
        }

    /**
     * Third-party cookie isolation is a runtime-wide choice. On: trackers are
     * rejected and every other foreign site is partitioned per first party
     * (Total Cookie Protection). Off: cookies behave like any stock browser.
     */
    fun setThirdPartyCookieBlocking(context: Context, enabled: Boolean) {
        val behavior =
            if (enabled) {
                ContentBlocking.CookieBehavior.ACCEPT_FIRST_PARTY_AND_ISOLATE_OTHERS
            } else {
                ContentBlocking.CookieBehavior.ACCEPT_ALL
            }
        get(context).settings.contentBlocking.setCookieBehavior(behavior)
    }

    /**
     * Engine-level ad and tracker blocking. On: the full category set from
     * the baseline. Off: no request classes are blocked by the engine.
     */
    fun setTrackerBlocking(context: Context, enabled: Boolean) {
        val categories =
            if (enabled) {
                ContentBlocking.AntiTracking.AD or
                    ContentBlocking.AntiTracking.ANALYTIC or
                    ContentBlocking.AntiTracking.SOCIAL or
                    ContentBlocking.AntiTracking.FINGERPRINTING or
                    ContentBlocking.AntiTracking.CRYPTOMINING or
                    ContentBlocking.AntiTracking.STP
            } else {
                ContentBlocking.AntiTracking.NONE
            }
        get(context).settings.contentBlocking.setAntiTracking(categories)
    }

    /**
     * Fingerprinting shield. [antiFingerprinting] turns the engine's
     * protection on everywhere; [hardwareSpoofing] widens the target set to
     * CPU, GPU, screen and sensor surfaces per [FingerprintShieldPolicy].
     */
    fun applyFingerprintShield(context: Context, antiFingerprinting: Boolean, hardwareSpoofing: Boolean, locationProtection: Boolean) {
        val settings = get(context).settings
        settings.setFingerprintingProtection(antiFingerprinting)
        settings.setFingerprintingProtectionPrivateBrowsing(antiFingerprinting)
        settings.setFingerprintingProtectionOverrides(
            FingerprintShieldPolicy.overridesFor(antiFingerprinting, hardwareSpoofing, locationProtection),
        )
    }

    /** Both normal and private sessions use the same explicit DNS choice. */
    fun applyTransportShield(context: Context, encryptedDns: Boolean, httpsOnly: Boolean) {
        val settings = get(context).settings
        settings.setDohAutoselectEnabled(false)
        settings.setTrustedRecursiveResolverUri(TransportShieldPolicy.resolverUri)
        settings.setTrustedRecursiveResolverMode(TransportShieldPolicy.dnsMode(encryptedDns))
        settings.setAllowInsecureConnections(TransportShieldPolicy.httpsMode(httpsOnly))
    }

    fun thirdPartyCookieBlocking(context: Context): Boolean =
        get(context).settings.contentBlocking.cookieBehavior !=
            ContentBlocking.CookieBehavior.ACCEPT_ALL

    /** Clears cookies, site data and caches for the clear-browsing-data action. */
    fun clearBrowsingData(context: Context, cookies: Boolean, cache: Boolean) {
        var flags = 0L
        if (cookies) {
            flags = flags or StorageFlags.COOKIES or StorageFlags.DOM_STORAGES
        }
        if (cache) {
            flags = flags or StorageFlags.ALL_CACHES
        }
        if (flags != 0L) {
            get(context).storageController.clearData(flags)
        }
    }

    private fun buildSettings(context: Context): GeckoRuntimeSettings {
        val preferences = context.getSharedPreferences(context.getString(R.string.preferences_name), Context.MODE_PRIVATE)
        return GeckoRuntimeSettings.Builder()
            .trustedRecursiveResolverUri(TransportShieldPolicy.resolverUri)
            .trustedRecursiveResolverMode(TransportShieldPolicy.dnsMode(
                preferences.getBoolean("privacy.encrypted-dns", TransportShieldPolicy.ENCRYPTED_DNS_DEFAULT),
            ))
            .allowInsecureConnections(TransportShieldPolicy.httpsMode(
                preferences.getBoolean("privacy.https-only", TransportShieldPolicy.HTTPS_ONLY_DEFAULT),
            ))
            .contentBlocking(
                ContentBlocking.Settings.Builder()
                    .antiTracking(
                        ContentBlocking.AntiTracking.AD or
                            ContentBlocking.AntiTracking.ANALYTIC or
                            ContentBlocking.AntiTracking.SOCIAL or
                            ContentBlocking.AntiTracking.FINGERPRINTING or
                            ContentBlocking.AntiTracking.CRYPTOMINING or
                            ContentBlocking.AntiTracking.STP,
                    )
                    .cookieBehavior(ContentBlocking.CookieBehavior.ACCEPT_FIRST_PARTY_AND_ISOLATE_OTHERS)
                    .safeBrowsing(ContentBlocking.SafeBrowsing.DEFAULT)
                    .enhancedTrackingProtectionLevel(ContentBlocking.EtpLevel.STRICT)
                    .build(),
            )
            .aboutConfigEnabled(false)
            .consoleOutput(false)
            .build()
            .apply { setDohAutoselectEnabled(false) }
    }

    /** Alias keeps call sites readable without importing the whole GV class. */
    private object StorageFlags {
        val COOKIES = org.mozilla.geckoview.StorageController.ClearFlags.COOKIES
        val DOM_STORAGES = org.mozilla.geckoview.StorageController.ClearFlags.DOM_STORAGES
        val ALL_CACHES = org.mozilla.geckoview.StorageController.ClearFlags.ALL_CACHES
    }

}

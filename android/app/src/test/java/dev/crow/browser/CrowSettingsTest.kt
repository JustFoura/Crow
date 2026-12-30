package dev.crow.browser

import android.content.Context
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class CrowSettingsTest {
    private fun prefs(name: String) =
        RuntimeEnvironment.getApplication().getSharedPreferences(name, Context.MODE_PRIVATE)

    @Test
    fun legacyThemeAndSearchChoicesMigrate() {
        val legacy = prefs("legacy-theme")
        legacy.edit().putString("appearance.theme", "glacier_day").putString("search-engine", "bing").apply()
        val settings = CrowSettings(legacy)
        assertEquals(ThemeMode.LIGHT, settings.themeMode)
        assertEquals(EngineChoice.BING, settings.engineChoice)

        val dark = prefs("dark-theme")
        dark.edit().putBoolean("appearance.dark-theme", false).apply()
        assertEquals(ThemeMode.LIGHT, CrowSettings(dark).themeMode)
    }

    @Test
    fun antiFingerprintingGatesSubToggles() {
        val settings = CrowSettings(prefs("fingerprint"))
        assertTrue(settings.hardwareSpoofing)
        assertTrue(settings.locationProtection)
        settings.antiFingerprinting = false
        assertFalse(settings.hardwareSpoofing)
        assertFalse(settings.locationProtection)
        settings.hardwareSpoofing = true
        assertTrue(settings.antiFingerprinting)
        assertTrue(settings.hardwareSpoofing)
        assertFalse(settings.locationProtection)
    }

    @Test
    fun customEngineAddRemoveKeepsDefaultConsistent() {
        val settings = CrowSettings(prefs("engines"))
        val (engine, error) = settings.addCustomEngine("Search", "https://search.example/?q=%s")
        assertTrue(error == null && engine != null)
        settings.setEngineChoice(EngineChoice.Custom(engine!!.id))
        assertEquals(engine.id, (settings.engineChoice as EngineChoice.Custom).id)
        settings.removeCustomEngine(engine.id)
        assertEquals(EngineChoice.GOOGLE, settings.engineChoice)
        assertTrue(settings.customEngines.isEmpty())
    }

    @Test
    fun sitePermissionsPersistThroughSettings() {
        val settings = CrowSettings(prefs("permissions"))
        settings.setSitePermission("https://a.example", SitePermission.CAMERA, PermissionDecision.ALLOW)
        assertEquals(
            PermissionDecision.ALLOW,
            settings.effectivePermission("https://a.example", SitePermission.CAMERA),
        )
        settings.permissionDefaults = settings.permissionDefaults.with(SitePermission.DOWNLOADS, PermissionDecision.BLOCK)
        assertEquals(
            PermissionDecision.BLOCK,
            CrowSettings(prefs("permissions")).effectivePermission("https://b.example", SitePermission.DOWNLOADS),
        )
    }
}

package dev.crow.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class PermissionsTest {
    @Test
    fun siteOverrideWinsOverDefaultAndAskFallsBack() {
        val sites = mapOf("https://a.example" to mapOf(SitePermission.CAMERA to PermissionDecision.BLOCK))
        val defaults = PermissionDefaults(camera = PermissionDecision.ALLOW)
        assertEquals(
            PermissionDecision.BLOCK,
            Permissions.effective("https://a.example", SitePermission.CAMERA, sites, defaults),
        )
        assertEquals(
            PermissionDecision.ALLOW,
            Permissions.effective("https://b.example", SitePermission.CAMERA, sites, defaults),
        )
        val askStored = mapOf("https://a.example" to mapOf(SitePermission.CAMERA to PermissionDecision.ASK))
        assertEquals(
            PermissionDecision.ALLOW,
            Permissions.effective("HTTPS://A.EXAMPLE", SitePermission.CAMERA, askStored, defaults),
        )
    }

    @Test
    fun setSiteAndResetSiteKeepOnlyNonAskDecisions() {
        var sites = emptyMap<String, Map<SitePermission, PermissionDecision>>()
        sites = Permissions.setSite(sites, "https://a.example", SitePermission.CAMERA, PermissionDecision.ALLOW)
        sites = Permissions.setSite(sites, "https://a.example", SitePermission.MICROPHONE, PermissionDecision.BLOCK)
        assertEquals(2, sites.getValue("https://a.example").size)
        sites = Permissions.setSite(sites, "https://a.example", SitePermission.CAMERA, PermissionDecision.ASK)
        assertEquals(1, sites.getValue("https://a.example").size)
        sites = Permissions.resetSite(sites, "https://a.example")
        assertTrue(sites.isEmpty())
    }

    @Test
    fun decisionsRoundTripThroughJson() {
        val defaults = PermissionDefaults(
            camera = PermissionDecision.BLOCK,
            microphone = PermissionDecision.ALLOW,
            location = PermissionDecision.ASK,
            notifications = PermissionDecision.BLOCK,
            downloads = PermissionDecision.ALLOW,
        )
        assertEquals(defaults, Permissions.decodeDefaults(Permissions.encodeDefaults(defaults)))
        assertEquals(PermissionDefaults(), Permissions.decodeDefaults("not json"))

        val sites = mapOf(
            "https://a.example" to mapOf(SitePermission.LOCATION to PermissionDecision.ALLOW),
            "https://b.example" to mapOf(
                SitePermission.CAMERA to PermissionDecision.BLOCK,
                SitePermission.DOWNLOADS to PermissionDecision.ALLOW,
            ),
        )
        assertEquals(sites, Permissions.decodeSites(Permissions.encodeSites(sites)))
        assertNull(Permissions.decodeSites("{bad")["https://a.example"])
        assertTrue(Permissions.decodeSites(null).isEmpty())
    }

    @Test
    fun decisionsCycleAndDownloadsOffersAllowByDefault() {
        assertEquals(PermissionDecision.BLOCK, PermissionDecision.ALLOW.next())
        assertEquals(PermissionDecision.ASK, PermissionDecision.BLOCK.next())
        assertEquals(PermissionDecision.ALLOW, PermissionDecision.ASK.next())
        assertTrue(PermissionDecision.ALLOW in Permissions.defaultChoices(SitePermission.DOWNLOADS))
        assertTrue(PermissionDecision.ALLOW !in Permissions.defaultChoices(SitePermission.CAMERA))
    }
}

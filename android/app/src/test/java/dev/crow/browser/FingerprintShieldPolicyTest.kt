package dev.crow.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class FingerprintShieldPolicyTest {
    @Test
    fun hardwareSpoofingEnablesAllTargetsPlusExemptions() {
        val overrides = FingerprintShieldPolicy.overridesFor(
            antiFingerprinting = true,
            hardwareSpoofing = true,
        )
        val entries = overrides.split(",")
        assertEquals("+AllTargets", entries.first())
        assertTrue(entries.none { it.isBlank() })
        assertTrue(entries.none { it != it.trim() })
        // Every exemption is a removal, so nothing breaks pages by surprise.
        assertTrue(
            FingerprintShieldPolicy.HARDWARE_BREAKER_EXEMPTIONS.all { exemption ->
                entries.contains(exemption)
            },
        )
        assertTrue(entries.none { it.startsWith("--") })
    }

    @Test
    fun standardShieldCanProtectLocationWithoutEnablingAllHardwareTargets() {
        assertEquals(
            "+JSDateTimeUTC,+JSLocale",
            FingerprintShieldPolicy.overridesFor(antiFingerprinting = true, hardwareSpoofing = false),
        )
        assertEquals(
            "",
            FingerprintShieldPolicy.overridesFor(antiFingerprinting = false, hardwareSpoofing = true),
        )
        assertEquals(
            "",
            FingerprintShieldPolicy.overridesFor(antiFingerprinting = false, hardwareSpoofing = false),
        )
    }

    @Test
    fun disablingLocationProtectionOverridesTheBroadHardwareTargetSet() {
        val enabled = FingerprintShieldPolicy.overridesFor(true, true, locationProtection = true).split(',')
        assertTrue(enabled.contains("+JSDateTimeUTC"))
        assertFalse(enabled.contains("-JSDateTimeUTC"))
        val disabled = FingerprintShieldPolicy.overridesFor(true, true, locationProtection = false).split(',')
        assertTrue(disabled.contains("-JSDateTimeUTC"))
        assertFalse(disabled.contains("+JSDateTimeUTC"))
    }

    @Test
    fun exemptionsNeverDisableHardeningSurfaces() {
        val removals = FingerprintShieldPolicy.HARDWARE_BREAKER_EXEMPTIONS
        assertFalse(removals.any { it.contains("WebGL", ignoreCase = true) })
        assertFalse(removals.any { it.contains("WebGPU", ignoreCase = true) })
        assertFalse(removals.any { it.contains("Screen", ignoreCase = true) })
        assertFalse(removals.any { it.contains("Sensors", ignoreCase = true) })
        assertFalse(removals.any { it.contains("Concurrency", ignoreCase = true) })
    }
}

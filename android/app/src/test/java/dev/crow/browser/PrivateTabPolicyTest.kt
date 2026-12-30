package dev.crow.browser

import org.junit.Assert.*
import org.junit.Test

class PrivateTabPolicyTest {
    @Test
    fun regularTabsShareTheDefaultContextAndPrivateTabsDoNot() {
        assertNull(PrivateTabPolicy.contextId(false, "one"))
        assertNull(PrivateTabPolicy.contextId(false, "two"))
        assertNotEquals(PrivateTabPolicy.contextId(true, "one"), PrivateTabPolicy.contextId(true, "two"))
        assertEquals(PrivateTabPolicy.contextId(true, "one"), PrivateTabPolicy.contextId(true, "one"))
    }

    @Test
    fun legacyCleanupOnlyTargetsTheOldNumericCrowPrivateProfiles() {
        assertTrue(PrivateTabPolicy.isLegacyPrivateProfile("crow-private-12"))
        assertFalse(PrivateTabPolicy.isLegacyPrivateProfile("default"))
        assertFalse(PrivateTabPolicy.isLegacyPrivateProfile("crow-private-work"))
        assertFalse(PrivateTabPolicy.isLegacyPrivateProfile("other-private-12"))
    }

    @Test(expected = IllegalArgumentException::class)
    fun privateTabsCannotFallBackToAnEmptyContext() {
        PrivateTabPolicy.contextId(true, "")
    }

    @Test
    fun childWindowsKeepTheSourceContextUntilTheWholeGroupCloses() {
        val parent = PrivateTabPolicy.contextId(true, "parent")!!
        assertEquals(parent, PrivateTabPolicy.contextId(true, "child", parent))
        val registry = PrivateContextRegistry()
        registry.retain(parent)
        registry.retain(parent)
        assertFalse(registry.release(parent))
        assertTrue(registry.release(parent))
        assertFalse(registry.release(parent))
    }

    @Test(expected = IllegalArgumentException::class)
    fun aRegularTabCannotInheritPrivateStorage() {
        PrivateTabPolicy.contextId(false, "regular", "crow-private-parent")
    }
}

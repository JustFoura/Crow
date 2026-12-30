package dev.crow.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TabletLayoutPolicyTest {
    @Test
    fun phoneStaysMobileInPortraitAndLandscape() {
        // Large phone-sized window in both orientations.
        assertEquals(ShellLayout.MOBILE, TabletLayoutPolicy.layout(412, 915, 412))
        assertEquals(ShellLayout.MOBILE, TabletLayoutPolicy.layout(915, 412, 412))
        assertFalse(TabletLayoutPolicy.layout(915, 412, 412).docksSidebar)
    }

    @Test
    fun uprightTabletUsesMobileDrawerLayout() {
        val layout = TabletLayoutPolicy.layout(800, 1280, 800)
        assertEquals(ShellLayout.TABLET_PORTRAIT, layout)
        assertFalse(layout.docksSidebar)
    }

    @Test
    fun tabletOnItsSideDocksTheSidebar() {
        val layout = TabletLayoutPolicy.layout(1280, 800, 800)
        assertEquals(ShellLayout.TABLET_LANDSCAPE, layout)
        assertTrue(layout.docksSidebar)
    }

    @Test
    fun narrowTabletWindowDoesNotDock() {
        // A split-screen or small tablet window wider than tall but below 720 dp wide.
        val layout = TabletLayoutPolicy.layout(640, 560, 800)
        assertEquals(ShellLayout.TABLET_PORTRAIT, layout)
        assertFalse(layout.docksSidebar)
    }

    @Test
    fun dockedSidebarWidthStaysBetweenLimits() {
        assertEquals(240, TabletLayoutPolicy.dockedSidebarWidthDp(600))
        assertEquals(272, TabletLayoutPolicy.dockedSidebarWidthDp(800))
        assertEquals(320, TabletLayoutPolicy.dockedSidebarWidthDp(960))
        assertEquals(320, TabletLayoutPolicy.dockedSidebarWidthDp(1280))
    }
}

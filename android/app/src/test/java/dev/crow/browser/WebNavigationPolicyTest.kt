package dev.crow.browser

import org.junit.Assert.assertEquals
import org.junit.Test

class WebNavigationPolicyTest {
    @Test
    fun webSchemesStayInTheBrowser() {
        assertEquals(WebNavigationAction.INTERNAL, WebNavigationPolicy.classify("http"))
        assertEquals(WebNavigationAction.INTERNAL, WebNavigationPolicy.classify("https"))
        assertEquals(WebNavigationAction.INTERNAL, WebNavigationPolicy.classify("about"))
        assertEquals(WebNavigationAction.INTERNAL, WebNavigationPolicy.classify("blob"))
    }

    @Test
    fun unsafeLocalAndInlineSchemesAreBlocked() {
        assertEquals(WebNavigationAction.BLOCKED, WebNavigationPolicy.classify("file"))
        assertEquals(WebNavigationAction.BLOCKED, WebNavigationPolicy.classify("content"))
        assertEquals(WebNavigationAction.BLOCKED, WebNavigationPolicy.classify("javascript"))
        assertEquals(WebNavigationAction.BLOCKED, WebNavigationPolicy.classify("data"))
        assertEquals(WebNavigationAction.BLOCKED, WebNavigationPolicy.classify(null))
    }

    @Test
    fun otherSchemesAreDelegatedToAndroid() {
        assertEquals(WebNavigationAction.EXTERNAL, WebNavigationPolicy.classify("mailto"))
        assertEquals(WebNavigationAction.EXTERNAL, WebNavigationPolicy.classify("tel"))
        assertEquals(WebNavigationAction.EXTERNAL, WebNavigationPolicy.classify("intent"))
        assertEquals(WebNavigationAction.EXTERNAL, WebNavigationPolicy.classify("custom-app"))
    }
}

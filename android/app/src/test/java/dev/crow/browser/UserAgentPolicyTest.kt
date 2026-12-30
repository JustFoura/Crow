package dev.crow.browser

import org.junit.Assert.assertEquals
import org.junit.Test

class UserAgentPolicyTest {

    @Test
    fun `strips webview version marker`() {
        val webview = "Mozilla/5.0 (Linux; Android 13; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) " +
            "Version/4.0 Chrome/125.0.0.0 Mobile Safari/537.36"
        assertEquals(
            "Mozilla/5.0 (Linux; Android 13; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) " +
                "Chrome/125.0.0.0 Mobile Safari/537.36",
            UserAgentPolicy.mobile(webview),
        )
    }

    @Test
    fun `keeps plain chrome agent unchanged`() {
        val chrome = "Mozilla/5.0 (Linux; Android 13; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) " +
            "Chrome/125.0.0.0 Mobile Safari/537.36"
        assertEquals(chrome, UserAgentPolicy.mobile(chrome))
    }
}

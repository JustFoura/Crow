package dev.crow.browser

import org.junit.Assert.assertEquals
import org.junit.Test

class NavigationResolverTest {
    @Test
    fun blankInputReturnsNull() {
        assertEquals(null, NavigationResolver.resolve("   ", SearchEngine.GOOGLE))
    }

    @Test
    fun explicitSchemesPassThroughUnchanged() {
        assertEquals(
            "http://example.com/a?b=c",
            NavigationResolver.resolve("http://example.com/a?b=c", SearchEngine.GOOGLE),
        )
        assertEquals(
            "HTTPS://example.com",
            NavigationResolver.resolve("HTTPS://example.com", SearchEngine.GOOGLE),
        )
        assertEquals("about:blank", NavigationResolver.resolve("about:blank", SearchEngine.GOOGLE))
    }

    @Test
    fun dottedHostnameAndLocalhostUseHttps() {
        assertEquals(
            "https://example.com/path?q=1",
            NavigationResolver.resolve("example.com/path?q=1", SearchEngine.GOOGLE),
        )
        assertEquals(
            "https://localhost:3000",
            NavigationResolver.resolve("localhost:3000", SearchEngine.GOOGLE),
        )
        assertEquals(
            "https://münich.de/path",
            NavigationResolver.resolve("münich.de/path", SearchEngine.GOOGLE),
        )
    }

    @Test
    fun ipv4AndIpv6UseHttps() {
        assertEquals(
            "https://192.0.2.1",
            NavigationResolver.resolve("192.0.2.1", SearchEngine.GOOGLE),
        )
        assertEquals(
            "https://[2001:db8::1]",
            NavigationResolver.resolve("2001:db8::1", SearchEngine.GOOGLE),
        )
    }

    @Test
    fun bareWordsAndQueriesUseTheSelectedProvider() {
        assertEquals(
            "https://www.google.com/search?q=cats+%26+dogs",
            NavigationResolver.resolve("cats & dogs", SearchEngine.GOOGLE),
        )
        assertEquals(
            "https://www.google.com/search?q=example",
            NavigationResolver.resolve("example", SearchEngine.GOOGLE),
        )
        assertEquals(
            "https://www.google.com/search?q=example.com%3Abad",
            NavigationResolver.resolve("example.com:bad", SearchEngine.GOOGLE),
        )
    }

    @Test
    fun providersMatchDesktopSearchUrls() {
        val expected = mapOf(
            SearchEngine.GOOGLE to "https://www.google.com/search?q=snow+%2B+rain",
            SearchEngine.DUCKDUCKGO to "https://duckduckgo.com/?q=snow+%2B+rain",
            SearchEngine.BING to "https://www.bing.com/search?q=snow+%2B+rain",
            SearchEngine.BRAVE to "https://search.brave.com/search?q=snow+%2B+rain",
        )

        expected.forEach { (engine, url) ->
            assertEquals(url, engine.searchUrl("snow + rain"))
        }
    }
}

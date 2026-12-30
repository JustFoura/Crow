package dev.crow.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class SuggestionsTest {
    @Test
    fun remoteSuggestionsOnlyRunForPlainSearchQueries() {
        assertTrue(Suggestions.shouldFetchRemote("weather"))
        assertTrue(Suggestions.shouldFetchRemote("rust async"))
        assertFalse(Suggestions.shouldFetchRemote("a"))
        assertFalse(Suggestions.shouldFetchRemote("https://example.com"))
        assertFalse(Suggestions.shouldFetchRemote("example.com"))
        assertFalse(Suggestions.shouldFetchRemote("localhost:8080"))
        assertFalse(Suggestions.shouldFetchRemote("192.168.1.1"))
        assertFalse(Suggestions.shouldFetchRemote("about:config"))
        assertFalse(Suggestions.shouldFetchRemote("x".repeat(121)))
    }

    @Test
    fun openSearchJsonParsesAndDeduplicates() {
        assertEquals(
            listOf("cats", "cat food"),
            Suggestions.parseOpenSearch("[\"cats\", [\"cats\", \" cat food \", \"cats\", \"\"]]"),
        )
        assertTrue(Suggestions.parseOpenSearch("not json").isEmpty())
    }

    @Test
    fun customEngineHasNoRemoteEndpoint() {
        assertNull(Suggestions.suggestEndpoint(EngineChoice.Custom("x"), "cats"))
        assertEquals(
            "https://duckduckgo.com/ac/?q=cats+%26+dogs&type=list",
            Suggestions.suggestEndpoint(EngineChoice.DUCKDUCKGO, "cats & dogs"),
        )
    }

    @Test
    fun buildPlacesBookmarksBeforeHistoryAndDeduplicatesRemoteTerms() {
        val bookmarks = listOf(
            BookmarksStore.Bookmark(1, "https://news.example/", "News", createdAt = 10L),
            BookmarksStore.Bookmark(2, "https://other.example/", "Other", createdAt = 20L),
        )
        val history = listOf(
            HistoryLog.Entry(1, "https://news.example/", "News", 100L),
            HistoryLog.Entry(2, "https://old.example/", "Old news", 200L),
            HistoryLog.Entry(3, "https://search.example/", "Search", 300L, query = "news today"),
        )
        val items = Suggestions.build(
            rawQuery = "news",
            bookmarks = bookmarks,
            history = history,
            remoteSuggestions = listOf("news", "News", "news near me", "newsroom"),
            engineLabel = "Google",
            maxItems = 6,
        )
        assertEquals(SuggestionKind.BOOKMARK, items.first().kind)
        assertEquals("https://news.example/", items.first().target)
        assertTrue(items.any { it.kind == SuggestionKind.HISTORY && it.target == "https://old.example/" })
        assertTrue(items.any { it.kind == SuggestionKind.SEARCH && it.label == "news today" })
        assertEquals(1, items.count { it.label == "news near me" })
        assertEquals(0, items.count { it.label.equals("news", ignoreCase = true) && it.kind == SuggestionKind.SEARCH })
        assertTrue(items.size <= 6)
        assertTrue(Suggestions.build(" ", bookmarks, history, listOf("x"), "Google", 6).isEmpty())
    }
}

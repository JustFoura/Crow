package dev.crow.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class BookmarksStoreTest {
    @get:Rule
    val folder = TemporaryFolder()

    @Test
    fun addKeepsOrderAndDropsDuplicates() {
        val store = BookmarksStore(folder.newFile("bookmarks.json"))
        store.add("https://a.example", "A")
        store.add("https://b.example", "B")
        store.add("https://a.example", "A again")
        assertEquals(listOf("https://a.example", "https://b.example"), store.all().map { it.url })
        assertTrue(store.isBookmarked("https://a.example"))
    }

    @Test
    fun entriesSurviveAcrossInstances() {
        val file = folder.newFile("bookmarks.json")
        val first = BookmarksStore(file)
        first.add("https://a.example", "A")
        first.destroy()
        val second = BookmarksStore(file)
        assertEquals(1, second.all().size)
        assertEquals("A", second.all().single().title)
    }

    @Test
    fun closingWithPendingWritesKeepsTheFinalBookmarkSet() {
        repeat(40) { index ->
            val file = folder.newFile("pending-$index.json")
            val store = BookmarksStore(file)
            repeat(12) { store.add("https://$it.example", "Site $it") }
            store.remove("https://0.example")
            store.destroy()
            val restored = BookmarksStore(file)
            assertEquals((1..11).map { "https://$it.example" }, restored.all().map { it.url })
            restored.destroy()
        }
    }

    @Test
    fun foldersSearchAndUpdateKeepOrder() {
        val store = BookmarksStore(folder.newFile("folders.json"))
        store.add("https://a.example", "Alpha")
        val added = store.add("https://b.example", "Beta", folder = "Work", createdAt = 500L)!!
        assertEquals(listOf("Bookmarks Bar", "Work"), store.folders())
        assertEquals(listOf("https://b.example"), store.search("bet", "Work").map { it.url })
        assertTrue(store.search("alpha", "Work").isEmpty())
        store.update(added.id, "Beta Two", "Personal")
        assertEquals(listOf("Bookmarks Bar", "Personal"), store.folders())
        assertEquals("Beta Two", store.bookmarkForUrl("https://b.example")?.title)
        store.destroy()
    }

    @Test
    fun legacyLineFileMigratesIntoTheDefaultFolder() {
        val file = folder.newFile("legacy.txt")
        file.writeText("https://a.example\tA\nhttps://b.example\tB\n")
        val store = BookmarksStore(file)
        assertEquals(listOf("https://a.example", "https://b.example"), store.all().map { it.url })
        assertTrue(store.all().all { it.folder == BookmarksStore.DEFAULT_FOLDER })
        store.destroy()
    }

    @Test
    fun removeDropsOnlyTheNamedUrl() {
        val store = BookmarksStore(folder.newFile("bookmarks.json"))
        store.add("https://a.example", "A")
        store.add("https://b.example", "B")
        store.remove("https://a.example")
        assertEquals(listOf("https://b.example"), store.all().map { it.url })
        assertFalse(store.isBookmarked("https://a.example"))
    }
}

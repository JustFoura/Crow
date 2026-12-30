package dev.crow.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class DownloadStoreTest {
    private fun record(guid: String, state: DownloadState, startedAt: Long) = DownloadRecord(
        guid = guid,
        url = "https://example.com/$guid",
        filename = "$guid.bin",
        state = state,
        receivedBytes = 40,
        totalBytes = 100,
        startedAtMs = startedAt,
    )

    @Test
    fun recordsRoundTripThroughJson() {
        val records = listOf(
            record("a", DownloadState.DONE, 1L).copy(path = "/tmp/a.bin"),
            record("b", DownloadState.FAILED, 2L).copy(error = "Network error"),
            record("c", DownloadState.IN_PROGRESS, 3L),
        )
        assertEquals(records, DownloadStore.decode(DownloadStore.encode(records)))
        assertTrue(DownloadStore.decode("[]").isEmpty())
    }

    @Test
    fun orderPutsActiveThenFailedThenDoneNewestFirst() {
        val records = listOf(
            record("done-old", DownloadState.DONE, 10L),
            record("active", DownloadState.IN_PROGRESS, 5L),
            record("failed", DownloadState.FAILED, 20L),
            record("done-new", DownloadState.DONE, 30L),
        )
        assertEquals(
            listOf("active", "failed", "done-new", "done-old"),
            DownloadOrder.sorted(records).map { it.guid },
        )
    }

    @Test
    fun storePersistsUpdatesAndClearsFinished() {
        val store = DownloadStore(RuntimeEnvironment.getApplication())
        store.add(record("active", DownloadState.IN_PROGRESS, 1L))
        store.add(record("done", DownloadState.DONE, 2L))
        store.update("active") { it.copy(receivedBytes = 80) }
        assertEquals(80L, store.all().first { it.guid == "active" }.receivedBytes)
        store.clearFinished()
        assertEquals(listOf("active"), store.all().map { it.guid })
        store.remove("active")
        assertTrue(store.all().isEmpty())
    }
}

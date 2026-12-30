package dev.crow.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.TimeZone

class HistoryLogTest {
    private val utc = TimeZone.getTimeZone("UTC")

    @Test
    fun recordInsertsNewestFirstAndCapsTheLog() {
        var entries = listOf(HistoryLog.Entry(1, "https://a.example", "A", 100L))
        entries = HistoryLog.record(entries, "https://b.example", "B", 200L, nextId = 2L)
        assertEquals(listOf("https://b.example", "https://a.example"), entries.map { it.url })

        for (index in 0 until (HistoryLog.CAP + 10)) {
            entries = HistoryLog.record(entries, "https://x$index.example", "X", 300L + index, nextId = 100L + index)
        }
        assertEquals(HistoryLog.CAP, entries.size)
    }

    @Test
    fun consecutiveReloadsOfTheSameUrlAreNotRecordedTwice() {
        var entries = listOf(HistoryLog.Entry(1, "https://a.example", "A", 100L))
        entries = HistoryLog.record(entries, "https://a.example", "A", 200L, nextId = 2L)
        assertEquals(1, entries.size)
    }

    @Test
    fun blankUrlsAreNeverRecorded() {
        val entries = listOf(HistoryLog.Entry(1, "https://a.example", "A", 100L))
        assertEquals(entries, HistoryLog.record(entries, "  ", "T", 200L, nextId = 2L))
    }

    @Test
    fun deleteIdsRemovesOnlyTheChosenEntries() {
        val entries = listOf(
            HistoryLog.Entry(1, "https://a.example", "A", 100L),
            HistoryLog.Entry(2, "https://b.example", "B", 200L),
            HistoryLog.Entry(3, "https://c.example", "C", 300L),
        )
        val remaining = HistoryLog.deleteIds(entries, setOf(1L, 3L))
        assertEquals(listOf("https://b.example"), remaining.map { it.url })
    }

    @Test
    fun searchMatchesTitleOrUrlCaseInsensitively() {
        val entries = listOf(
            HistoryLog.Entry(1, "https://news.example/world", "World news", 100L),
            HistoryLog.Entry(2, "https://shop.example", "Shop", 200L),
        )
        assertEquals(1, HistoryLog.search(entries, "world").size)
        assertEquals(1, HistoryLog.search(entries, "SHOP").size)
        assertEquals(2, HistoryLog.search(entries, "  ").size)
    }

    @Test
    fun dayBucketCountsWholeLocalDays() {
        // 2026-01-10 00:30 UTC and 2026-01-11 00:30 UTC are exactly one day apart.
        val now = 1_768_005_000_000L
        val dayBefore = now - 86_400_000L
        assertEquals(0, HistoryLog.dayBucket(now, now, utc))
        assertEquals(1, HistoryLog.dayBucket(dayBefore, now, utc))
        assertTrue(HistoryLog.dayBucket(now - 90 * 86_400_000L, now, utc) == 90)
    }
}

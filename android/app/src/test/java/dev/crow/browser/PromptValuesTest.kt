package dev.crow.browser

import org.junit.Assert.*
import org.junit.Test

class PromptValuesTest {
    @Test
    fun formatsPickerResultsInTheExactGeckoShapes() {
        assertEquals("2026-11-15", PromptValues.formatDate(2026, 11, 15))
        assertEquals("0001-01-01", PromptValues.formatDate(1, 1, 1))
        assertEquals("2026-11", PromptValues.formatMonth(2026, 11))
        assertEquals("2026-W47", PromptValues.formatWeek(2026, 47))
        assertEquals("23:30", PromptValues.formatTime(23, 30))
        assertEquals("2026-11-15T23:30", PromptValues.formatDateTime("2026-11-15", "23:30"))
    }

    @Test
    fun keepsInitialValuesOnlyWhenThePageRulesAllowThem() {
        assertEquals(
            "2024-02-29",
            PromptValues.usableInitial(FormValuePolicy.Kind.DATE, "2024-02-29", "2024-01-01", "2024-12-31"),
        )
        assertNull(
            PromptValues.usableInitial(FormValuePolicy.Kind.DATE, "2025-02-29", null, null),
        )
        assertNull(
            PromptValues.usableInitial(FormValuePolicy.Kind.TIME, "12:00", "22:00", "02:00"),
        )
        assertEquals(
            "23:30",
            PromptValues.usableInitial(FormValuePolicy.Kind.TIME, "23:30", "22:00", "02:00"),
        )
        assertNull(PromptValues.usableInitial(FormValuePolicy.Kind.DATE, null, null, null))
    }

    @Test
    fun splitsDatetimeValuesIntoUsablePickerComponents() {
        assertEquals(Triple(2026, 11, 15), PromptValues.datePart("2026-11-15T10:30"))
        assertEquals(10 to 30, PromptValues.timePart("2026-11-15T10:30"))
        assertEquals(23 to 30, PromptValues.timePart("23:30"))
        assertEquals(2026 to 11, PromptValues.monthPart("2026-11"))
        assertEquals(2026 to 47, PromptValues.weekPart("2026-W47"))
        assertNull(PromptValues.datePart("2025-02-29"))
        assertNull(PromptValues.timePart("24:00"))
        assertNull(PromptValues.monthPart("2026-13"))
        assertNull(PromptValues.weekPart("2021-W53"))
    }
}

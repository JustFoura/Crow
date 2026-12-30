package dev.crow.browser

import org.junit.Assert.*
import org.junit.Test

class FormValuePolicyTest {
    @Test
    fun rejectsInvalidDatesAndKeepsValidLeapDates() {
        assertTrue(FormValuePolicy.allowed(FormValuePolicy.Kind.DATE, "2024-02-29"))
        assertFalse(FormValuePolicy.allowed(FormValuePolicy.Kind.DATE, "2025-02-29"))
        assertFalse(FormValuePolicy.allowed(FormValuePolicy.Kind.DATE, "0000-01-01"))
        assertFalse(FormValuePolicy.allowed(FormValuePolicy.Kind.WEEK, "2021-W53"))
    }

    @Test
    fun respectsRangesIncludingTimesThatWrapMidnight() {
        assertFalse(FormValuePolicy.allowed(FormValuePolicy.Kind.DATE, "2025-01-01", "2026-01-01", null))
        assertTrue(FormValuePolicy.allowed(FormValuePolicy.Kind.TIME, "23:30", "22:00", "02:00"))
        assertFalse(FormValuePolicy.allowed(FormValuePolicy.Kind.TIME, "12:00", "22:00", "02:00"))
        assertTrue(FormValuePolicy.allowed(FormValuePolicy.Kind.DATETIME, "2026-11-15T10:30:00.001", null, "2026-11-15T10:30:00.002"))
        assertTrue(FormValuePolicy.allowed(FormValuePolicy.Kind.MONTH, "2026-11", "2026-01", "2026-12"))
    }

    @Test
    fun aDialogDismissalCannotCompleteTheSameGeckoResponseTwice() {
        val values = mutableListOf<String>()
        val response = OnceResponse<String>(values::add) { throw it }
        response.resolve { "chosen" }
        response.resolve { error("Already resolved") }
        assertEquals(listOf("chosen"), values)
    }
}

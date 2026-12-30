package dev.crow.browser

import org.junit.Assert.*
import org.junit.Test

class PendingPickerTest {
    @Test
    fun selectionAndCancellationEachCompleteExactlyOnce() {
        val picker = PendingPicker<String>()
        val responses = mutableListOf<String>()
        assertTrue(picker.begin(1, { "dismissed" }, responses::add) { throw it })
        picker.finish { "selected" }
        picker.finishCancelled()
        assertEquals(listOf("selected"), responses)
        assertTrue(picker.begin(2, { "dismissed" }, responses::add) { throw it })
        picker.finishCancelled()
        assertEquals(listOf("selected", "dismissed"), responses)
    }

    @Test
    fun navigationCancelsOwnerButOldPickerResultCannotReachAnotherTab() {
        val picker = PendingPicker<String>()
        val responses = mutableListOf<String>()
        picker.begin(1, { "dismissed" }, responses::add) { throw it }
        picker.cancelOwner(1)
        assertEquals(listOf("dismissed"), responses)
        assertFalse(picker.begin(2, { "wrong" }, responses::add) { throw it })
        picker.finish { error("Abandoned file selection must not be evaluated") }
        assertTrue(picker.begin(2, { "second cancelled" }, responses::add) { throw it })
        picker.finish { "second selected" }
        assertEquals(listOf("dismissed", "second selected"), responses)
    }

    @Test
    fun closingAnotherTabDoesNotCancelThePickerAndFailuresResolve() {
        val picker = PendingPicker<String>()
        val responses = mutableListOf<String>()
        val errors = mutableListOf<Throwable>()
        picker.begin(1, { "dismissed" }, responses::add, errors::add)
        picker.cancelOwner(2)
        picker.finish { "selected" }
        assertEquals(listOf("selected"), responses)
        picker.begin(1, { "dismissed" }, responses::add, errors::add)
        picker.finish { throw IllegalArgumentException("unreadable URI") }
        assertEquals(1, errors.size)
        assertFalse(picker.busy)
    }
}

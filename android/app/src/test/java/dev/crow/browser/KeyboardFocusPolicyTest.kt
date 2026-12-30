package dev.crow.browser

import org.junit.Assert.assertEquals
import org.junit.Test

class KeyboardFocusPolicyTest {
    @Test
    fun textEditorFocusIsDiscardedWhenActivityLosesWindowFocus() {
        assertEquals(true, KeyboardFocusPolicy.shouldDismissIme(windowFocused = false, editorFocused = true))
    }

    @Test
    fun focusLossWithoutFocusedEditorDoesNotRequestKeyboardDismissal() {
        assertEquals(false, KeyboardFocusPolicy.shouldDismissIme(windowFocused = false, editorFocused = false))
        assertEquals(false, KeyboardFocusPolicy.shouldDismissIme(windowFocused = true, editorFocused = true))
    }
}

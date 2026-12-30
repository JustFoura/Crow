package dev.crow.browser

object KeyboardFocusPolicy {
    fun shouldDismissIme(windowFocused: Boolean, editorFocused: Boolean): Boolean =
        editorFocused && !windowFocused
}

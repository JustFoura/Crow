package dev.crow.browser

import org.junit.Assert.assertEquals
import org.junit.Test

class WindowInsetsPolicyTest {
    @Test
    fun applyingInsetsWaitsForAnimationFramesBeforeUsingFinalKeyboardInset() {
        val padding = WindowInsetsPolicy.contentPaddingForApply(
            systemBars = InsetsValues(left = 0, top = 24, right = 0, bottom = 24),
            displayCutout = InsetsValues.ZERO,
            ime = InsetsValues(left = 0, top = 0, right = 0, bottom = 280),
            imeAnimationRunning = true,
        )

        assertEquals(InsetsValues(left = 0, top = 24, right = 0, bottom = 24), padding)
    }

    @Test
    fun contentPaddingAccountsForSystemBarsCutoutsAndKeyboard() {
        val padding = WindowInsetsPolicy.contentPadding(
            systemBars = InsetsValues(left = 0, top = 24, right = 0, bottom = 24),
            displayCutout = InsetsValues(left = 8, top = 32, right = 8, bottom = 0),
            ime = InsetsValues(left = 0, top = 0, right = 0, bottom = 270),
        )

        assertEquals(InsetsValues(left = 8, top = 32, right = 8, bottom = 270), padding)
    }

    @Test
    fun contentPaddingUsesSystemBarsWhenNoCutoutOrKeyboard() {
        val bars = InsetsValues(left = 0, top = 24, right = 0, bottom = 24)

        assertEquals(
            bars,
            WindowInsetsPolicy.contentPadding(bars, InsetsValues.ZERO, InsetsValues.ZERO),
        )
    }
}

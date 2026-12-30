package dev.crow.browser

data class InsetsValues(
    val left: Int,
    val top: Int,
    val right: Int,
    val bottom: Int,
) {
    companion object {
        val ZERO = InsetsValues(0, 0, 0, 0)
    }
}

object WindowInsetsPolicy {
    fun contentPaddingForApply(
        systemBars: InsetsValues,
        displayCutout: InsetsValues,
        ime: InsetsValues,
        imeAnimationRunning: Boolean,
    ) = contentPadding(
        systemBars = systemBars,
        displayCutout = displayCutout,
        ime = if (imeAnimationRunning) InsetsValues.ZERO else ime,
    )

    fun contentPadding(
        systemBars: InsetsValues,
        displayCutout: InsetsValues,
        ime: InsetsValues,
    ) = InsetsValues(
        left = maxOf(systemBars.left, displayCutout.left, ime.left),
        top = maxOf(systemBars.top, displayCutout.top, ime.top),
        right = maxOf(systemBars.right, displayCutout.right, ime.right),
        bottom = maxOf(systemBars.bottom, displayCutout.bottom, ime.bottom),
    )
}

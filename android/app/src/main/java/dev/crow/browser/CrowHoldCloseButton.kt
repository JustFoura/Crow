package dev.crow.browser

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.RectF
import android.view.MotionEvent
import android.view.View
import android.view.animation.LinearInterpolator

/**
 * Desktop's hold-to-clear tab close control: a quick tap closes the tab, while
 * holding starts a blue ring; holding it to the end clears the site's data and
 * closes the tab. Releasing early closes the tab normally.
 */
class CrowHoldCloseButton(
    context: Context,
    private val onClose: () -> Unit,
    private val onHoldClear: () -> Unit,
) : View(context) {

    private val density = resources.displayMetrics.density
    private val iconPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = 1.6f * density
        strokeCap = Paint.Cap.ROUND
    }
    private val ringPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = 1.8f * density
        strokeCap = Paint.Cap.ROUND
    }
    private val ringTrackPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = 1.4f * density
    }
    private val rect = RectF()
    private var holdAnimator: ValueAnimator? = null
    private var holdProgress = 0f
    private var cleared = false
    private var down = false
    private var holding = false

    init {
        isClickable = true
        isFocusable = true
        contentDescription = "Close tab"
        setWillNotDraw(false)
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val size = (36 * density).toInt()
        setMeasuredDimension(resolveSize(size, widthMeasureSpec), resolveSize(size, heightMeasureSpec))
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val cx = width / 2f
        val cy = height / 2f
        val icon = 4.2f * density
        iconPaint.color = if (down) CrowPalette.TEXT else CrowPalette.MUTED
        canvas.drawLine(cx - icon, cy - icon, cx + icon, cy + icon, iconPaint)
        canvas.drawLine(cx + icon, cy - icon, cx - icon, cy + icon, iconPaint)
        if (holdProgress > 0f || holding) {
            val radius = minOf(width, height) / 2f - 2.2f * density
            rect.set(cx - radius, cy - radius, cx + radius, cy + radius)
            ringTrackPaint.color = alphaColor(CrowPalette.TEXT, 22)
            canvas.drawArc(rect, -90f, 360f, false, ringTrackPaint)
            ringPaint.color = CrowPalette.BLUE
            canvas.drawArc(rect, -90f, 360f * holdProgress.coerceIn(0f, 1f), false, ringPaint)
        }
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                down = true
                holding = false
                cleared = false
                holdProgress = 0f
                invalidate()
                return true
            }
            MotionEvent.ACTION_MOVE -> {
                val inside = event.x >= 0 && event.y >= 0 && event.x <= width && event.y <= height
                if (!inside && holding) {
                    cancelHold()
                    down = false
                    invalidate()
                    return true
                }
                if (inside && down && !holding && event.eventTime - event.downTime >= HOLD_DELAY_MS) {
                    startHold()
                }
                return true
            }
            MotionEvent.ACTION_UP -> {
                if (!down) return false
                down = false
                if (holding) {
                    val complete = holdProgress >= 1f
                    cancelHold()
                    invalidate()
                    if (complete && !cleared) {
                        cleared = true
                        performClick()
                        onHoldClear()
                    } else {
                        performClick()
                        onClose()
                    }
                } else {
                    invalidate()
                    performClick()
                    onClose()
                }
                return true
            }
            MotionEvent.ACTION_CANCEL -> {
                down = false
                cancelHold()
                invalidate()
                return true
            }
        }
        return super.onTouchEvent(event)
    }

    override fun performClick(): Boolean {
        super.performClick()
        return true
    }

    private fun startHold() {
        holding = true
        holdProgress = 0f
        holdAnimator?.cancel()
        holdAnimator = ValueAnimator.ofFloat(0f, 1f).apply {
            duration = HOLD_CLEAR_MS
            interpolator = LinearInterpolator()
            addUpdateListener {
                holdProgress = it.animatedValue as Float
                invalidate()
            }
        }.also { it.start() }
    }

    private fun cancelHold() {
        holdAnimator?.cancel()
        holdAnimator = null
        holding = false
        holdProgress = 0f
    }

    override fun onDetachedFromWindow() {
        cancelHold()
        super.onDetachedFromWindow()
    }

    companion object {
        const val HOLD_DELAY_MS = 500L
        const val HOLD_CLEAR_MS = 2_000L
    }
}

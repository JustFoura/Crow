package dev.crow.browser

import android.animation.ValueAnimator
import android.content.Context
import android.content.res.ColorStateList
import android.content.res.Resources
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Typeface
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.util.TypedValue
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.animation.DecelerateInterpolator
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView

internal fun Context.dpInt(value: Number): Int =
    (value.toFloat() * resources.displayMetrics.density + 0.5f).toInt()

internal fun Context.dpF(value: Number): Float = value.toFloat() * resources.displayMetrics.density

internal fun roundedDrawable(
    fill: Int,
    strokeColor: Int = Color.TRANSPARENT,
    radiusPx: Float,
    strokeWidthPx: Float = Resources.getSystem().displayMetrics.density,
    topOnly: Boolean = false,
): GradientDrawable = GradientDrawable().apply {
    shape = GradientDrawable.RECTANGLE
    setColor(fill)
    if (topOnly) {
        cornerRadii = floatArrayOf(radiusPx, radiusPx, radiusPx, radiusPx, 0f, 0f, 0f, 0f)
    } else {
        cornerRadius = radiusPx
    }
    if (Color.alpha(strokeColor) > 0) setStroke(strokeWidthPx.coerceAtLeast(1f).toInt(), strokeColor)
}

internal fun rippleDrawable(
    fill: Int,
    strokeColor: Int = Color.TRANSPARENT,
    radiusPx: Float,
    rippleColor: Int = alphaColor(CrowPalette.TEXT, 28),
): RippleDrawable = RippleDrawable(
    ColorStateList.valueOf(rippleColor),
    roundedDrawable(fill, strokeColor, radiusPx),
    null,
)

internal fun rippleOnly(radiusPx: Float = 0f, rippleColor: Int = alphaColor(CrowPalette.TEXT, 28)): RippleDrawable =
    RippleDrawable(
        ColorStateList.valueOf(rippleColor),
        ColorDrawable(Color.TRANSPARENT),
        if (radiusPx > 0f) roundedDrawable(Color.WHITE, Color.TRANSPARENT, radiusPx) else null,
    )

internal fun crowText(
    context: Context,
    text: CharSequence,
    sizeSp: Float,
    color: Int,
    bold: Boolean = false,
): TextView = TextView(context).apply {
    this.text = text
    setTextSize(TypedValue.COMPLEX_UNIT_SP, sizeSp)
    setTextColor(color)
    if (bold) setTypeface(typeface, Typeface.BOLD)
    includeFontPadding = false
}

internal fun EditText.crowFieldStyle(hintColor: Int = CrowPalette.FAINT): EditText = apply {
    background = null
    setTextColor(CrowPalette.TEXT)
    setHintTextColor(hintColor)
    setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
    includeFontPadding = false
    setPadding(0, 0, 0, 0)
}

internal fun View.crowPressable(onClick: () -> Unit) {
    isClickable = true
    isFocusable = true
    setOnClickListener { onClick() }
}

enum class CrowIcon {
    BACK, FORWARD, RELOAD, CLOSE, PLUS, SEARCH, STAR, STAR_FILLED, SHIELD, SETTINGS, SIDEBAR,
    CHEVRON_LEFT, CHEVRON_RIGHT, CHEVRON_DOWN, FOLDER, PIN, DOWNLOAD, BOOKMARK, CLOCK, TRASH,
    EDIT, GLOBE, MORE, CHECK, DESKTOP, CODE, SHARE, PRINT, FULLSCREEN, IMAGE, EXTERNAL, COPY,
    ARROW_UP, ARROW_DOWN,
}

/** Draws the desktop's thin stroke icon set on a 24x24 grid. */
internal object CrowIconPainter {
    private fun starPath(): Path = Path().apply {
        val cx = 12f
        val cy = 12.4f
        val outer = 8.4f
        val inner = 3.7f
        for (index in 0 until 10) {
            val radius = if (index % 2 == 0) outer else inner
            val angle = Math.toRadians((-90 + index * 36).toDouble())
            val x = cx + radius * Math.cos(angle).toFloat()
            val y = cy + radius * Math.sin(angle).toFloat()
            if (index == 0) moveTo(x, y) else lineTo(x, y)
        }
        close()
    }

    private val star = starPath()

    fun draw(canvas: Canvas, icon: CrowIcon, color: Int, cx: Float, cy: Float, sizePx: Float, strokeDp: Float) {
        val scale = sizePx / 24f
        val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            this.color = color
            style = Paint.Style.STROKE
            strokeWidth = strokeDp / scale
            strokeCap = Paint.Cap.ROUND
            strokeJoin = Paint.Join.ROUND
        }
        val fill = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            this.color = color
            style = Paint.Style.FILL
        }
        canvas.save()
        canvas.translate(cx - 12f * scale, cy - 12f * scale)
        canvas.scale(scale, scale)
        when (icon) {
            CrowIcon.BACK -> line(canvas, paint, 15f, 5f, 8f, 12f, 15f, 19f)
            CrowIcon.FORWARD -> line(canvas, paint, 9f, 5f, 16f, 12f, 9f, 19f)
            CrowIcon.RELOAD -> {
                canvas.drawArc(RectF(5f, 5f, 19f, 19f), -48f, 300f, false, paint)
                line(canvas, paint, 17.2f, 3.6f, 17.2f, 7.4f, 13.4f, 7.4f)
            }
            CrowIcon.CLOSE -> {
                line(canvas, paint, 6.5f, 6.5f, 17.5f, 17.5f)
                line(canvas, paint, 17.5f, 6.5f, 6.5f, 17.5f)
            }
            CrowIcon.PLUS -> {
                line(canvas, paint, 12f, 5f, 12f, 19f)
                line(canvas, paint, 5f, 12f, 19f, 12f)
            }
            CrowIcon.SEARCH -> {
                canvas.drawCircle(10.8f, 10.8f, 6f, paint)
                line(canvas, paint, 15.4f, 15.4f, 20f, 20f)
            }
            CrowIcon.STAR -> canvas.drawPath(star, paint)
            CrowIcon.STAR_FILLED -> canvas.drawPath(star, fill)
            CrowIcon.SHIELD -> {
                val p = Path().apply {
                    moveTo(12f, 3.2f)
                    lineTo(19f, 6f)
                    lineTo(19f, 11.2f)
                    lineTo(17.6f, 15.6f)
                    lineTo(12f, 20.8f)
                    lineTo(6.4f, 15.6f)
                    lineTo(5f, 11.2f)
                    lineTo(5f, 6f)
                    close()
                }
                canvas.drawPath(p, paint)
            }
            CrowIcon.SETTINGS -> {
                canvas.drawCircle(12f, 12f, 3f, paint)
                canvas.drawCircle(12f, 12f, 6.6f, paint)
                for (index in 0 until 8) {
                    val angle = Math.toRadians(index * 45.0)
                    val dx = Math.cos(angle).toFloat()
                    val dy = Math.sin(angle).toFloat()
                    line(canvas, paint, 12f + dx * 6.6f, 12f + dy * 6.6f, 12f + dx * 9f, 12f + dy * 9f)
                }
            }
            CrowIcon.SIDEBAR -> {
                canvas.drawRoundRect(RectF(4f, 5f, 20f, 19f), 2.4f, 2.4f, paint)
                line(canvas, paint, 14.2f, 5f, 14.2f, 19f)
            }
            CrowIcon.CHEVRON_LEFT -> line(canvas, paint, 14.5f, 5.5f, 8f, 12f, 14.5f, 18.5f)
            CrowIcon.CHEVRON_RIGHT -> line(canvas, paint, 9.5f, 5.5f, 16f, 12f, 9.5f, 18.5f)
            CrowIcon.CHEVRON_DOWN -> line(canvas, paint, 5.5f, 9.5f, 12f, 16f, 18.5f, 9.5f)
            CrowIcon.FOLDER -> {
                val p = Path().apply {
                    moveTo(3.5f, 7f)
                    lineTo(3.5f, 18.5f)
                    lineTo(20.5f, 18.5f)
                    lineTo(20.5f, 8f)
                    lineTo(12.2f, 8f)
                    lineTo(10.2f, 5.2f)
                    lineTo(4.6f, 5.2f)
                    close()
                }
                canvas.drawPath(p, paint)
            }
            CrowIcon.PIN -> {
                val p = Path().apply {
                    moveTo(9f, 4.5f)
                    lineTo(15f, 4.5f)
                    lineTo(14f, 10f)
                    lineTo(17f, 13f)
                    lineTo(7f, 13f)
                    lineTo(10f, 10f)
                    close()
                }
                canvas.drawPath(p, paint)
                line(canvas, paint, 12f, 13f, 12f, 20f)
            }
            CrowIcon.DOWNLOAD -> {
                line(canvas, paint, 12f, 4f, 12f, 15f)
                line(canvas, paint, 7f, 10f, 12f, 15f, 17f, 10f)
                line(canvas, paint, 5f, 19.5f, 19f, 19.5f)
            }
            CrowIcon.BOOKMARK -> {
                val p = Path().apply {
                    moveTo(7f, 4f)
                    lineTo(17f, 4f)
                    lineTo(17f, 20f)
                    lineTo(12f, 16.2f)
                    lineTo(7f, 20f)
                    close()
                }
                canvas.drawPath(p, paint)
            }
            CrowIcon.CLOCK -> {
                canvas.drawCircle(12f, 12f, 8f, paint)
                line(canvas, paint, 12f, 7.5f, 12f, 12f, 15.5f, 14f)
            }
            CrowIcon.TRASH -> {
                line(canvas, paint, 5f, 7f, 19f, 7f)
                line(canvas, paint, 9f, 7f, 9f, 4.5f, 15f, 4.5f, 15f, 7f)
                line(canvas, paint, 6.8f, 7f, 8f, 19.5f, 16f, 19.5f, 17.2f, 7f)
                line(canvas, paint, 10.2f, 10.8f, 10.5f, 16f)
                line(canvas, paint, 13.8f, 10.8f, 13.5f, 16f)
            }
            CrowIcon.EDIT -> {
                line(canvas, paint, 4.5f, 19.5f, 5.5f, 15f, 15.8f, 4.7f, 19.3f, 8.2f, 9f, 18.5f)
                line(canvas, paint, 13.2f, 7.3f, 16.7f, 10.8f)
            }
            CrowIcon.GLOBE -> {
                canvas.drawCircle(12f, 12f, 8f, paint)
                canvas.drawOval(RectF(8f, 4f, 16f, 20f), paint)
                line(canvas, paint, 4f, 12f, 20f, 12f)
            }
            CrowIcon.MORE -> {
                canvas.drawCircle(6f, 12f, 1.6f, fill)
                canvas.drawCircle(12f, 12f, 1.6f, fill)
                canvas.drawCircle(18f, 12f, 1.6f, fill)
            }
            CrowIcon.CHECK -> line(canvas, paint, 5f, 12.5f, 10f, 17.5f, 19f, 7f)
            CrowIcon.DESKTOP -> {
                canvas.drawRoundRect(RectF(3f, 4.5f, 21f, 16f), 2f, 2f, paint)
                line(canvas, paint, 8f, 20f, 16f, 20f)
                line(canvas, paint, 12f, 16f, 12f, 20f)
            }
            CrowIcon.CODE -> {
                line(canvas, paint, 8f, 8f, 4f, 12f, 8f, 16f)
                line(canvas, paint, 16f, 8f, 20f, 12f, 16f, 16f)
                line(canvas, paint, 14f, 5f, 10f, 19f)
            }
            CrowIcon.SHARE -> {
                canvas.drawCircle(6f, 12f, 2.2f, paint)
                canvas.drawCircle(17.5f, 6f, 2.2f, paint)
                canvas.drawCircle(17.5f, 18f, 2.2f, paint)
                line(canvas, paint, 8f, 11f, 15.6f, 7f)
                line(canvas, paint, 8f, 13f, 15.6f, 17f)
            }
            CrowIcon.PRINT -> {
                line(canvas, paint, 6.5f, 9f, 6.5f, 17f, 17.5f, 17f, 17.5f, 9f)
                line(canvas, paint, 8f, 9f, 8f, 4.5f, 16f, 4.5f, 16f, 9f)
                line(canvas, paint, 8.5f, 14f, 15.5f, 14f)
                line(canvas, paint, 8f, 17f, 8f, 20f, 16f, 20f, 16f, 17f)
            }
            CrowIcon.FULLSCREEN -> {
                line(canvas, paint, 4f, 9f, 4f, 4f, 9f, 4f)
                line(canvas, paint, 15f, 4f, 20f, 4f, 20f, 9f)
                line(canvas, paint, 20f, 15f, 20f, 20f, 15f, 20f)
                line(canvas, paint, 9f, 20f, 4f, 20f, 4f, 15f)
            }
            CrowIcon.IMAGE -> {
                canvas.drawRoundRect(RectF(3.5f, 5f, 20.5f, 19f), 2.2f, 2.2f, paint)
                canvas.drawCircle(8.2f, 9.8f, 1.5f, paint)
                line(canvas, paint, 20f, 15.6f, 14.6f, 10.6f, 6.4f, 18.6f)
            }
            CrowIcon.EXTERNAL -> {
                line(canvas, paint, 14f, 4.5f, 19.5f, 4.5f, 19.5f, 10f)
                line(canvas, paint, 19.5f, 4.5f, 11f, 13f)
                line(canvas, paint, 10f, 5.5f, 5f, 5.5f, 5f, 19f, 18.5f, 19f, 18.5f, 14f)
            }
            CrowIcon.COPY -> {
                canvas.drawRoundRect(RectF(9f, 9f, 20f, 20f), 2f, 2f, paint)
                line(canvas, paint, 5f, 15f, 5f, 4f, 15f, 4f)
            }
            CrowIcon.ARROW_UP -> {
                line(canvas, paint, 12f, 19.5f, 12f, 4.5f)
                line(canvas, paint, 6f, 10.5f, 12f, 4.5f, 18f, 10.5f)
            }
            CrowIcon.ARROW_DOWN -> {
                line(canvas, paint, 12f, 4.5f, 12f, 19.5f)
                line(canvas, paint, 6f, 13.5f, 12f, 19.5f, 18f, 13.5f)
            }
        }
        canvas.restore()
    }

    private fun line(canvas: Canvas, paint: Paint, vararg points: Float) {
        if (points.size < 4) return
        val path = Path()
        path.moveTo(points[0], points[1])
        var index = 2
        while (index + 1 < points.size) {
            path.lineTo(points[index], points[index + 1])
            index += 2
        }
        canvas.drawPath(path, paint)
    }
}

internal class CrowIconView(context: Context) : View(context) {
    var icon: CrowIcon = CrowIcon.CHEVRON_RIGHT
        set(value) {
            field = value
            invalidate()
        }
    var tint: Int = CrowPalette.TEXT
        set(value) {
            field = value
            invalidate()
        }

    constructor(context: Context, icon: CrowIcon, tint: Int = CrowPalette.TEXT) : this(context) {
        this.icon = icon
        this.tint = tint
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val size = minOf(width, height).toFloat() * 0.82f
        CrowIconPainter.draw(canvas, icon, tint, width / 2f, height / 2f, size, 1.7f)
    }
}

/** A borderless icon button with the desktop's press feedback. */
internal class CrowIconButton(
    context: Context,
    icon: CrowIcon,
    contentDescription: String? = null,
    sizeDp: Int = 40,
    iconDp: Int = 20,
    onClick: (() -> Unit)? = null,
) : FrameLayout(context) {
    val iconView: CrowIconView = CrowIconView(context, icon, CrowPalette.TEXT)
    private val touchSlop = android.view.ViewConfiguration.get(context).scaledTouchSlop

    init {
        this.contentDescription = contentDescription
        layoutParams?.let { } // keep default
        minimumWidth = context.dpInt(sizeDp)
        minimumHeight = context.dpInt(sizeDp)
        background = rippleOnly(context.dpF(sizeDp / 2f))
        addView(
            iconView,
            LayoutParams(context.dpInt(iconDp + 6), context.dpInt(iconDp + 6), Gravity.CENTER),
        )
        if (onClick != null) {
            setOnClickListener { onClick() }
        }
        setOnTouchListener { view, event ->
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    view.animate().scaleX(0.92f).scaleY(0.92f).setDuration(70).start()
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    view.animate().scaleX(1f).scaleY(1f).setDuration(110)
                        .setInterpolator(DecelerateInterpolator()).start()
                }
            }
            false
        }
        isClickable = true
        isFocusable = true
    }

    override fun setEnabled(enabled: Boolean) {
        super.setEnabled(enabled)
        iconView.isEnabled = enabled
        alpha = if (enabled) 1f else 0.32f
    }

    fun setIcon(icon: CrowIcon) {
        iconView.icon = icon
    }

    fun setIconTint(color: Int) {
        iconView.tint = color
    }
}

/** Desktop's compact toggle switch. */
internal class CrowSwitch(context: Context, checked: Boolean = false) : View(context) {
    var checked: Boolean = checked
        set(value) {
            if (field == value) return
            field = value
            animateTo(if (value) 1f else 0f)
            onChanged?.invoke(value)
        }
    var onChanged: ((Boolean) -> Unit)? = null
    private var fraction = if (checked) 1f else 0f
    private var animator: ValueAnimator? = null
    private val trackPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val thumbPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val borderPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = context.dpF(1)
    }

    init {
        isClickable = true
        isFocusable = true
        contentDescription = if (checked) "On" else "Off"
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        setMeasuredDimension(resolveSize(context.dpInt(40), widthMeasureSpec), resolveSize(context.dpInt(24), heightMeasureSpec))
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val trackHeight = context.dpF(20)
        val trackWidth = context.dpF(36).coerceAtMost(width.toFloat())
        val left = (width - trackWidth) / 2f
        val top = (height - trackHeight) / 2f
        val rect = RectF(left, top, left + trackWidth, top + trackHeight)
        val on = mixColors(CrowPalette.ACCENT, CrowPalette.BLUE, fraction)
        trackPaint.color = alphaColor(CrowPalette.TEXT, (22 + 24 * (1f - fraction)).toInt())
        canvas.drawRoundRect(rect, trackHeight / 2f, trackHeight / 2f, trackPaint)
        if (fraction > 0.01f) {
            trackPaint.color = alphaColor(on, (255 * fraction).toInt())
            canvas.drawRoundRect(rect, trackHeight / 2f, trackHeight / 2f, trackPaint)
        }
        borderPaint.color = CrowPalette.CARD_BORDER
        canvas.drawRoundRect(rect, trackHeight / 2f, trackHeight / 2f, borderPaint)
        val thumbRadius = context.dpF(7.4f)
        val thumbStart = left + trackHeight / 2f
        val thumbEnd = left + trackWidth - trackHeight / 2f
        val thumbX = thumbStart + (thumbEnd - thumbStart) * fraction
        thumbPaint.color = mixColors(CrowPalette.MUTED, CrowPalette.ON_ACCENT, fraction)
        canvas.drawCircle(thumbX, top + trackHeight / 2f, thumbRadius, thumbPaint)
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_UP -> {
                if (isEnabled && event.x >= 0 && event.y >= 0 && event.x <= width && event.y <= height) {
                    performClick()
                    checked = !checked
                }
                return true
            }
            MotionEvent.ACTION_DOWN -> return true
            MotionEvent.ACTION_CANCEL -> return true
        }
        return super.onTouchEvent(event)
    }

    override fun performClick(): Boolean {
        super.performClick()
        return true
    }

    override fun setEnabled(enabled: Boolean) {
        super.setEnabled(enabled)
        alpha = if (enabled) 1f else 0.35f
    }

    private fun animateTo(target: Float) {
        animator?.cancel()
        contentDescription = if (target > 0.5f) "On" else "Off"
        animator = ValueAnimator.ofFloat(fraction, target).apply {
            duration = 130
            addUpdateListener {
                fraction = it.animatedValue as Float
                invalidate()
            }
        }.also { it.start() }
    }

    override fun onDetachedFromWindow() {
        animator?.cancel()
        super.onDetachedFromWindow()
    }
}

/** Thin blue load-progress line under the address pill. */
internal class CrowProgressView(context: Context) : View(context) {
    var progress: Float? = null
        set(value) {
            field = value
            visibility = if (value == null) INVISIBLE else VISIBLE
            invalidate()
        }
    private val trackPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val barPaint = Paint(Paint.ANTI_ALIAS_FLAG)

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        setMeasuredDimension(MeasureSpec.getSize(widthMeasureSpec), context.dpInt(3))
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val value = progress ?: return
        val h = height.toFloat()
        val y = h / 2f
        trackPaint.color = alphaColor(CrowPalette.TEXT, 18)
        canvas.drawRoundRect(RectF(0f, y - h / 4f, width.toFloat(), y + h / 4f), h / 2f, h / 2f, trackPaint)
        barPaint.color = CrowPalette.BLUE
        val end = width.toFloat() * value.coerceIn(0.02f, 1f)
        canvas.drawRoundRect(RectF(0f, y - h / 4f, end, y + h / 4f), h / 2f, h / 2f, barPaint)
    }
}

/** Engine logo button: official logo for Google/DuckDuckGo/Bing, letter chip otherwise. */
internal class CrowEngineBadge(context: Context) : FrameLayout(context) {
    private val image = ImageView(context).apply {
        scaleType = ImageView.ScaleType.FIT_CENTER
    }
    private val letter = TextView(context).apply {
        gravity = Gravity.CENTER
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
        setTypeface(typeface, Typeface.BOLD)
        includeFontPadding = false
    }

    init {
        addView(image, LayoutParams(context.dpInt(22), context.dpInt(22), Gravity.CENTER))
        addView(letter, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val size = context.dpInt(28)
        setMeasuredDimension(resolveSize(size, widthMeasureSpec), resolveSize(size, heightMeasureSpec))
    }

    fun setChoice(choice: EngineChoice, label: String) {
        val logo = when (choice.builtin) {
            SearchEngine.GOOGLE -> R.drawable.engine_google
            SearchEngine.DUCKDUCKGO -> R.drawable.engine_duckduckgo
            SearchEngine.BING -> R.drawable.engine_bing
            else -> 0
        }
        if (logo != 0) {
            image.setImageResource(logo)
            image.visibility = VISIBLE
            letter.visibility = GONE
        } else {
            image.visibility = GONE
            letter.visibility = VISIBLE
            val initial = label.trim().firstOrNull()?.uppercase() ?: "G"
            letter.text = initial
            letter.setTextColor(CrowPalette.TEXT)
            letter.background = roundedDrawable(CrowPalette.CARD, CrowPalette.CARD_BORDER, context.dpF(14))
        }
        contentDescription = "Search engine: $label"
    }
}

/** Favicon or a monochrome letter chip. */
internal class CrowFaviconView(context: Context) : FrameLayout(context) {
    private val image = ImageView(context).apply {
        scaleType = ImageView.ScaleType.FIT_CENTER
    }
    private val letter = TextView(context).apply {
        gravity = Gravity.CENTER
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 10f)
        setTypeface(typeface, Typeface.BOLD)
        includeFontPadding = false
    }

    init {
        addView(image, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        addView(letter, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        show(null, null)
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val size = context.dpInt(22)
        setMeasuredDimension(resolveSize(size, widthMeasureSpec), resolveSize(size, heightMeasureSpec))
    }

    fun show(bitmap: Bitmap?, host: String?, fallback: String = "") {
        if (bitmap != null) {
            image.setImageBitmap(bitmap)
            image.visibility = VISIBLE
            letter.visibility = GONE
        } else {
            image.visibility = GONE
            letter.visibility = VISIBLE
            letter.text = FaviconPolicy.letterFor(host?.takeIf { it.isNotBlank() } ?: fallback)
            letter.setTextColor(CrowPalette.MUTED)
            letter.background = roundedDrawable(CrowPalette.CARD, CrowPalette.CARD_BORDER, context.dpF(6))
        }
    }
}

/** Simple crow logo tinted with the current text color. */
internal fun crowLogoView(context: Context, sizeDp: Int = 24): ImageView =
    ImageView(context).apply {
        setImageResource(R.drawable.crow_logo)
        scaleType = ImageView.ScaleType.FIT_CENTER
        setColorFilter(CrowPalette.TEXT)
        contentDescription = "Crow"
        layoutParams = LinearLayout.LayoutParams(context.dpInt(sizeDp), context.dpInt(sizeDp))
    }

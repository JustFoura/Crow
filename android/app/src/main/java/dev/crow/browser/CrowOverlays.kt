package dev.crow.browser

import android.content.Context
import android.graphics.Color
import android.os.Handler
import android.os.Looper
import android.text.InputType
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.animation.DecelerateInterpolator
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView

data class CrowField(
    val value: String = "",
    val hint: String = "",
    val inputType: Int = InputType.TYPE_CLASS_TEXT,
    val label: String? = null,
    val allowEmpty: Boolean = true,
    val singleLine: Boolean = true,
)

enum class CrowButtonStyle { PRIMARY, NORMAL, DANGER }

class CrowDialogButton(
    val label: String,
    val style: CrowButtonStyle = CrowButtonStyle.NORMAL,
    val onClick: (List<String>) -> Unit = {},
)

private class MaxHeightScrollView(context: Context, private val maxHeight: () -> Int) : ScrollView(context) {
    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val limit = maxHeight()
        val capped = if (limit > 0) MeasureSpec.makeMeasureSpec(limit, MeasureSpec.AT_MOST) else heightMeasureSpec
        super.onMeasure(widthMeasureSpec, capped)
    }
}

/**
 * Sheets, dialogs and toasts drawn above the browser surface. Sheets float as
 * rounded cards with the desktop's modal tokens; dialogs center like the
 * desktop prompts.
 */
class CrowOverlayController(
    private val host: FrameLayout,
    private val context: Context,
) {
    private var sheetScrim: View? = null
    private var sheetCard: View? = null
    private var sheetDismissCallback: (() -> Unit)? = null
    private var dialogScrim: View? = null
    private var dialogCard: View? = null
    private var dialogCancel: (() -> Unit)? = null
    private var toastView: View? = null
    private val handler = Handler(Looper.getMainLooper())

    val hasSheet: Boolean get() = sheetCard != null
    val hasDialog: Boolean get() = dialogCard != null

    fun dismissTop(): Boolean {
        if (hasDialog) {
            dismissDialog(cancelled = true)
            return true
        }
        if (hasSheet) {
            dismissSheet(notify = true)
            return true
        }
        return false
    }

    fun dismissAll() {
        dismissDialog(cancelled = false)
        dismissSheet(notify = false)
        toastView?.let { host.removeView(it) }
        toastView = null
    }

    // ---- Sheets ----

    fun showSheet(
        title: String? = null,
        subtitle: String? = null,
        onDismiss: (() -> Unit)? = null,
        build: (LinearLayout) -> Unit,
    ) {
        removeSheetViews()
        val scrim = View(context).apply {
            setBackgroundColor(alphaColor(Color.BLACK, if (CrowPalette.isLight) 0x46 else 0x6E))
            alpha = 0f
            setOnClickListener { dismissSheet(notify = true) }
        }
        host.addView(scrim, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        scrim.animate().alpha(1f).setDuration(160).start()

        val card = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            background = roundedDrawable(CrowPalette.MODAL_SURFACE, CrowPalette.MODAL_BORDER, context.dpF(16))
            elevation = context.dpF(12)
            clipToOutline = false
        }
        if (title != null) {
            card.addView(sheetHeader(title, subtitle) { dismissSheet(notify = true) })
        }
        val column = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
        build(column)
        val scroll = MaxHeightScrollView(context) { (host.height * 0.82f).toInt().takeIf { it > 0 } ?: context.dpInt(560) }
        scroll.isFillViewport = false
        scroll.addView(column)
        card.addView(scroll, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        card.addView(View(context).apply { layoutParams = LinearLayout.LayoutParams(1, context.dpInt(8)) })

        val params = FrameLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.WRAP_CONTENT,
            Gravity.BOTTOM,
        ).apply {
            val margin = context.dpInt(8)
            setMargins(margin, 0, margin, margin + bottomInset())
        }
        host.addView(card, params)
        card.translationY = context.dpF(48)
        card.alpha = 0f
        card.animate().translationY(0f).alpha(1f).setDuration(190).setInterpolator(DecelerateInterpolator()).start()

        sheetScrim = scrim
        sheetCard = card
        sheetDismissCallback = onDismiss
    }

    private fun bottomInset(): Int {
        val insets = host.rootWindowInsets ?: return 0
        return if (android.os.Build.VERSION.SDK_INT >= 30) {
            insets.getInsets(android.view.WindowInsets.Type.systemBars()).bottom.coerceAtLeast(0)
        } else {
            @Suppress("DEPRECATION")
            insets.systemWindowInsetBottom.coerceAtLeast(0)
        }
    }

    fun sheetHeader(title: String, subtitle: String? = null, onClose: () -> Unit): View =
        LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(context.dpInt(18), context.dpInt(12), context.dpInt(8), context.dpInt(6))
            val texts = LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
            }
            texts.addView(crowText(context, title, 15f, CrowPalette.TEXT, bold = true))
            if (subtitle != null) {
                texts.addView(
                    crowText(context, subtitle, 11.5f, CrowPalette.MUTED).apply {
                        setPadding(0, context.dpInt(3), 0, 0)
                    },
                )
            }
            addView(texts)
            addView(
                CrowIconButton(context, CrowIcon.CLOSE, "Close", sizeDp = 34, iconDp = 16) { onClose() }.apply {
                    setIconTint(CrowPalette.MUTED)
                },
            )
        }

    fun sheetRow(
        label: String,
        icon: CrowIcon? = null,
        subtitle: String? = null,
        trailing: String? = null,
        checked: Boolean = false,
        danger: Boolean = false,
        enabled: Boolean = true,
        onClick: () -> Unit,
    ): View {
        val row = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            minimumHeight = context.dpInt(48)
            setPadding(context.dpInt(16), context.dpInt(7), context.dpInt(14), context.dpInt(7))
            background = rippleDrawable(0, 0, context.dpF(10))
        }
        if (icon != null) {
            row.addView(
                CrowIconView(context, icon, if (danger) CrowPalette.DANGER else CrowPalette.MUTED).apply {
                    alpha = if (enabled) 1f else 0.4f
                },
                LinearLayout.LayoutParams(context.dpInt(22), context.dpInt(22)).apply {
                    rightMargin = context.dpInt(12)
                },
            )
        }
        val texts = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        val labelColor = when {
            !enabled -> CrowPalette.FAINT
            danger -> CrowPalette.DANGER
            else -> CrowPalette.TEXT
        }
        texts.addView(crowText(context, label, 14f, labelColor))
        if (subtitle != null) {
            texts.addView(
                crowText(context, subtitle, 11.5f, CrowPalette.MUTED).apply {
                    setPadding(0, context.dpInt(3), 0, 0)
                },
            )
        }
        row.addView(texts)
        if (trailing != null) {
            row.addView(
                crowText(context, trailing, 11.5f, CrowPalette.FAINT).apply {
                    setPadding(context.dpInt(8), 0, 0, 0)
                },
            )
        }
        if (checked) {
            row.addView(
                CrowIconView(context, CrowIcon.CHECK, CrowPalette.BLUE).apply {
                    setPadding(0, 0, 0, 0)
                },
                LinearLayout.LayoutParams(context.dpInt(20), context.dpInt(20)).apply {
                    leftMargin = context.dpInt(8)
                },
            )
        }
        if (enabled) {
            row.isClickable = true
            row.isFocusable = true
            row.setOnClickListener { onClick() }
        } else {
            row.alpha = 0.45f
        }
        return row
    }

    fun sheetSectionLabel(text: String): View =
        crowText(context, text.uppercase(), 10.5f, CrowPalette.FAINT, bold = true).apply {
            setPadding(context.dpInt(18), context.dpInt(14), context.dpInt(18), context.dpInt(4))
            letterSpacing = 0.08f
        }

    fun sheetDivider(): View =
        View(context).apply {
            setBackgroundColor(CrowPalette.CARD_BORDER)
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 1).apply {
                topMargin = context.dpInt(6)
                bottomMargin = context.dpInt(6)
            }
        }

    fun dismissSheet(notify: Boolean) {
        val scrim = sheetScrim
        val card = sheetCard
        val callback = sheetDismissCallback
        sheetScrim = null
        sheetCard = null
        sheetDismissCallback = null
        if (scrim != null) {
            scrim.animate().alpha(0f).setDuration(130).withEndAction { host.removeView(scrim) }.start()
        }
        if (card != null) {
            card.animate()
                .translationY(card.height.toFloat() * 0.4f + context.dpF(24))
                .alpha(0f)
                .setDuration(140)
                .withEndAction { host.removeView(card) }
                .start()
        }
        if (notify) callback?.invoke()
    }

    private fun removeSheetViews() {
        sheetScrim?.let { host.removeView(it) }
        sheetCard?.let { host.removeView(it) }
        sheetScrim = null
        sheetCard = null
        sheetDismissCallback = null
    }

    // ---- Dialogs ----

    fun showDialog(
        title: String,
        message: String? = null,
        fields: List<CrowField> = emptyList(),
        buttons: List<CrowDialogButton>,
        validate: ((List<String>) -> String?)? = null,
        cancelOnScrim: Boolean = true,
        showCancel: Boolean = true,
        onCancel: (() -> Unit)? = null,
        extraContent: ((LinearLayout) -> Unit)? = null,
    ) {
        removeDialogViews()
        val scrim = View(context).apply {
            setBackgroundColor(alphaColor(Color.BLACK, if (CrowPalette.isLight) 0x52000000 else 0x7A000000))
            alpha = 0f
            setOnClickListener {
                if (cancelOnScrim) dismissDialog(cancelled = true)
            }
        }
        host.addView(scrim, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        scrim.animate().alpha(1f).setDuration(150).start()

        val card = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            background = roundedDrawable(CrowPalette.MODAL_SURFACE, CrowPalette.MODAL_BORDER, context.dpF(16))
            elevation = context.dpF(14)
            setPadding(context.dpInt(18), context.dpInt(16), context.dpInt(18), context.dpInt(14))
        }
        card.addView(crowText(context, title, 15.5f, CrowPalette.TEXT, bold = true))
        if (message != null) {
            card.addView(
                crowText(context, message, 12.5f, CrowPalette.MUTED).apply {
                    setLineSpacing(context.dpF(2.5f), 1f)
                    setPadding(0, context.dpInt(8), 0, 0)
                },
            )
        }
        val inputs = ArrayList<EditText>()
        fields.forEach { field ->
            if (field.label != null) {
                card.addView(
                    crowText(context, field.label, 11.5f, CrowPalette.MUTED).apply {
                        setPadding(0, context.dpInt(12), 0, context.dpInt(5))
                    },
                )
            }
            val edit = EditText(context).apply {
                crowFieldStyle()
                setText(field.value)
                hint = field.hint
                inputType = field.inputType
                isSingleLine = field.singleLine
                if (!field.singleLine) {
                    minLines = 2
                    gravity = Gravity.TOP
                    imeOptions = EditorInfo.IME_FLAG_NO_ENTER_ACTION
                }
                background = roundedDrawable(CrowPalette.FIELD, CrowPalette.FIELD_BORDER, context.dpF(9))
                setPadding(context.dpInt(11), context.dpInt(9), context.dpInt(11), context.dpInt(9))
                setSelection(text.length)
            }
            card.addView(edit, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                topMargin = if (field.label == null) context.dpInt(12) else 0
            })
            inputs.add(edit)
        }
        val errorView = crowText(context, "", 12f, CrowPalette.DANGER).apply {
            visibility = View.GONE
            setPadding(0, context.dpInt(9), 0, 0)
        }
        extraContent?.invoke(card)
        card.addView(errorView)

        val buttonRow = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.END or Gravity.CENTER_VERTICAL
            setPadding(0, context.dpInt(14), 0, 0)
        }
        if (showCancel) {
            buttonRow.addView(dialogButton("Cancel", CrowButtonStyle.NORMAL) { dismissDialog(cancelled = true) })
        }
        buttons.forEach { button ->
            val view = dialogButton(button.label, button.style) {
                val values: List<String> = inputs.map { it.text.toString() }
                if (button.style == CrowButtonStyle.PRIMARY) {
                    for (index in fields.indices) {
                        if (!fields[index].allowEmpty && values[index].isBlank()) {
                            errorView.text = "This field is required."
                            errorView.visibility = View.VISIBLE
                            inputs.getOrNull(index)?.requestFocus()
                            return@dialogButton
                        }
                    }
                    val error = validate?.invoke(values)
                    if (error != null) {
                        errorView.text = error
                        errorView.visibility = View.VISIBLE
                        return@dialogButton
                    }
                }
                dismissDialog(cancelled = false)
                button.onClick(values)
            }
            buttonRow.addView(view, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                leftMargin = context.dpInt(8)
            })
        }
        card.addView(buttonRow)

        val width = minOf(context.resources.displayMetrics.widthPixels - context.dpInt(40), context.dpInt(380))
        val params = FrameLayout.LayoutParams(width, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.CENTER).apply {
            setMargins(0, 0, 0, bottomInset())
        }
        host.addView(card, params)
        card.scaleX = 0.96f
        card.scaleY = 0.96f
        card.alpha = 0f
        card.animate().scaleX(1f).scaleY(1f).alpha(1f).setDuration(160).setInterpolator(DecelerateInterpolator()).start()

        dialogScrim = scrim
        dialogCard = card
        dialogCancel = onCancel
        val firstField = inputs.firstOrNull()
        if (firstField != null) {
            firstField.requestFocus()
            host.post {
                val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as android.view.inputmethod.InputMethodManager
                imm.showSoftInput(firstField, android.view.inputmethod.InputMethodManager.SHOW_IMPLICIT)
            }
        }
    }

    private fun dialogButton(label: String, style: CrowButtonStyle, onClick: () -> Unit): View {
        val (textColor, bg) = when (style) {
            CrowButtonStyle.PRIMARY -> Pair(CrowPalette.ON_ACCENT, rippleDrawable(CrowPalette.ACCENT, 0, context.dpF(9), alphaColor(CrowPalette.ON_ACCENT, 40)))
            CrowButtonStyle.DANGER -> Pair(CrowPalette.DANGER, rippleDrawable(CrowPalette.HOVER, CrowPalette.CARD_BORDER, context.dpF(9)))
            CrowButtonStyle.NORMAL -> Pair(CrowPalette.TEXT, rippleDrawable(CrowPalette.HOVER, CrowPalette.CARD_BORDER, context.dpF(9)))
        }
        return TextView(context).apply {
            text = label
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            setTextColor(textColor)
            setTypeface(typeface, android.graphics.Typeface.BOLD)
            includeFontPadding = false
            gravity = Gravity.CENTER
            setPadding(context.dpInt(15), context.dpInt(9), context.dpInt(15), context.dpInt(9))
            background = bg
            crowPressable(onClick)
        }
    }

    fun dismissDialog(cancelled: Boolean) {
        val scrim = dialogScrim
        val card = dialogCard
        val cancel = dialogCancel
        dialogScrim = null
        dialogCard = null
        dialogCancel = null
        if (scrim != null) {
            scrim.animate().alpha(0f).setDuration(120).withEndAction { host.removeView(scrim) }.start()
        }
        if (card != null) {
            card.animate().alpha(0f).scaleX(0.97f).scaleY(0.97f).setDuration(120)
                .withEndAction { host.removeView(card) }.start()
        }
        if (cancelled) cancel?.invoke()
    }

    private fun removeDialogViews() {
        dialogScrim?.let { host.removeView(it) }
        dialogCard?.let { host.removeView(it) }
        dialogScrim = null
        dialogCard = null
        dialogCancel = null
    }

    // ---- Toast ----

    fun toast(message: String) {
        toastView?.let { host.removeView(it) }
        val view = crowText(context, message, 13f, CrowPalette.TEXT).apply {
            gravity = Gravity.CENTER
            background = roundedDrawable(CrowPalette.MODAL_SURFACE, CrowPalette.MODAL_BORDER, context.dpF(14))
            setPadding(context.dpInt(16), context.dpInt(10), context.dpInt(16), context.dpInt(10))
            elevation = context.dpF(8)
            maxWidth = context.dpInt(320)
        }
        val params = FrameLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL).apply {
            bottomMargin = context.dpInt(86) + bottomInset()
        }
        host.addView(view, params)
        view.alpha = 0f
        view.translationY = context.dpF(10)
        view.animate().alpha(1f).translationY(0f).setDuration(150).start()
        toastView = view
        handler.postDelayed({
            if (toastView === view) {
                view.animate().alpha(0f).setDuration(180).withEndAction { host.removeView(view) }.start()
                toastView = null
            }
        }, 1900)
    }
}

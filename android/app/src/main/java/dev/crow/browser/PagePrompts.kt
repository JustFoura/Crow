package dev.crow.browser

import android.app.Activity
import android.app.AlertDialog
import android.app.DatePickerDialog
import android.app.TimePickerDialog
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.CheckBox
import android.widget.EditText
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.NumberPicker
import android.widget.ScrollView
import android.widget.Toast
import org.mozilla.geckoview.AllowOrDeny
import org.mozilla.geckoview.GeckoSession
import org.mozilla.geckoview.GeckoSession.PromptDelegate.PromptResponse
import java.util.Calendar

/**
 * Answers Gecko page prompts: alert, confirm, text, password, choice, color and
 * date/time inputs, beforeunload and repost confirmations. Simple prompts use
 * Crow's own dialog; system pickers handle choices and date/time values.
 */
class PagePrompts(
    private val activity: Activity,
    private val overlay: CrowOverlayController,
) {
    fun show(
        prompt: GeckoSession.PromptDelegate.BasePrompt,
        settle: OnceResponse<PromptResponse>,
    ) {
        when (prompt) {
            is GeckoSession.PromptDelegate.AlertPrompt -> showAlert(prompt, settle)
            is GeckoSession.PromptDelegate.ButtonPrompt -> showButton(prompt, settle)
            is GeckoSession.PromptDelegate.TextPrompt -> showText(prompt, settle)
            is GeckoSession.PromptDelegate.AuthPrompt -> showAuth(prompt, settle)
            is GeckoSession.PromptDelegate.ChoicePrompt -> showChoice(prompt, settle)
            is GeckoSession.PromptDelegate.ColorPrompt -> showColor(prompt, settle)
            is GeckoSession.PromptDelegate.DateTimePrompt -> showDateTime(prompt, settle)
            is GeckoSession.PromptDelegate.BeforeUnloadPrompt ->
                showAllowDeny(prompt.title, activity.getString(R.string.prompt_leave_site), settle, prompt::confirm)
            is GeckoSession.PromptDelegate.RepostConfirmPrompt ->
                showAllowDeny(prompt.title, activity.getString(R.string.prompt_repost), settle, prompt::confirm)
            else -> settle.resolve(prompt::dismiss)
        }
    }

    private fun showAlert(
        prompt: GeckoSession.PromptDelegate.AlertPrompt,
        settle: OnceResponse<PromptResponse>,
    ) {
        // alert() ignores its response and GeckoView exposes no alert confirmation,
        // so closing the dialog settles the prompt as dismissed; the page resumes.
        overlay.showDialog(
            title = prompt.title ?: "",
            message = prompt.message,
            buttons = listOf(CrowDialogButton("OK", CrowButtonStyle.PRIMARY) { settle.resolve(prompt::dismiss) }),
            showCancel = false,
            onCancel = { settle.resolve(prompt::dismiss) },
        )
    }

    private fun showButton(
        prompt: GeckoSession.PromptDelegate.ButtonPrompt,
        settle: OnceResponse<PromptResponse>,
    ) {
        overlay.showDialog(
            title = prompt.title ?: "",
            message = prompt.message,
            buttons = listOf(
                CrowDialogButton("OK", CrowButtonStyle.PRIMARY) {
                    settle.resolve { prompt.confirm(GeckoSession.PromptDelegate.ButtonPrompt.Type.POSITIVE) }
                },
            ),
            onCancel = {
                settle.resolve { prompt.confirm(GeckoSession.PromptDelegate.ButtonPrompt.Type.NEGATIVE) }
            },
        )
    }

    private fun showAllowDeny(
        title: String?,
        message: String,
        settle: OnceResponse<PromptResponse>,
        confirm: (AllowOrDeny) -> PromptResponse,
    ) {
        overlay.showDialog(
            title = title ?: "",
            message = message,
            buttons = listOf(
                CrowDialogButton("OK", CrowButtonStyle.PRIMARY) { settle.resolve { confirm(AllowOrDeny.ALLOW) } },
            ),
            onCancel = { settle.resolve { confirm(AllowOrDeny.DENY) } },
        )
    }

    private fun showText(
        prompt: GeckoSession.PromptDelegate.TextPrompt,
        settle: OnceResponse<PromptResponse>,
    ) {
        overlay.showDialog(
            title = prompt.title ?: "",
            message = prompt.message,
            fields = listOf(CrowField(value = prompt.defaultValue.orEmpty(), allowEmpty = true)),
            buttons = listOf(
                CrowDialogButton("OK", CrowButtonStyle.PRIMARY) { values ->
                    settle.resolve { prompt.confirm(values.firstOrNull().orEmpty()) }
                },
            ),
            onCancel = { settle.resolve(prompt::dismiss) },
        )
    }

    private fun showAuth(
        prompt: GeckoSession.PromptDelegate.AuthPrompt,
        settle: OnceResponse<PromptResponse>,
    ) {
        val flags = prompt.authOptions.flags
        val passwordOnly = (flags and GeckoSession.PromptDelegate.AuthPrompt.AuthOptions.Flags.ONLY_PASSWORD) != 0
        val fields = ArrayList<CrowField>()
        if (!passwordOnly) {
            fields.add(
                CrowField(
                    hint = activity.getString(R.string.prompt_username),
                    label = activity.getString(R.string.prompt_username),
                    inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_WEB_EDIT_TEXT,
                ),
            )
        }
        fields.add(
            CrowField(
                hint = activity.getString(R.string.prompt_password),
                label = activity.getString(R.string.prompt_password),
                inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD,
            ),
        )
        overlay.showDialog(
            title = prompt.title ?: "",
            message = prompt.message,
            fields = fields,
            buttons = listOf(
                CrowDialogButton("Sign in", CrowButtonStyle.PRIMARY) { values ->
                    val user = if (passwordOnly) "" else values.firstOrNull().orEmpty()
                    val pass = if (passwordOnly) values.firstOrNull().orEmpty() else values.getOrNull(1).orEmpty()
                    settle.resolve { prompt.confirm(user, pass) }
                },
            ),
            onCancel = { settle.resolve(prompt::dismiss) },
        )
    }

    private fun showChoice(
        prompt: GeckoSession.PromptDelegate.ChoicePrompt,
        settle: OnceResponse<PromptResponse>,
    ) {
        val choices = prompt.choices.filter { !it.disabled && !it.separator }
        if (choices.isEmpty()) {
            settle.resolve(prompt::dismiss)
            return
        }
        val builder = AlertDialog.Builder(activity).setTitle(prompt.title)
        if (prompt.type == GeckoSession.PromptDelegate.ChoicePrompt.Type.SINGLE ||
            prompt.type == GeckoSession.PromptDelegate.ChoicePrompt.Type.MENU
        ) {
            val labels = choices.map { it.label }.toTypedArray()
            val checked = choices.indexOfFirst { it.selected }
            builder
                .setSingleChoiceItems(labels, checked) { dialog, which ->
                    dialog.dismiss()
                    settle.resolve { prompt.confirm(choices[which]) }
                }
                .setNegativeButton(android.R.string.cancel) { _, _ -> settle.resolve(prompt::dismiss) }
                .setOnCancelListener { settle.resolve(prompt::dismiss) }
                .show()
        } else {
            val boxes = choices.map { choice ->
                CheckBox(activity).apply {
                    text = choice.label
                    isChecked = choice.selected
                }
            }
            val pad = dp(20)
            val list = LinearLayout(activity).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(pad, pad / 2, pad, 0)
                boxes.forEach(::addView)
            }
            builder
                .setView(ScrollView(activity).apply { addView(list) })
                .setPositiveButton(android.R.string.ok) { _, _ ->
                    settle.resolve {
                        prompt.confirm(choices.filterIndexed { index, _ -> boxes[index].isChecked }.toTypedArray())
                    }
                }
                .setNegativeButton(android.R.string.cancel) { _, _ -> settle.resolve(prompt::dismiss) }
                .setOnCancelListener { settle.resolve(prompt::dismiss) }
                .show()
        }
    }

    private fun showColor(
        prompt: GeckoSession.PromptDelegate.ColorPrompt,
        settle: OnceResponse<PromptResponse>,
    ) {
        val palette = mutableListOf<String>()
        prompt.predefinedValues
            ?.filter { it.matches(Regex("#[0-9a-fA-F]{6}")) }
            ?.forEach { color -> if (palette.none { it.equals(color, ignoreCase = true) }) palette.add(color) }
        if (palette.isEmpty()) {
            palette.addAll(
                listOf(
                    "#000000", "#7f7f7f", "#ffffff", "#e53935", "#fb8c00",
                    "#fdd835", "#43a047", "#1e88e5", "#8e24aa", "#d81b60",
                ),
            )
        }
        val initial = prompt.defaultValue?.takeIf { it.matches(Regex("#[0-9a-fA-F]{6}")) }
        if (initial != null) {
            palette.removeAll { it.equals(initial, ignoreCase = true) }
            palette.add(0, initial)
        }
        var selected = palette.first()
        val swatches = mutableListOf<Pair<View, String>>()
        val row = LinearLayout(activity).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER
            val pad = dp(16)
            setPadding(pad, pad, pad, pad / 2)
        }
        palette.forEach { color ->
            val swatch = View(activity).apply {
                val side = dp(36)
                layoutParams = LinearLayout.LayoutParams(side, side).apply {
                    val margin = dp(6)
                    setMargins(margin, margin, margin, margin)
                }
                contentDescription = color
                setOnClickListener {
                    selected = color
                    swatches.forEach { (view, c) -> drawSwatch(view, c, c == selected) }
                }
            }
            drawSwatch(swatch, color, color == selected)
            swatches.add(swatch to color)
            row.addView(swatch)
        }
        AlertDialog.Builder(activity)
            .setTitle(prompt.title)
            .setView(HorizontalScrollView(activity).apply { addView(row) })
            .setPositiveButton(android.R.string.ok) { _, _ -> settle.resolve { prompt.confirm(selected) } }
            .setNegativeButton(android.R.string.cancel) { _, _ -> settle.resolve(prompt::dismiss) }
            .setOnCancelListener { settle.resolve(prompt::dismiss) }
            .show()
    }

    private fun drawSwatch(view: View, color: String, selected: Boolean) {
        view.background = GradientDrawable().apply {
            shape = GradientDrawable.OVAL
            setColor(Color.parseColor(color))
            setStroke(dp(2), if (selected) CrowPalette.TEXT else Color.TRANSPARENT)
        }
    }

    private fun showDateTime(
        prompt: GeckoSession.PromptDelegate.DateTimePrompt,
        settle: OnceResponse<PromptResponse>,
    ) {
        when (prompt.type) {
            GeckoSession.PromptDelegate.DateTimePrompt.Type.DATE -> {
                val initial = PromptValues.datePart(
                    PromptValues.usableInitial(FormValuePolicy.Kind.DATE, prompt.defaultValue, prompt.minValue, prompt.maxValue),
                ) ?: PromptValues.datePart(PromptValues.today())!!
                val dialog = DatePickerDialog(
                    activity,
                    { _, year, month, day ->
                        settle.resolve { prompt.confirm(PromptValues.formatDate(year, month + 1, day)) }
                    },
                    initial.first, initial.second - 1, initial.third,
                )
                bindDateBounds(dialog.datePicker, prompt.minValue, prompt.maxValue)
                dialog.setOnCancelListener { settle.resolve(prompt::dismiss) }
                dialog.show()
            }
            GeckoSession.PromptDelegate.DateTimePrompt.Type.TIME ->
                openTimeStep(prompt, settle, PromptValues.timePart(prompt.defaultValue) ?: PromptValues.nowTimeParts())
            GeckoSession.PromptDelegate.DateTimePrompt.Type.MONTH -> showMonthPrompt(prompt, settle)
            GeckoSession.PromptDelegate.DateTimePrompt.Type.WEEK -> showWeekPrompt(prompt, settle)
            GeckoSession.PromptDelegate.DateTimePrompt.Type.DATETIME_LOCAL -> {
                val date = PromptValues.datePart(
                    PromptValues.usableInitial(FormValuePolicy.Kind.DATETIME, prompt.defaultValue, prompt.minValue, prompt.maxValue),
                ) ?: PromptValues.datePart(PromptValues.today())!!
                val time = PromptValues.timePart(prompt.defaultValue) ?: PromptValues.nowTimeParts()
                openDateStep(prompt, settle, date, time)
            }
            else -> settle.resolve(prompt::dismiss)
        }
    }

    private fun bindDateBounds(picker: android.widget.DatePicker, min: String?, max: String?) {
        PromptValues.datePart(min)?.let { (year, month, day) -> picker.minDate = calendarMillis(year, month, day) }
        PromptValues.datePart(max)?.let { (year, month, day) -> picker.maxDate = calendarMillis(year, month, day) }
    }

    private fun calendarMillis(year: Int, month: Int, day: Int): Long =
        Calendar.getInstance().apply { clear(); set(year, month - 1, day) }.timeInMillis

    private fun openDateStep(
        prompt: GeckoSession.PromptDelegate.DateTimePrompt,
        settle: OnceResponse<PromptResponse>,
        date: Triple<Int, Int, Int>,
        time: Pair<Int, Int>,
    ) {
        val dialog = DatePickerDialog(
            activity,
            { _, year, month, day -> openTimeStep(prompt, settle, time, PromptValues.formatDate(year, month + 1, day)) },
            date.first, date.second - 1, date.third,
        )
        bindDateBounds(dialog.datePicker, prompt.minValue, prompt.maxValue)
        dialog.setOnCancelListener { settle.resolve(prompt::dismiss) }
        dialog.show()
    }

    private fun openTimeStep(
        prompt: GeckoSession.PromptDelegate.DateTimePrompt,
        settle: OnceResponse<PromptResponse>,
        time: Pair<Int, Int>,
        date: String? = null,
    ) {
        var dialog: TimePickerDialog? = null
        dialog = TimePickerDialog(
            activity,
            { _, hour, minute ->
                val picked = PromptValues.formatTime(hour, minute)
                val value = date?.let { PromptValues.formatDateTime(it, picked) } ?: picked
                val kind = if (date == null) FormValuePolicy.Kind.TIME else FormValuePolicy.Kind.DATETIME
                if (FormValuePolicy.allowed(kind, value, prompt.minValue, prompt.maxValue)) {
                    settle.resolve { prompt.confirm(value) }
                } else {
                    dialog?.setOnCancelListener(null)
                    dialog?.dismiss()
                    toast(activity.getString(R.string.prompt_invalid_value))
                    if (date == null) openTimeStep(prompt, settle, hour to minute)
                    else openTimeStep(prompt, settle, hour to minute, date)
                }
            },
            time.first, time.second, true,
        )
        dialog.setOnCancelListener { settle.resolve(prompt::dismiss) }
        dialog.show()
    }

    private fun showMonthPrompt(
        prompt: GeckoSession.PromptDelegate.DateTimePrompt,
        settle: OnceResponse<PromptResponse>,
    ) {
        val fallback = PromptValues.datePart(PromptValues.today())!!
        val initial = PromptValues.monthPart(
            PromptValues.usableInitial(FormValuePolicy.Kind.MONTH, prompt.defaultValue, prompt.minValue, prompt.maxValue),
        ) ?: (fallback.first to fallback.second)
        val min = PromptValues.monthPart(prompt.minValue)
        val max = PromptValues.monthPart(prompt.maxValue)
        val year = NumberPicker(activity).apply {
            minValue = min?.first ?: 1
            maxValue = max?.first ?: 9999
            value = initial.first.coerceIn(minValue, maxValue)
            wrapSelectorWheel = false
        }
        val month = NumberPicker(activity).apply {
            minValue = 1
            maxValue = 12
            value = initial.second
            wrapSelectorWheel = false
        }
        val pad = dp(20)
        val box = LinearLayout(activity).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER
            setPadding(pad, pad / 2, pad, 0)
            addView(year, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT))
            addView(month, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        }
        val dialog = AlertDialog.Builder(activity)
            .setTitle(prompt.title)
            .setView(box)
            .setPositiveButton(android.R.string.ok, null)
            .setNegativeButton(android.R.string.cancel) { _, _ -> settle.resolve(prompt::dismiss) }
            .setOnCancelListener { settle.resolve(prompt::dismiss) }
            .create()
        dialog.setOnShowListener {
            dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener {
                val value = PromptValues.formatMonth(year.value, month.value)
                if (FormValuePolicy.allowed(FormValuePolicy.Kind.MONTH, value, prompt.minValue, prompt.maxValue)) {
                    dialog.dismiss()
                    settle.resolve { prompt.confirm(value) }
                } else {
                    toast(activity.getString(R.string.prompt_invalid_value))
                }
            }
        }
        dialog.show()
    }

    private fun showWeekPrompt(
        prompt: GeckoSession.PromptDelegate.DateTimePrompt,
        settle: OnceResponse<PromptResponse>,
    ) {
        val initial = PromptValues.weekPart(
            PromptValues.usableInitial(FormValuePolicy.Kind.WEEK, prompt.defaultValue, prompt.minValue, prompt.maxValue),
        ) ?: PromptValues.nowIsoWeek()
        val min = PromptValues.weekPart(prompt.minValue)
        val max = PromptValues.weekPart(prompt.maxValue)
        val year = NumberPicker(activity).apply {
            minValue = min?.first ?: 1
            maxValue = max?.first ?: 9999
            value = initial.first.coerceIn(minValue, maxValue)
            wrapSelectorWheel = false
        }
        val week = NumberPicker(activity).apply {
            minValue = 1
            maxValue = FormValuePolicy.weeksIn(year.value)
            value = initial.second.coerceIn(minValue, maxValue)
            wrapSelectorWheel = false
        }
        year.setOnValueChangedListener { _, _, new ->
            week.maxValue = FormValuePolicy.weeksIn(new)
            week.value = week.value.coerceIn(week.minValue, week.maxValue)
        }
        val pad = dp(20)
        val box = LinearLayout(activity).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER
            setPadding(pad, pad / 2, pad, 0)
            addView(year, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT))
            addView(week, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        }
        val dialog = AlertDialog.Builder(activity)
            .setTitle(prompt.title)
            .setView(box)
            .setPositiveButton(android.R.string.ok, null)
            .setNegativeButton(android.R.string.cancel) { _, _ -> settle.resolve(prompt::dismiss) }
            .setOnCancelListener { settle.resolve(prompt::dismiss) }
            .create()
        dialog.setOnShowListener {
            dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener {
                val value = PromptValues.formatWeek(year.value, week.value)
                if (FormValuePolicy.allowed(FormValuePolicy.Kind.WEEK, value, prompt.minValue, prompt.maxValue)) {
                    dialog.dismiss()
                    settle.resolve { prompt.confirm(value) }
                } else {
                    toast(activity.getString(R.string.prompt_invalid_value))
                }
            }
        }
        dialog.show()
    }

    private fun dp(value: Int): Int =
        (value * activity.resources.displayMetrics.density + 0.5f).toInt()

    private fun toast(message: String) {
        Toast.makeText(activity, message, Toast.LENGTH_SHORT).show()
    }
}

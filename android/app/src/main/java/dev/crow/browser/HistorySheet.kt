package dev.crow.browser

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Color
import android.text.Editable
import android.text.InputType
import android.text.TextUtils
import android.text.TextWatcher
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.TimeZone

/** History manager sheet: filter, day groups, open, select/delete and clear all. */
class HistorySheet(
    private val context: Context,
    private val overlay: CrowOverlayController,
    private val store: HistoryStore,
    private val faviconStore: FaviconStore,
    private val onOpen: (String) -> Unit,
    private val onChanged: () -> Unit,
) {
    private var query = ""
    private var selecting = false
    private val selected = HashSet<Long>()
    private var listColumn: LinearLayout? = null
    private var footerView: LinearLayout? = null
    private var subtitleView: TextView? = null
    private var active = false

    fun show() {
        active = true
        query = ""
        selecting = false
        selected.clear()
        overlay.showSheet(onDismiss = {
            clearRefs()
            if (active) {
                active = false
                onChanged()
            }
        }) { column ->
            column.addView(buildHeader())
            val search = EditText(context).apply {
                crowFieldStyle()
                hint = "Search history"
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 13.5f)
                inputType = InputType.TYPE_CLASS_TEXT
                isSingleLine = true
                importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
                background = roundedDrawable(CrowPalette.FIELD, CrowPalette.FIELD_BORDER, context.dpF(10))
                setPadding(context.dpInt(12), context.dpInt(9), context.dpInt(12), context.dpInt(9))
                addTextChangedListener(object : TextWatcher {
                    override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
                    override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
                    override fun afterTextChanged(s: Editable?) {
                        query = s?.toString().orEmpty()
                        renderList()
                    }
                })
            }
            column.addView(search, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                setMargins(context.dpInt(14), context.dpInt(2), context.dpInt(14), context.dpInt(8))
            })
            listColumn = LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(0, 0, 0, context.dpInt(4))
            }
            column.addView(listColumn, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
            footerView = LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                setPadding(context.dpInt(14), context.dpInt(6), context.dpInt(14), context.dpInt(10))
            }
            column.addView(footerView, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
            renderAll()
        }
    }

    private fun clearRefs() {
        listColumn = null
        footerView = null
        subtitleView = null
    }

    private fun dismissForAction() {
        active = false
        clearRefs()
        overlay.dismissSheet(notify = false)
    }

    private fun buildHeader(): View {
        val row = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(context.dpInt(18), context.dpInt(12), context.dpInt(6), context.dpInt(4))
        }
        val texts = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        texts.addView(crowText(context, "History", 15f, CrowPalette.TEXT, bold = true))
        subtitleView = crowText(context, "", 11.5f, CrowPalette.MUTED).apply {
            setPadding(0, context.dpInt(3), 0, 0)
        }
        texts.addView(subtitleView)
        row.addView(texts)
        row.addView(
            CrowIconButton(context, CrowIcon.CLOSE, "Close", sizeDp = 34, iconDp = 16) {
                overlay.dismissSheet(notify = true)
            }.apply { setIconTint(CrowPalette.MUTED) },
        )
        return row
    }

    private fun renderAll() {
        renderList()
        renderFooter()
    }

    private fun renderFooter() {
        val footer = footerView ?: return
        footer.removeAllViews()
        val left = if (selecting) "Cancel" else "Clear all"
        footer.addView(
            actionButton(left, if (selecting) CrowPalette.MUTED else CrowPalette.DANGER) {
                if (selecting) {
                    selecting = false
                    selected.clear()
                    renderAll()
                } else {
                    confirmClearAll()
                }
            },
        )
        footer.addView(View(context), LinearLayout.LayoutParams(0, 1, 1f))
        if (selecting) {
            footer.addView(
                actionButton("Delete selected (${selected.size})", CrowPalette.DANGER, enabled = selected.isNotEmpty()) {
                    if (selected.isEmpty()) return@actionButton
                    store.delete(selected.toSet())
                    selected.clear()
                    selecting = false
                    onChanged()
                    renderAll()
                },
            )
        } else {
            footer.addView(
                actionButton("Select", CrowPalette.TEXT) {
                    selecting = true
                    selected.clear()
                    renderAll()
                },
            )
        }
    }

    private fun actionButton(label: String, color: Int, enabled: Boolean = true, onClick: () -> Unit): TextView =
        crowText(context, label, 12.5f, if (enabled) color else CrowPalette.FAINT, bold = true).apply {
            setPadding(context.dpInt(10), context.dpInt(8), context.dpInt(10), context.dpInt(8))
            background = rippleOnly(context.dpF(8))
            alpha = if (enabled) 1f else 0.5f
            isEnabled = enabled
            if (enabled) setOnClickListener { onClick() }
        }

    private fun confirmClearAll() {
        overlay.showDialog(
            title = "Clear all history?",
            message = "This deletes all browsing history on this device. It cannot be undone.",
            buttons = listOf(
                CrowDialogButton("Delete all", CrowButtonStyle.DANGER) {
                    store.clear()
                    selecting = false
                    selected.clear()
                    onChanged()
                    renderAll()
                },
            ),
        )
    }

    private fun renderList() {
        val column = listColumn ?: return
        column.removeAllViews()
        val all = store.all()
        subtitleView?.text = "${all.size} ${if (all.size == 1) "page" else "pages"}"
        val entries = HistoryLog.search(all, query)
        if (entries.isEmpty()) {
            column.addView(
                crowText(
                    context,
                    if (query.isBlank()) "Pages you visit will appear here." else "No history matches your search.",
                    12.5f,
                    CrowPalette.FAINT,
                ).apply {
                    gravity = Gravity.CENTER
                    setPadding(context.dpInt(16), context.dpInt(26), context.dpInt(16), context.dpInt(26))
                },
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
            )
            return
        }
        val timeZone = TimeZone.getDefault()
        val now = System.currentTimeMillis()
        val buckets = LinkedHashMap<Int, MutableList<HistoryLog.Entry>>()
        entries.forEach { entry ->
            val bucket = HistoryLog.dayBucket(entry.visitedAtMs, now, timeZone)
            buckets.getOrPut(bucket) { mutableListOf() }.add(entry)
        }
        buckets.forEach { (bucket, list) ->
            column.addView(
                crowText(context, dayLabel(bucket, list.first().visitedAtMs), 10f, CrowPalette.FAINT, bold = true).apply {
                    letterSpacing = 0.1f
                    setPadding(context.dpInt(16), context.dpInt(12), context.dpInt(16), context.dpInt(4))
                },
            )
            list.forEach { entry -> column.addView(historyRow(entry)) }
        }
    }

    private fun dayLabel(bucket: Int, sampleMs: Long): String = when (bucket) {
        0 -> "Today"
        1 -> "Yesterday"
        else -> SimpleDateFormat("MMMM d, yyyy", Locale.getDefault()).format(Date(sampleMs))
    }.uppercase()

    private fun historyRow(entry: HistoryLog.Entry): View {
        val host = Urls.compactAddress(entry.url)
        val isSelected = entry.id in selected
        val row = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            minimumHeight = context.dpInt(54)
            setPadding(context.dpInt(12), context.dpInt(6), context.dpInt(12), context.dpInt(6))
            background = rippleDrawable(
                if (isSelected) alphaColor(CrowPalette.BLUE, 24) else Color.TRANSPARENT,
                Color.TRANSPARENT,
                context.dpF(10),
            )
            isClickable = true
            isFocusable = true
            setOnClickListener {
                if (selecting) {
                    if (isSelected) selected.remove(entry.id) else selected.add(entry.id)
                    renderAll()
                } else {
                    dismissForAction()
                    onOpen(entry.url)
                }
            }
            setOnLongClickListener {
                if (!selecting) selecting = true
                if (entry.id in selected) selected.remove(entry.id) else selected.add(entry.id)
                renderAll()
                true
            }
        }
        val favicon = CrowFaviconView(context)
        val cached = faviconStore.cached(entry.url)
        favicon.show(cached, Urls.hostOf(entry.url), entry.title)
        if (cached == null) {
            faviconStore.request(entry.url) { bitmap: Bitmap? ->
                if (favicon.isAttachedToWindow) favicon.show(bitmap, Urls.hostOf(entry.url), entry.title)
            }
        }
        row.addView(favicon, LinearLayout.LayoutParams(context.dpInt(22), context.dpInt(22)).apply {
            marginStart = context.dpInt(2)
            marginEnd = context.dpInt(12)
        })
        val texts = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        texts.addView(
            crowText(context, entry.query?.let { "“$it”" } ?: entry.title.ifBlank { host }, 13.5f, CrowPalette.TEXT).apply {
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
            },
        )
        val time = SimpleDateFormat("HH:mm", Locale.getDefault()).format(Date(entry.visitedAtMs))
        texts.addView(
            crowText(context, "$host  ·  $time", 10.5f, CrowPalette.FAINT).apply {
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
                setPadding(0, context.dpInt(3), 0, 0)
            },
        )
        row.addView(texts)
        if (selecting) {
            row.addView(
                CrowIconView(context, if (isSelected) CrowIcon.CHECK else CrowIcon.CLOSE, if (isSelected) CrowPalette.BLUE else CrowPalette.FAINT).apply {
                    alpha = if (isSelected) 1f else 0.55f
                },
                LinearLayout.LayoutParams(context.dpInt(18), context.dpInt(18)).apply {
                    marginStart = context.dpInt(8)
                },
            )
        }
        return row.apply {
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                setMargins(context.dpInt(6), 0, context.dpInt(6), 0)
            }
        }
    }
}

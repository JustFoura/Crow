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
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.TextView

/** Full bookmark manager: folders, search, listener rows, editor and delete. */
class BookmarksManager(
    private val context: Context,
    private val overlay: CrowOverlayController,
    private val store: BookmarksStore,
    private val faviconStore: FaviconStore,
    private val onOpen: (url: String, newTab: Boolean) -> Unit,
    private val onChanged: () -> Unit,
    private val onDismissed: () -> Unit,
) {
    private var selectedFolder: String? = null
    private var query: String = ""
    private var listColumn: LinearLayout? = null
    private var chipsRow: LinearLayout? = null
    private var subtitleView: TextView? = null
    private var active = false

    fun show(initialFolder: String? = null) {
        active = true
        selectedFolder = initialFolder
        query = ""
        overlay.showSheet(onDismiss = {
            clearRefs()
            if (active) {
                active = false
                onDismissed()
            }
        }) { column ->
            column.addView(buildHeader())
            val search = EditText(context).apply {
                crowFieldStyle()
                hint = "Search bookmarks"
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 13.5f)
                inputType = InputType.TYPE_CLASS_TEXT
                isSingleLine = true
                importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
                background = roundedDrawable(CrowPalette.FIELD, CrowPalette.FIELD_BORDER, context.dpF(10))
                setPadding(context.dpInt(12), context.dpInt(9), context.dpInt(12), context.dpInt(9))
                setText(query)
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

            val chipScroll = HorizontalScrollView(context).apply {
                isHorizontalScrollBarEnabled = false
                clipToPadding = false
            }
            chipsRow = LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                setPadding(context.dpInt(14), 0, context.dpInt(14), context.dpInt(6))
            }
            chipScroll.addView(chipsRow)
            column.addView(chipScroll, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))

            listColumn = LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(0, context.dpInt(2), 0, context.dpInt(8))
            }
            column.addView(listColumn, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
            renderChips()
            renderList()
        }
    }

    private fun clearRefs() {
        listColumn = null
        chipsRow = null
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
        texts.addView(crowText(context, "Bookmarks", 15f, CrowPalette.TEXT, bold = true))
        subtitleView = crowText(context, "", 11.5f, CrowPalette.MUTED).apply {
            setPadding(0, context.dpInt(3), 0, 0)
        }
        texts.addView(subtitleView)
        row.addView(texts)
        row.addView(
            CrowIconButton(context, CrowIcon.PLUS, "Add bookmark", sizeDp = 34, iconDp = 18) {
                showEditor(null)
            },
        )
        row.addView(
            CrowIconButton(context, CrowIcon.CLOSE, "Close", sizeDp = 34, iconDp = 16) {
                overlay.dismissSheet(notify = true)
            }.apply { setIconTint(CrowPalette.MUTED) },
        )
        return row
    }

    private fun renderChips() {
        val row = chipsRow ?: return
        row.removeAllViews()
        val all = store.all().size
        fun chip(label: String, folder: String?) {
            val selected = selectedFolder == folder
            row.addView(
                crowText(context, label, 12f, if (selected) CrowPalette.TEXT else CrowPalette.MUTED, bold = selected).apply {
                    setPadding(context.dpInt(12), context.dpInt(7), context.dpInt(12), context.dpInt(7))
                    background = if (selected) {
                        roundedDrawable(alphaColor(CrowPalette.TEXT, 22), CrowPalette.CARD_BORDER, context.dpF(14))
                    } else {
                        rippleDrawable(Color.TRANSPARENT, CrowPalette.CARD_BORDER, context.dpF(14))
                    }
                    crowPressable {
                        selectedFolder = folder
                        renderChips()
                        renderList()
                    }
                },
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                    marginEnd = context.dpInt(6)
                },
            )
        }
        chip("All · $all", null)
        val counts = store.all().groupingBy { BookmarksStore.normalizeFolder(it.folder) }.eachCount()
        val folders = store.folders()
        folders.forEach { folder ->
            chip("$folder · ${counts[folder] ?: 0}", folder)
        }
    }

    private fun renderList() {
        val column = listColumn ?: return
        column.removeAllViews()
        val all = store.all()
        val folders = store.folders()
        if (selectedFolder != null && selectedFolder !in folders) selectedFolder = null
        subtitleView?.text = "${all.size} ${if (all.size == 1) "bookmark" else "bookmarks"}"
        val results = store.search(query, selectedFolder)
        if (results.isEmpty()) {
            val message = when {
                query.isNotBlank() -> "No bookmarks match your search."
                selectedFolder != null -> "This folder is empty."
                else -> "Pages you bookmark will appear here."
            }
            column.addView(
                crowText(context, message, 12.5f, CrowPalette.FAINT).apply {
                    gravity = Gravity.CENTER
                    setPadding(context.dpInt(16), context.dpInt(26), context.dpInt(16), context.dpInt(26))
                },
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
            )
            return
        }
        results.forEach { bookmark -> column.addView(bookmarkRow(bookmark)) }
    }

    private fun bookmarkRow(bookmark: BookmarksStore.Bookmark): View {
        val host = Urls.compactAddress(bookmark.url)
        val row = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            minimumHeight = context.dpInt(54)
            setPadding(context.dpInt(12), context.dpInt(6), context.dpInt(4), context.dpInt(6))
            background = rippleDrawable(Color.TRANSPARENT, Color.TRANSPARENT, context.dpF(10))
            isClickable = true
            isFocusable = true
            setOnClickListener {
                dismissForAction()
                onOpen(bookmark.url, false)
            }
            setOnLongClickListener {
                dismissForAction()
                onOpen(bookmark.url, true)
                true
            }
        }
        val favicon = CrowFaviconView(context)
        val cached = faviconStore.cached(bookmark.url)
        favicon.show(cached, Urls.hostOf(bookmark.url), bookmark.title)
        if (cached == null) {
            faviconStore.request(bookmark.url) { bitmap: Bitmap? ->
                if (favicon.isAttachedToWindow) favicon.show(bitmap, Urls.hostOf(bookmark.url), bookmark.title)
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
            crowText(context, bookmark.title.ifBlank { host.ifBlank { bookmark.url } }, 13.5f, CrowPalette.TEXT).apply {
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
            },
        )
        val detail = if (bookmark.folder == BookmarksStore.DEFAULT_FOLDER) host else "$host  ·  ${bookmark.folder}"
        texts.addView(
            crowText(context, detail, 10.5f, CrowPalette.FAINT).apply {
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
                setPadding(0, context.dpInt(3), 0, 0)
            },
        )
        row.addView(texts)
        row.addView(
            CrowIconButton(context, CrowIcon.MORE, "Bookmark options", sizeDp = 36, iconDp = 18) {
                showRowActions(bookmark)
            }.apply { setIconTint(CrowPalette.MUTED) },
        )
        return row.apply {
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                setMargins(context.dpInt(6), 0, context.dpInt(6), 0)
            }
        }
    }

    private fun showRowActions(bookmark: BookmarksStore.Bookmark) {
        dismissForAction()
        overlay.showSheet(
            title = bookmark.title.ifBlank { Urls.compactAddress(bookmark.url) },
            subtitle = bookmark.url,
            onDismiss = { active = false; clearRefs() },
        ) { column ->
            column.addView(overlay.sheetRow("Open", CrowIcon.EXTERNAL) {
                dismissForAction()
                onOpen(bookmark.url, false)
            })
            column.addView(overlay.sheetRow("Open in new tab", CrowIcon.PLUS) {
                dismissForAction()
                onOpen(bookmark.url, true)
            })
            column.addView(overlay.sheetRow("Edit", CrowIcon.EDIT) {
                showEditor(bookmark)
            })
            column.addView(overlay.sheetDivider())
            column.addView(overlay.sheetRow("Delete", CrowIcon.TRASH, danger = true) {
                confirmDelete(bookmark)
            })
        }
    }

    private fun showEditor(existing: BookmarksStore.Bookmark?) {
        clearRefs()
        overlay.dismissSheet(notify = false)
        overlay.showDialog(
            title = if (existing == null) "Add bookmark" else "Edit bookmark",
            fields = listOf(
                CrowField(value = existing?.title.orEmpty(), hint = "Title", label = "Title"),
                CrowField(
                    value = existing?.url.orEmpty(),
                    hint = "https://example.com",
                    label = "Address",
                    inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI,
                    allowEmpty = false,
                ),
                CrowField(value = existing?.folder.orEmpty(), hint = BookmarksStore.DEFAULT_FOLDER, label = "Folder"),
            ),
            buttons = listOf(
                CrowDialogButton(if (existing == null) "Add" else "Save", CrowButtonStyle.PRIMARY) { values ->
                    val title = values[0].trim()
                    val url = values[1].trim()
                    val folder = BookmarksStore.normalizeFolder(values[2])
                    if (existing == null) store.add(url, title, folder) else store.update(existing.id, title, folder)
                    onChanged()
                    show(selectedFolder)
                },
            ),
            validate = { values ->
                val url = values[1].trim()
                if (!url.startsWith("https://", true) && !url.startsWith("http://", true)) {
                    "Enter an address that starts with https:// or http://."
                } else {
                    null
                }
            },
            onCancel = {
                active = false
                onDismissed()
            },
        )
    }

    private fun confirmDelete(bookmark: BookmarksStore.Bookmark) {
        clearRefs()
        overlay.dismissSheet(notify = false)
        overlay.showDialog(
            title = "Delete bookmark?",
            message = bookmark.title.ifBlank { bookmark.url },
            buttons = listOf(
                CrowDialogButton("Delete", CrowButtonStyle.DANGER) {
                    store.remove(bookmark.id)
                    onChanged()
                    show(selectedFolder)
                },
            ),
            onCancel = {
                active = false
                onDismissed()
            },
        )
    }
}

/** Desktop's bookmarks bar: the default folder's bookmarks in a compact strip. */
class BookmarksBarView(
    context: Context,
    private val faviconStore: FaviconStore,
    private val onOpen: (url: String) -> Unit,
    private val onShowAll: () -> Unit,
) : FrameLayout(context) {
    private val row = LinearLayout(context).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        setPadding(context.dpInt(6), context.dpInt(3), context.dpInt(6), context.dpInt(3))
    }

    init {
        val scroll = HorizontalScrollView(context).apply {
            isHorizontalScrollBarEnabled = false
            clipToPadding = false
            addView(row, ViewGroup.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        }
        addView(scroll, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        setBackgroundColor(CrowPalette.PANEL)
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        setMeasuredDimension(MeasureSpec.getSize(widthMeasureSpec), context.dpInt(38))
    }

    fun refresh(store: BookmarksStore): Boolean {
        row.removeAllViews()
        val items = store.all().filter { BookmarksStore.normalizeFolder(it.folder) == BookmarksStore.DEFAULT_FOLDER }
        items.forEach { bookmark ->
            val favicon = CrowFaviconView(context)
            val cached = faviconStore.cached(bookmark.url)
            favicon.show(cached, Urls.hostOf(bookmark.url), bookmark.title)
            if (cached == null) {
                faviconStore.request(bookmark.url) { bitmap: Bitmap? ->
                    if (favicon.isAttachedToWindow) favicon.show(bitmap, Urls.hostOf(bookmark.url), bookmark.title)
                }
            }
            val chip = LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                setPadding(context.dpInt(7), context.dpInt(4), context.dpInt(9), context.dpInt(4))
                background = rippleOnly(context.dpF(8))
                isClickable = true
                isFocusable = true
                contentDescription = bookmark.title.ifBlank { bookmark.url }
                setOnClickListener { onOpen(bookmark.url) }
                setOnLongClickListener {
                    onShowAll()
                    true
                }
            }
            chip.addView(favicon, LinearLayout.LayoutParams(context.dpInt(16), context.dpInt(16)).apply {
                marginEnd = context.dpInt(6)
            })
            chip.addView(
                crowText(context, bookmark.title.ifBlank { Urls.compactAddress(bookmark.url) }, 12f, CrowPalette.TEXT).apply {
                    maxLines = 1
                    ellipsize = TextUtils.TruncateAt.END
                    maxWidth = context.dpInt(130)
                },
            )
            row.addView(chip, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                marginEnd = context.dpInt(2)
            })
        }
        row.addView(
            CrowIconButton(context, CrowIcon.MORE, "All bookmarks", sizeDp = 30, iconDp = 16) { onShowAll() }.apply {
                setIconTint(CrowPalette.MUTED)
            },
            LinearLayout.LayoutParams(context.dpInt(32), context.dpInt(32)),
        )
        return items.isNotEmpty()
    }
}

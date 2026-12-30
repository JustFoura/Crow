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
import android.view.animation.DecelerateInterpolator
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView

data class SidebarTab(
    val id: Long,
    val title: String,
    val url: String,
    val isPrivate: Boolean,
    val isHome: Boolean,
    val isSettings: Boolean,
    val pinned: Boolean = false,
    val folderId: Long? = null,
)

interface SidebarListener {
    fun sidebarSelectTab(id: Long)
    fun sidebarCloseTab(id: Long)
    fun sidebarHoldClearTab(id: Long)
    fun sidebarTabActions(id: Long)
    fun sidebarNewTab()
    fun sidebarNewPrivateTab()
    fun sidebarOpenBookmarks()
    fun sidebarOpenHistory()
    fun sidebarOpenDownloads()
    fun sidebarOpenSettings()
    fun sidebarToggleFolder(id: Long)
    fun sidebarClosed()
}

/**
 * Desktop-style vertical sidebar adapted to a slide-in drawer: tab search,
 * pinned tabs, folders, regular and private tab sections, each tab with the
 * hold-to-clear close control, then bookmarks, history, downloads and settings.
 */
class SidebarView(
    context: Context,
    private val faviconStore: FaviconStore,
    private val listener: SidebarListener,
) : FrameLayout(context) {

    private val scrim: View
    private val drawer: LinearLayout
    private val tabsColumn: LinearLayout
    private val searchInput: EditText
    private val closeButton: CrowIconButton
    private var tabs: List<SidebarTab> = emptyList()
    private var folders: List<TabFolder> = emptyList()
    private var activeId: Long? = null
    private var side: SidebarSide = SidebarSide.RIGHT
    private var compact = false
    private var open = false
    private var docked = false

    val isOpen: Boolean get() = open

    init {
        visibility = View.GONE
        scrim = View(context).apply {
            setBackgroundColor(if (CrowPalette.isLight) 0x3C000000 else 0x66000000)
            alpha = 0f
            setOnClickListener { close() }
        }
        addView(scrim, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))

        drawer = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            background = roundedDrawable(CrowPalette.MODAL_SURFACE, CrowPalette.MODAL_BORDER, context.dpF(16))
            elevation = context.dpF(14)
            clipToOutline = true
        }

        // Header: mark, title, new tab and close.
        val header = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(context.dpInt(14), context.dpInt(10), context.dpInt(6), context.dpInt(6))
        }
        header.addView(crowLogoView(context, 22))
        header.addView(
            crowText(context, "Crow", 16f, CrowPalette.TEXT, bold = true).apply {
                setPadding(context.dpInt(9), 0, 0, 0)
            },
            LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f),
        )
        header.addView(
            CrowIconButton(context, CrowIcon.PLUS, "New tab", sizeDp = 36, iconDp = 18) {
                listener.sidebarNewTab()
            },
        )
        closeButton = CrowIconButton(context, CrowIcon.CLOSE, "Close sidebar", sizeDp = 36, iconDp = 16) {
            close()
        }.apply { setIconTint(CrowPalette.MUTED) }
        header.addView(closeButton)
        drawer.addView(header)

        // Tab search field.
        searchInput = EditText(context).apply {
            crowFieldStyle()
            hint = "Search tabs"
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            inputType = InputType.TYPE_CLASS_TEXT
            isSingleLine = true
            importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
            background = roundedDrawable(CrowPalette.FIELD, CrowPalette.FIELD_BORDER, context.dpF(9))
            setPadding(context.dpInt(11), context.dpInt(8), context.dpInt(11), context.dpInt(8))
            addTextChangedListener(object : TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
                override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
                override fun afterTextChanged(s: Editable?) = rebuildTabs()
            })
        }
        drawer.addView(searchInput, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
            setMargins(context.dpInt(12), context.dpInt(2), context.dpInt(12), context.dpInt(8))
        })

        // Scrollable tab list.
        val scroll = ScrollView(context).apply {
            isVerticalScrollBarEnabled = false
            clipToPadding = false
            overScrollMode = View.OVER_SCROLL_IF_CONTENT_SCROLLS
        }
        tabsColumn = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(0, 0, 0, context.dpInt(8))
        }
        scroll.addView(tabsColumn, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        drawer.addView(scroll, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))

        // Footer: library and settings destinations.
        drawer.addView(
            View(context).apply { setBackgroundColor(CrowPalette.CARD_BORDER) },
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 1),
        )
        val footer = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(context.dpInt(6), context.dpInt(5), context.dpInt(6), context.dpInt(6))
        }
        footer.addView(footerButton(CrowIcon.BOOKMARK, "Bookmarks") { listener.sidebarOpenBookmarks() })
        footer.addView(footerButton(CrowIcon.CLOCK, "History") { listener.sidebarOpenHistory() })
        footer.addView(footerButton(CrowIcon.DOWNLOAD, "Downloads") { listener.sidebarOpenDownloads() })
        footer.addView(footerButton(CrowIcon.SETTINGS, "Settings") { listener.sidebarOpenSettings() })
        drawer.addView(footer, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))

        addView(drawer)
        applySide()
    }

    private fun footerButton(icon: CrowIcon, label: String, onClick: () -> Unit): View {
        val column = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            setPadding(0, context.dpInt(8), 0, context.dpInt(6))
            background = rippleOnly(context.dpF(12))
            isClickable = true
            isFocusable = true
            contentDescription = label
            setOnClickListener { onClick() }
        }
        column.addView(
            CrowIconView(context, icon, CrowPalette.MUTED),
            LinearLayout.LayoutParams(context.dpInt(20), context.dpInt(20)),
        )
        column.addView(
            crowText(context, label, 9.5f, CrowPalette.MUTED).apply {
                setPadding(0, context.dpInt(4), 0, 0)
                gravity = Gravity.CENTER
            },
        )
        return column.apply {
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
    }

    fun refresh(
        tabs: List<SidebarTab>,
        folders: List<TabFolder>,
        activeId: Long?,
        side: SidebarSide,
        compact: Boolean = false,
        docked: Boolean = false,
    ) {
        this.tabs = tabs
        this.folders = folders
        this.activeId = activeId
        val changedSide = this.side != side
        val changedCompact = this.compact != compact
        val changedDocked = this.docked != docked
        this.side = side
        this.compact = compact
        this.docked = docked
        if (changedDocked) {
            applyDockedState()
        } else if (changedSide) {
            applySide()
        }
        if (open || docked || changedCompact || changedDocked) rebuildTabs()
    }

    /** Switches between the slide-in drawer and the docked panel without animation. */
    fun setDocked(value: Boolean) {
        if (docked == value) return
        docked = value
        applyDockedState()
    }

    private fun applyDockedState() {
        drawer.animate().cancel()
        scrim.animate().cancel()
        if (docked) {
            open = false
            visibility = View.VISIBLE
            scrim.visibility = View.GONE
            scrim.alpha = 0f
            drawer.translationX = 0f
            closeButton.visibility = View.GONE
            applySide()
            rebuildTabs()
        } else {
            open = false
            visibility = View.GONE
            scrim.visibility = View.VISIBLE
            scrim.alpha = 0f
            drawer.translationX = 0f
            closeButton.visibility = View.VISIBLE
            if (searchInput.text?.isNotEmpty() == true) searchInput.setText("")
            applySide()
        }
    }

    fun toggle() {
        if (open) close() else show()
    }

    fun show() {
        if (open || docked) return
        open = true
        applySide()
        rebuildTabs()
        visibility = View.VISIBLE
        scrim.animate().alpha(1f).setDuration(180).start()
        val offset = drawer.width.takeIf { it > 0 }?.toFloat() ?: context.dpF(320)
        drawer.translationX = if (side == SidebarSide.LEFT) -offset else offset
        drawer.animate().translationX(0f).setDuration(210).setInterpolator(DecelerateInterpolator()).start()
    }

    fun close() {
        if (!open || docked) return
        open = false
        val offset = drawer.width.takeIf { it > 0 }?.toFloat() ?: context.dpF(320)
        drawer.animate()
            .translationX(if (side == SidebarSide.LEFT) -offset else offset)
            .setDuration(160)
            .withEndAction {
                visibility = View.GONE
                searchInput.setText("")
            }
            .start()
        scrim.animate().alpha(0f).setDuration(150).start()
        listener.sidebarClosed()
    }

    private fun applySide() {
        val parentWidth = (parent as? View)?.width?.takeIf { it > 0 }
            ?: resources.displayMetrics.widthPixels
        val width = if (docked) {
            context.dpInt(TabletLayoutPolicy.dockedSidebarWidthDp(resources.configuration.screenWidthDp))
        } else {
            minOf(context.dpInt(320), (parentWidth * 0.86f).toInt().coerceAtLeast(context.dpInt(240)))
        }
        val margin = context.dpInt(DRAWER_MARGIN_DP)
        val params = (drawer.layoutParams as? LayoutParams) ?: LayoutParams(width, LayoutParams.MATCH_PARENT)
        params.width = width
        params.height = LayoutParams.MATCH_PARENT
        params.gravity = if (side == SidebarSide.LEFT) Gravity.START else Gravity.END
        params.setMargins(margin, margin, margin, margin)
        drawer.layoutParams = params
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        applySide()
    }

    private fun rebuildTabs() {
        tabsColumn.removeAllViews()
        val query = searchInput.text?.toString()?.trim().orEmpty()
        if (query.isNotEmpty()) {
            val matches = tabs.filter { tab ->
                val host = Urls.compactAddress(tab.url)
                tab.title.contains(query, true) || host.contains(query, true) ||
                    tab.url.contains(query, true)
            }
            if (matches.isEmpty()) {
                tabsColumn.addView(
                    crowText(context, "No matching tabs", 12.5f, CrowPalette.FAINT).apply {
                        gravity = Gravity.CENTER
                        setPadding(0, context.dpInt(26), 0, context.dpInt(20))
                    },
                )
            } else {
                matches.forEach { tabsColumn.addView(tabRow(it, indent = false)) }
            }
            return
        }

        val regular = tabs.filter { !it.isPrivate }
        val privateTabs = tabs.filter { it.isPrivate }
        val pinned = regular.filter { it.pinned }
        val folderIds = folders.map { it.id }.toSet()
        val inFolders = regular.filter { !it.pinned && it.folderId != null && it.folderId in folderIds }
        val loose = regular.filter { !it.pinned && (it.folderId == null || it.folderId !in folderIds) }

        if (pinned.isNotEmpty()) {
            tabsColumn.addView(sectionLabel("Pinned"))
            pinned.forEach { tabsColumn.addView(tabRow(it, indent = false)) }
        }
        folders.forEach { folder ->
            val members = inFolders.filter { it.folderId == folder.id }
            if (members.isEmpty()) return@forEach
            val header = LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                setPadding(context.dpInt(12), context.dpInt(8), context.dpInt(12), context.dpInt(6))
                background = rippleOnly(context.dpF(8))
                isClickable = true
                isFocusable = true
                setOnClickListener { listener.sidebarToggleFolder(folder.id) }
            }
            header.addView(
                CrowIconView(context, if (folder.collapsed) CrowIcon.CHEVRON_RIGHT else CrowIcon.CHEVRON_DOWN, CrowPalette.FAINT),
                LinearLayout.LayoutParams(context.dpInt(14), context.dpInt(14)).apply {
                    marginEnd = context.dpInt(6)
                },
            )
            header.addView(
                crowText(context, folder.name, 11.5f, CrowPalette.MUTED, bold = true).apply {
                    maxLines = 1
                    ellipsize = TextUtils.TruncateAt.END
                },
                LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f),
            )
            header.addView(crowText(context, members.size.toString(), 10.5f, CrowPalette.FAINT))
            tabsColumn.addView(header)
            if (!folder.collapsed) members.forEach { tabsColumn.addView(tabRow(it, indent = true)) }
        }

        tabsColumn.addView(sectionLabel("Tabs · ${regular.size}"))
        if (regular.isEmpty()) {
            tabsColumn.addView(
                crowText(context, "No tabs open", 12f, CrowPalette.FAINT).apply {
                    setPadding(context.dpInt(16), context.dpInt(6), context.dpInt(16), context.dpInt(12))
                },
            )
        }
        loose.forEach { tabsColumn.addView(tabRow(it, indent = false)) }

        if (privateTabs.isNotEmpty()) {
            tabsColumn.addView(sectionLabel("Private"))
            privateTabs.forEach { tabsColumn.addView(tabRow(it, indent = false)) }
        }
        tabsColumn.addView(newPrivateRow())
    }

    private fun sectionLabel(text: String): View =
        crowText(context, text.uppercase(), 10f, CrowPalette.FAINT, bold = true).apply {
            letterSpacing = 0.1f
            setPadding(context.dpInt(14), context.dpInt(14), context.dpInt(14), context.dpInt(5))
        }

    private fun newPrivateRow(): View {
        val row = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            minimumHeight = context.dpInt(44)
            setPadding(context.dpInt(12), context.dpInt(4), context.dpInt(12), context.dpInt(4))
            background = rippleDrawable(0, 0, context.dpF(10))
            isClickable = true
            isFocusable = true
            setOnClickListener { listener.sidebarNewPrivateTab() }
        }
        row.addView(
            CrowIconView(context, CrowIcon.SHIELD, CrowPalette.BLUE),
            LinearLayout.LayoutParams(context.dpInt(20), context.dpInt(20)).apply {
                marginStart = context.dpInt(4)
                marginEnd = context.dpInt(12)
            },
        )
        row.addView(
            crowText(context, "New private tab", 13f, CrowPalette.TEXT),
            LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f),
        )
        return row
    }

    private fun tabRow(tab: SidebarTab, indent: Boolean): View {
        val active = tab.id == activeId
        val host = Urls.compactAddress(tab.url)
        val subtitle = when {
            tab.isSettings -> "Settings"
            tab.isHome -> if (tab.isPrivate) "Private tab" else "New tab"
            host.isNotBlank() -> host
            else -> tab.url
        }
        val row = FrameLayout(context).apply {
            background = rippleDrawable(
                if (active) alphaColor(CrowPalette.BLUE, 26) else Color.TRANSPARENT,
                Color.TRANSPARENT,
                context.dpF(11),
            )
            isClickable = true
            isFocusable = true
            setOnClickListener { listener.sidebarSelectTab(tab.id) }
            setOnLongClickListener {
                listener.sidebarTabActions(tab.id)
                true
            }
        }
        if (active) {
            row.addView(
                View(context).apply { setBackgroundColor(CrowPalette.BLUE) },
                LayoutParams(context.dpInt(3), context.dpInt(22), Gravity.START or Gravity.CENTER_VERTICAL).apply {
                    marginStart = context.dpInt(3)
                },
            )
        }
        val line = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(
                context.dpInt(if (indent) 26 else 12),
                context.dpInt(if (compact) 3 else 5),
                context.dpInt(if (compact) 38 else 42),
                context.dpInt(if (compact) 3 else 5),
            )
        }
        if (tab.isPrivate) {
            line.addView(
                CrowIconView(context, CrowIcon.SHIELD, if (active) CrowPalette.BLUE else CrowPalette.MUTED),
                LinearLayout.LayoutParams(context.dpInt(20), context.dpInt(20)).apply {
                    marginEnd = context.dpInt(10)
                },
            )
        } else {
            val favicon = CrowFaviconView(context)
            applyFavicon(favicon, tab.url, tab.title)
            line.addView(favicon, LinearLayout.LayoutParams(context.dpInt(20), context.dpInt(20)).apply {
                marginEnd = context.dpInt(10)
            })
        }
        val texts = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
                texts.addView(crowText(context, tab.title.ifBlank { subtitle.ifBlank { "New tab" } }, if (compact) 12.5f else 13f, CrowPalette.TEXT, bold = active).apply {
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
            },
        )
        if (!compact) {
            texts.addView(
                crowText(context, subtitle, 10.5f, CrowPalette.FAINT).apply {
                    maxLines = 1
                    ellipsize = TextUtils.TruncateAt.END
                    setPadding(0, context.dpInt(3), 0, 0)
                },
            )
        }
        line.addView(texts, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        row.addView(line, LayoutParams(LayoutParams.MATCH_PARENT, context.dpInt(if (compact) 38 else 50)))
        val close = CrowHoldCloseButton(
            context = context,
            onClose = { listener.sidebarCloseTab(tab.id) },
            onHoldClear = { listener.sidebarHoldClearTab(tab.id) },
        ).apply {
            contentDescription = "Close tab"
            background = rippleOnly(context.dpF(18))
        }
        val closeSize = context.dpInt(if (compact) 30 else 34)
        row.addView(close, LayoutParams(closeSize, closeSize, Gravity.END or Gravity.CENTER_VERTICAL).apply {
            marginEnd = context.dpInt(5)
        })
        return row.apply {
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                setMargins(context.dpInt(6), 0, context.dpInt(6), context.dpInt(2))
            }
        }
    }

    private fun applyFavicon(view: CrowFaviconView, url: String, title: String) {
        val host = Urls.hostOf(url)
        val cached = faviconStore.cached(url)
        view.show(cached, host, title)
        if (cached == null) {
            faviconStore.request(url) { bitmap: Bitmap? ->
                if (view.isAttachedToWindow) view.show(bitmap, host, title)
            }
        }
    }

    companion object {
        /** Gap between the drawer panel and the screen edge in both drawer and docked modes. */
        const val DRAWER_MARGIN_DP = 8
    }
}

package dev.crow.browser

import android.content.Context
import android.graphics.Bitmap
import android.text.InputType
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView

/** A site shortcut on the home page, from history or bookmarks. */
data class HomeTile(
    val url: String,
    val title: String,
    val historyIds: Set<Long> = emptySet(),
    val bookmarkId: Long? = null,
)

interface HomeHost {
    fun homeOpen(input: String)
    fun homePickEngine()
    fun homeOpenTile(tile: HomeTile)
    fun homeTileActions(tile: HomeTile)
    fun homeOpenBookmarks()
    fun homeHistoryStore(): HistoryStore
    fun homeBookmarksStore(): BookmarksStore
    fun homeFaviconStore(): FaviconStore
    fun homeEngineChoice(): EngineChoice
    fun homeEngineLabel(): String
}

/**
 * The new-tab page: Crow mark, a centered search pill with the active engine
 * badge and Go, then recent and bookmarked shortcuts. Private tabs show only
 * the private notice instead of shared history and bookmarks.
 */
class HomePage(
    context: Context,
    val isPrivate: Boolean,
    private val host: HomeHost,
) : FrameLayout(context) {

    private val engineBadge = CrowEngineBadge(context)
    private val engineLink: TextView
    private val searchInput: EditText
    private val content: LinearLayout
    private val recentContainer = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
    private val bookmarksContainer = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }

    init {
        setBackgroundColor(CrowPalette.PANEL)
        contentDescription = context.getString(R.string.new_tab_title)

        val scroll = ScrollView(context).apply {
            isVerticalScrollBarEnabled = false
            clipToPadding = false
            overScrollMode = View.OVER_SCROLL_IF_CONTENT_SCROLLS
        }
        content = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            setPadding(context.dpInt(16), context.dpInt(34), context.dpInt(16), context.dpInt(32))
        }
        scroll.addView(content, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        addView(scroll, LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))

        // Hero: Crow mark and a quiet tagline.
        content.addView(crowLogoView(context, 46).apply {
            layoutParams = LinearLayout.LayoutParams(context.dpInt(46), context.dpInt(46))
        })
        content.addView(
            crowText(context, "Crow", 25f, CrowPalette.TEXT, bold = true).apply {
                setPadding(0, context.dpInt(10), 0, 0)
                gravity = Gravity.CENTER
            },
        )
        content.addView(
            crowText(context, "A quiet browser, private by default.", 12.5f, CrowPalette.MUTED).apply {
                setPadding(0, context.dpInt(6), 0, 0)
                gravity = Gravity.CENTER
            },
        )

        // Search pill: engine badge, field, Go.
        val pill = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            minimumHeight = context.dpInt(54)
            setPadding(context.dpInt(6), context.dpInt(6), context.dpInt(6), context.dpInt(6))
            background = roundedDrawable(CrowPalette.FIELD, CrowPalette.FIELD_BORDER, context.dpF(16))
        }
        engineBadge.apply {
            background = rippleOnly(context.dpF(14))
            contentDescription = "Search engine"
            isClickable = true
            setOnClickListener { host.homePickEngine() }
        }
        pill.addView(engineBadge, LinearLayout.LayoutParams(context.dpInt(34), context.dpInt(34)).apply {
            marginEnd = context.dpInt(4)
        })
        searchInput = EditText(context).apply {
            crowFieldStyle()
            hint = context.getString(R.string.search_address_hint)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14.5f)
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_WEB_EDIT_TEXT
            imeOptions = EditorInfo.IME_ACTION_GO
            importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
            setOnEditorActionListener { _, actionId, _ ->
                if (actionId == EditorInfo.IME_ACTION_GO || actionId == EditorInfo.IME_ACTION_DONE) {
                    submit()
                    true
                } else {
                    false
                }
            }
        }
        pill.addView(searchInput, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        val go = FrameLayout(context).apply {
            background = rippleDrawable(CrowPalette.ACCENT, android.graphics.Color.TRANSPARENT, context.dpF(19), alphaColor(CrowPalette.ON_ACCENT, 45))
            contentDescription = "Go"
            isClickable = true
            isFocusable = true
            addView(
                CrowIconView(context, CrowIcon.CHEVRON_RIGHT, CrowPalette.ON_ACCENT),
                LayoutParams(context.dpInt(22), context.dpInt(22), Gravity.CENTER),
            )
            setOnClickListener { submit() }
        }
        pill.addView(go, LinearLayout.LayoutParams(context.dpInt(38), context.dpInt(38)))
        content.addView(pill, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
            topMargin = context.dpInt(24)
        })

        engineLink = crowText(context, "", 11.5f, CrowPalette.MUTED).apply {
            gravity = Gravity.CENTER
            setPadding(context.dpInt(10), context.dpInt(9), context.dpInt(10), context.dpInt(9))
            background = rippleOnly(context.dpF(9))
            crowPressable { host.homePickEngine() }
        }
        content.addView(engineLink, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
            topMargin = context.dpInt(8)
        })

        if (isPrivate) {
            content.addView(buildPrivateNotice(), LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                topMargin = context.dpInt(26)
            })
        } else {
            content.addView(
                buildSection(getString(R.string.widget_recent), null, recentContainer),
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                    topMargin = context.dpInt(26)
                },
            )
            content.addView(
                buildSection(getString(R.string.widget_bookmarks), actionLink("See all") { host.homeOpenBookmarks() }, bookmarksContainer),
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                    topMargin = context.dpInt(12)
                },
            )
        }
        refresh()
    }

    private fun getString(resource: Int): String = context.getString(resource)

    private fun submit() {
        val value = searchInput.text.toString().trim()
        if (value.isEmpty()) return
        searchInput.setText("")
        host.homeOpen(value)
    }

    /** Re-reads the engine choice, recent history and bookmarks. */
    fun refresh() {
        val choice = host.homeEngineChoice()
        val label = host.homeEngineLabel()
        engineBadge.setChoice(choice, label)
        engineLink.text = "Search with $label"
        if (isPrivate) return
        renderRecent()
        renderBookmarks()
    }

    fun focusSearch() {
        searchInput.requestFocus()
    }

    private fun renderRecent() {
        recentContainer.removeAllViews()
        val seen = HashSet<String>()
        val entries = host.homeHistoryStore().all()
        val tiles = ArrayList<HomeTile>()
        for (entry in entries) {
            if (!entry.url.startsWith("http", true)) continue
            if (!seen.add(entry.url)) continue
            val ids = entries.filter { it.url == entry.url }.map { it.id }.toSet()
            tiles.add(HomeTile(entry.url, entry.title, historyIds = ids))
            if (tiles.size >= 8) break
        }
        renderTiles(recentContainer, tiles, getString(R.string.home_empty_recent))
    }

    private fun renderBookmarks() {
        bookmarksContainer.removeAllViews()
        val bookmarks = host.homeBookmarksStore().all().take(8)
        val tiles = bookmarks.map { HomeTile(it.url, it.title, bookmarkId = it.id) }
        renderTiles(bookmarksContainer, tiles, getString(R.string.home_empty_bookmarks))
    }

    private fun renderTiles(container: LinearLayout, tiles: List<HomeTile>, emptyText: String) {
        container.removeAllViews()
        if (tiles.isEmpty()) {
            container.addView(
                crowText(context, emptyText, 12f, CrowPalette.FAINT).apply {
                    gravity = Gravity.CENTER
                    setPadding(0, context.dpInt(14), 0, context.dpInt(12))
                },
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
            )
            return
        }
        val columns = 4
        tiles.chunked(columns).forEach { rowTiles ->
            val row = LinearLayout(context).apply { orientation = LinearLayout.HORIZONTAL }
            rowTiles.forEach { tile ->
                row.addView(tileView(tile), LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            }
            repeat(columns - rowTiles.size) {
                row.addView(View(context), LinearLayout.LayoutParams(0, 0, 1f))
            }
            container.addView(row, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        }
    }

    private fun tileView(tile: HomeTile): View {
        val favicon = CrowFaviconView(context)
        val siteHost = Urls.hostOf(tile.url) ?: Urls.compactAddress(tile.url)
        fun applyIcon(bitmap: Bitmap?) {
            favicon.show(bitmap, siteHost, tile.title)
        }
        val cached = host.homeFaviconStore().cached(tile.url)
        applyIcon(cached)
        if (cached == null) {
            host.homeFaviconStore().request(tile.url) { bitmap ->
                if (favicon.isAttachedToWindow) applyIcon(bitmap)
            }
        }
        val frame = FrameLayout(context).apply {
            background = roundedDrawable(CrowPalette.FIELD, CrowPalette.FIELD_BORDER, context.dpF(11))
            addView(favicon, LayoutParams(context.dpInt(24), context.dpInt(24), Gravity.CENTER))
        }
        val tileView = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            setPadding(context.dpInt(4), context.dpInt(8), context.dpInt(4), context.dpInt(8))
            background = rippleOnly(context.dpF(12))
            isClickable = true
            isFocusable = true
            setOnClickListener { host.homeOpenTile(tile) }
            setOnLongClickListener {
                host.homeTileActions(tile)
                true
            }
        }
        tileView.addView(frame, LinearLayout.LayoutParams(context.dpInt(42), context.dpInt(42)))
        tileView.addView(
            crowText(context, siteHost, 10.5f, CrowPalette.MUTED).apply {
                gravity = Gravity.CENTER
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
            },
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                topMargin = context.dpInt(6)
            },
        )
        return tileView
    }

    private fun buildSection(title: String, action: TextView?, body: View): View {
        val card = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            background = roundedDrawable(CrowPalette.CARD, CrowPalette.CARD_BORDER, context.dpF(16))
            setPadding(context.dpInt(12), context.dpInt(12), context.dpInt(12), context.dpInt(10))
        }
        val header = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(context.dpInt(4), 0, context.dpInt(2), context.dpInt(4))
        }
        header.addView(
            crowText(context, title.uppercase(), 10.5f, CrowPalette.FAINT, bold = true).apply {
                letterSpacing = 0.1f
            },
            LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f),
        )
        if (action != null) header.addView(action)
        card.addView(header, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        card.addView(body, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        return card
    }

    private fun actionLink(label: String, onClick: () -> Unit): TextView =
        crowText(context, label, 11.5f, CrowPalette.MUTED).apply {
            setPadding(context.dpInt(8), context.dpInt(5), context.dpInt(6), context.dpInt(5))
            background = rippleOnly(context.dpF(8))
            crowPressable(onClick)
        }

    private fun buildPrivateNotice(): View {
        val card = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.TOP
            background = roundedDrawable(CrowPalette.CARD, CrowPalette.CARD_BORDER, context.dpF(16))
            setPadding(context.dpInt(16), context.dpInt(16), context.dpInt(16), context.dpInt(16))
        }
        card.addView(
            CrowIconView(context, CrowIcon.SHIELD, CrowPalette.BLUE),
            LinearLayout.LayoutParams(context.dpInt(22), context.dpInt(22)).apply {
                topMargin = context.dpInt(1)
                marginEnd = context.dpInt(12)
            },
        )
        val texts = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
        texts.addView(crowText(context, "Private tab", 14.5f, CrowPalette.TEXT, bold = true))
        texts.addView(
            crowText(
                context,
                "Pages you open here are not saved to history. Site data is cleared when you close the tab.",
                12.5f,
                CrowPalette.MUTED,
            ).apply {
                setLineSpacing(context.dpF(2.5f), 1f)
                setPadding(0, context.dpInt(6), 0, 0)
            },
        )
        card.addView(texts, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        return card
    }
}

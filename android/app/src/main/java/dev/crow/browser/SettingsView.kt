package dev.crow.browser

import android.content.Context
import android.graphics.Color
import android.text.InputType
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView

interface SettingsHost {
    val settings: CrowSettings
    val overlay: CrowOverlayController
    fun settingsVersionName(): String
    fun settingsThemeChanged()
    fun settingsPrivacyChanged()
    fun settingsEngineChanged()
    fun settingsPermissionsChanged()
    fun settingsSidebarChanged()
    fun settingsShowEnginePicker()
    fun settingsShowClearData()
    fun settingsShowBookmarks()
    fun settingsOpenNotificationSettings()
    fun settingsToast(message: String)
    fun settingsTrackerCount(): Long
}

enum class SettingsSection(val title: String, val subtitle: String, val icon: CrowIcon) {
    APPEARANCE("Appearance", "Theme and tab density", CrowIcon.IMAGE),
    SIDEBAR("Sidebar", "Drawer side, button and bookmarks bar", CrowIcon.SIDEBAR),
    SEARCH("Search", "Default engine, suggestions and custom engines", CrowIcon.SEARCH),
    PRIVACY("Privacy", "Tracking, DNS, HTTPS and fingerprinting", CrowIcon.SHIELD),
    PERMISSIONS("Permissions", "Camera, microphone, location, notifications and downloads", CrowIcon.CHECK),
    NOTIFICATIONS("Notifications", "Alerts Crow and sites may show", CrowIcon.CLOCK),
    DATA("Data", "Bookmarks and browsing data", CrowIcon.TRASH),
    ABOUT("About", "Version, storage and privacy details", CrowIcon.GLOBE),
}

/** Desktop-style settings: a section list that opens one full-screen section at a time. */
class SettingsView(context: Context, private val host: SettingsHost) : LinearLayout(context) {
    private val scroll = ScrollView(context)
    private val content = LinearLayout(context)
    private var section: SettingsSection? = null

    init {
        orientation = VERTICAL
        setBackgroundColor(CrowPalette.PANEL)
        scroll.isVerticalScrollBarEnabled = false
        scroll.clipToPadding = false
        scroll.overScrollMode = View.OVER_SCROLL_IF_CONTENT_SCROLLS
        content.orientation = VERTICAL
        content.setPadding(context.dpInt(16), context.dpInt(10), context.dpInt(16), context.dpInt(28))
        scroll.addView(content, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        addView(scroll, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        render()
    }

    /** Rebuilds the visible page from the current settings. */
    fun refresh() = render()

    /** Returns true when a section was open and the press closed it. */
    fun handleBack(): Boolean {
        val current = section ?: return false
        section = null
        render()
        return true
    }

    private fun render() {
        content.removeAllViews()
        val current = section
        if (current == null) renderMain() else renderSection(current)
        scroll.post { scroll.scrollTo(0, 0) }
    }

    // ---- Main list ----

    private fun renderMain() {
        val header = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(context.dpInt(4), context.dpInt(10), context.dpInt(4), context.dpInt(14))
        }
        header.addView(crowLogoView(context, 28))
        val titles = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
        titles.addView(crowText(context, "Settings", 21f, CrowPalette.TEXT, bold = true).apply {
            setPadding(context.dpInt(11), 0, 0, 0)
        })
        titles.addView(crowText(context, context.getString(R.string.settings_subtitle), 12f, CrowPalette.MUTED).apply {
            setPadding(context.dpInt(11), context.dpInt(4), 0, 0)
        })
        header.addView(titles, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        content.addView(header, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))

        val rows = SettingsSection.entries.map { item -> menuRow(item) }
        content.addView(card(rows), LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))

        content.addView(
            crowText(context, "Crow for Android ${host.settingsVersionName()}", 11.5f, CrowPalette.FAINT).apply {
                gravity = Gravity.CENTER
                setPadding(0, context.dpInt(18), 0, 0)
            },
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
        )
    }

    private fun menuRow(item: SettingsSection): View {
        val row = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            minimumHeight = context.dpInt(60)
            setPadding(context.dpInt(14), context.dpInt(9), context.dpInt(12), context.dpInt(9))
            background = rippleOnly(context.dpF(10))
            isClickable = true
            isFocusable = true
            setOnClickListener {
                section = item
                render()
            }
        }
        row.addView(
            CrowIconView(context, item.icon, CrowPalette.MUTED),
            LinearLayout.LayoutParams(context.dpInt(20), context.dpInt(20)).apply {
                marginEnd = context.dpInt(13)
            },
        )
        val texts = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
        texts.addView(crowText(context, item.title, 14.5f, CrowPalette.TEXT))
        texts.addView(
            crowText(context, item.subtitle, 11.5f, CrowPalette.MUTED).apply {
                setPadding(0, context.dpInt(3), context.dpInt(6), 0)
                maxLines = 2
                ellipsize = TextUtils.TruncateAt.END
            },
        )
        row.addView(texts, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        row.addView(
            CrowIconView(context, CrowIcon.CHEVRON_RIGHT, CrowPalette.FAINT),
            LinearLayout.LayoutParams(context.dpInt(16), context.dpInt(16)),
        )
        return row
    }

    // ---- Section page ----

    private fun renderSection(current: SettingsSection) {
        val header = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, context.dpInt(2), 0, context.dpInt(10))
        }
        header.addView(
            CrowIconButton(context, CrowIcon.CHEVRON_LEFT, "Back to settings", sizeDp = 38, iconDp = 19) {
                section = null
                render()
            },
        )
        header.addView(
            crowText(context, current.title, 19f, CrowPalette.TEXT, bold = true).apply {
                setPadding(context.dpInt(4), 0, 0, 0)
            },
            LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f),
        )
        content.addView(header, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))

        when (current) {
            SettingsSection.APPEARANCE -> renderAppearance()
            SettingsSection.SIDEBAR -> renderSidebar()
            SettingsSection.SEARCH -> renderSearch()
            SettingsSection.PRIVACY -> renderPrivacy()
            SettingsSection.PERMISSIONS -> renderPermissions()
            SettingsSection.NOTIFICATIONS -> renderNotifications()
            SettingsSection.DATA -> renderData()
            SettingsSection.ABOUT -> renderAbout()
        }
        content.addView(View(context), LinearLayout.LayoutParams(1, context.dpInt(24)))
    }

    private fun addCard(rows: List<View>) {
        content.addView(card(rows), LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
            bottomMargin = context.dpInt(10)
        })
    }

    private fun addNote(text: String) {
        content.addView(
            crowText(context, text, 11.5f, CrowPalette.MUTED).apply {
                setLineSpacing(context.dpF(2.2f), 1f)
                setPadding(context.dpInt(6), context.dpInt(2), context.dpInt(6), context.dpInt(10))
            },
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
        )
    }

    private fun renderAppearance() {
        val settings = host.settings
        val mode = settings.themeMode
        addCard(
            listOf(
                rowValue("Theme", "Choose the dark or light look. It changes without a restart.", mode.label) {
                    chooseOption(
                        "Theme",
                        ThemeMode.entries.map { it.label to (it == mode) },
                    ) { index ->
                        settings.themeMode = ThemeMode.entries[index]
                        host.settingsThemeChanged()
                    }
                },
            ),
        )
        addNote("Crow keeps one calm monochrome palette in both modes with a blue accent for progress and protection.")
    }

    private fun renderSidebar() {
        val settings = host.settings
        addCard(
            listOf(
                rowValue("Sidebar side", "The drawer and the docked tablet sidebar sit on this side.", settings.sidebarSide.label) {
                    chooseOption(
                        "Sidebar side",
                        SidebarSide.entries.map { it.label to (it == settings.sidebarSide) },
                    ) { index ->
                        settings.sidebarSide = SidebarSide.entries[index]
                        host.settingsSidebarChanged()
                        render()
                    }
                },
                rowSwitch("Show sidebar button", "Show the sidebar button in the top bar on phones and in tablet portrait.", settings.sidebarVisible) {
                    settings.sidebarVisible = it
                    host.settingsSidebarChanged()
                    render()
                },
                rowSwitch("Bookmarks bar", "Show bookmarks from the default folder under the top bar.", settings.bookmarksBarVisible) {
                    settings.bookmarksBarVisible = it
                    host.settingsSidebarChanged()
                    render()
                },
                rowSwitch("Compact tabs", "Use shorter rows in the sidebar tab list.", settings.compactTabs) {
                    settings.compactTabs = it
                    host.settingsSidebarChanged()
                    render()
                },
            ),
        )
        addNote(
            "Layout is automatic. Phones use one window with the sidebar button. Tablets use the drawer upright and dock the sidebar beside the page on their side.",
        )
    }

    private fun renderSearch() {
        val settings = host.settings
        val choice = settings.engineChoice
        val label = choice.label(settings.customEngines)
        val rows = mutableListOf(
            rowValue("Default engine", "Used for searches from the address bar.", label) {
                host.settingsShowEnginePicker()
            },
            rowSwitch(
                "Search suggestions",
                "Ask your search engine for suggestions while you type. URLs and local hosts are not sent.",
                settings.searchSuggestions,
            ) {
                settings.searchSuggestions = it
                render()
            },
        )
        addCard(rows)
        val custom = settings.customEngines
        if (custom.isNotEmpty()) {
            val engineRows = custom.map { engine ->
                val row = LinearLayout(context).apply {
                    orientation = LinearLayout.HORIZONTAL
                    gravity = Gravity.CENTER_VERTICAL
                    minimumHeight = context.dpInt(54)
                    setPadding(context.dpInt(14), context.dpInt(8), context.dpInt(6), context.dpInt(8))
                }
                val texts = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
                texts.addView(crowText(context, engine.name, 14f, CrowPalette.TEXT))
                texts.addView(
                    crowText(context, engine.urlTemplate, 11f, CrowPalette.MUTED).apply {
                        setPadding(0, context.dpInt(3), context.dpInt(6), 0)
                        maxLines = 1
                        ellipsize = TextUtils.TruncateAt.MIDDLE
                    },
                )
                row.addView(texts, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
                row.addView(
                    CrowIconButton(context, CrowIcon.TRASH, "Remove ${engine.name}", sizeDp = 34, iconDp = 16) {
                        settings.removeCustomEngine(engine.id)
                        host.settingsEngineChanged()
                        host.settingsToast("Search engine removed")
                        render()
                    }.apply { setIconTint(CrowPalette.DANGER) },
                )
                row
            }
            addCard(engineRows)
        }
        addCard(
            listOf(
                rowAction("Add search engine", "Add a site that uses %s or {query} in its search URL.") {
                    showAddEngineDialog()
                },
            ),
        )
    }

    private fun renderPrivacy() {
        val settings = host.settings
        addCard(
            listOf(
                rowSwitch(
                    context.getString(R.string.privacy_encrypted_dns),
                    context.getString(R.string.privacy_encrypted_dns_note),
                    settings.encryptedDns,
                ) {
                    settings.encryptedDns = it
                    host.settingsPrivacyChanged()
                    render()
                },
                rowSwitch(
                    context.getString(R.string.privacy_https_only),
                    context.getString(R.string.privacy_https_only_note),
                    settings.httpsOnly,
                ) {
                    settings.httpsOnly = it
                    host.settingsPrivacyChanged()
                    render()
                },
                rowSwitch(
                    context.getString(R.string.privacy_block_ads),
                    "Stop common ad and tracker hosts in the engine and the bundled request list.",
                    settings.trackerBlocking,
                ) {
                    settings.trackerBlocking = it
                    host.settingsPrivacyChanged()
                    render()
                },
                rowSwitch(
                    context.getString(R.string.privacy_block_third_party),
                    "Keep cookies from other sites apart in every tab.",
                    settings.thirdPartyCookieBlocking,
                ) {
                    settings.thirdPartyCookieBlocking = it
                    host.settingsPrivacyChanged()
                    render()
                },
                rowSwitch(
                    context.getString(R.string.privacy_anti_fingerprinting),
                    "Ask sites for less identifying browser and device detail.",
                    settings.antiFingerprinting,
                ) {
                    settings.antiFingerprinting = it
                    host.settingsPrivacyChanged()
                    render()
                },
                rowSwitch(
                    context.getString(R.string.privacy_hardware_spoofing),
                    "Limit CPU, GPU, screen and sensor detail. Turning this on also turns on anti-fingerprinting.",
                    settings.hardwareSpoofing,
                ) {
                    settings.hardwareSpoofing = it
                    host.settingsPrivacyChanged()
                    render()
                },
                rowSwitch(
                    context.getString(R.string.privacy_location_clues),
                    context.getString(R.string.privacy_location_clues_note),
                    settings.locationProtection,
                ) {
                    settings.locationProtection = it
                    host.settingsPrivacyChanged()
                    render()
                },
            ),
        )
    }

    private fun renderPermissions() {
        val settings = host.settings
        addNote("Defaults apply to sites without their own choice. Crow asks before a site gets a permission.")
        val rows = SitePermission.ALL.map { kind ->
            val decision = settings.permissionDefaults.get(kind)
            rowValue(kind.label, permissionNote(kind), decision.label) {
                val choices = Permissions.defaultChoices(kind)
                chooseOption(
                    "${kind.label} default",
                    choices.map { it.label to (it == decision) },
                ) { index ->
                    settings.permissionDefaults = settings.permissionDefaults.with(kind, choices[index])
                    host.settingsPermissionsChanged()
                    render()
                }
            }
        }
        addCard(rows)
        addCard(
            listOf(
                rowAction("Site permissions", "Review or reset choices saved for each site.") {
                    siteSheet().show()
                },
            ),
        )
    }

    private fun permissionNote(kind: SitePermission): String = when (kind) {
        SitePermission.CAMERA -> "Use the camera, for example in video calls."
        SitePermission.MICROPHONE -> "Use the microphone for calls and recording."
        SitePermission.LOCATION -> "Share this device's location."
        SitePermission.NOTIFICATIONS -> "Show site notifications on this device."
        SitePermission.DOWNLOADS -> "Download files from this site."
    }

    private fun siteSheet(): SitePermissionsSheet = SitePermissionsSheet(
        context = context,
        overlay = host.overlay,
        settings = host.settings,
        onChanged = { host.settingsPermissionsChanged() },
    )

    private fun renderNotifications() {
        val settings = host.settings
        addCard(
            listOf(
                rowSwitch(
                    context.getString(R.string.notif_downloads),
                    context.getString(R.string.notif_downloads_note),
                    settings.downloadNotify,
                ) {
                    settings.downloadNotify = it
                    render()
                },
                rowSwitch(
                    context.getString(R.string.notif_unsafe),
                    context.getString(R.string.notif_unsafe_note),
                    settings.notifyUnsafe,
                ) {
                    settings.notifyUnsafe = it
                    render()
                },
                rowAction(
                    context.getString(R.string.notif_android_settings),
                    context.getString(R.string.notif_android_settings_note),
                ) {
                    host.settingsOpenNotificationSettings()
                },
            ),
        )
        addNote("Sites must ask before they can show notifications. Their default and per-site choices live in Permissions. Android may still block notifications until you allow them for Crow.")
    }

    private fun renderData() {
        addCard(
            listOf(
                rowInfo("Trackers blocked", "Blocked in this session.", host.settingsTrackerCount().toString()),
                rowAction("Bookmarks and folders", "Search, edit and sort bookmarks.") {
                    host.settingsShowBookmarks()
                },
                rowAction("Clear browsing data", "Delete history, cookies, site data or cached files.") {
                    host.settingsShowClearData()
                },
            ),
        )
    }

    private fun renderAbout() {
        addCard(
            listOf(
                rowInfo("Version", "Crow for Android (experimental)", host.settingsVersionName()),
                rowInfo("Engine", "Page renderer", "GeckoView 160"),
            ),
        )
        addNote(
            "Storage: settings, history, bookmarks, sessions and downloads are files in this app's private storage. Encryption at rest is not enabled in this build.",
        )
        addNote(
            "Protection: fresh installs start with tracker blocking, encrypted DNS through Cloudflare's Firefox resolver, HTTPS-only browsing, third-party cookie isolation and anti-fingerprinting turned on. Encrypted DNS does not hide destination IP addresses and does not guarantee ECH on every site.",
        )
        addNote(
            "Favicons load only from the page's own site over HTTPS. Search suggestions go only to the selected search engine when you type a search, and can be turned off in Search.",
        )
    }

    // ---- Row builders ----

    private fun card(rows: List<View>): LinearLayout {
        val column = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            background = roundedDrawable(CrowPalette.CARD, CrowPalette.CARD_BORDER, context.dpF(14))
            clipToOutline = true
        }
        rows.forEachIndexed { index, row ->
            column.addView(row, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
            if (index != rows.lastIndex) column.addView(divider())
        }
        return column
    }

    private fun divider(): View = View(context).apply {
        setBackgroundColor(CrowPalette.CARD_BORDER)
        layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 1).apply {
            setMargins(context.dpInt(14), 0, context.dpInt(14), 0)
        }
    }

    private fun rowTexts(title: String, subtitle: String, enabled: Boolean = true): LinearLayout {
        val texts = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        texts.addView(crowText(context, title, 14f, if (enabled) CrowPalette.TEXT else CrowPalette.FAINT))
        if (subtitle.isNotBlank()) {
            texts.addView(
                crowText(context, subtitle, 11.5f, if (enabled) CrowPalette.MUTED else CrowPalette.FAINT).apply {
                    setLineSpacing(context.dpF(1.8f), 1f)
                    setPadding(0, context.dpInt(3), 0, 0)
                },
            )
        }
        return texts
    }

    private fun rowSwitch(title: String, subtitle: String, checked: Boolean, onChange: (Boolean) -> Unit): View {
        val row = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            minimumHeight = context.dpInt(56)
            setPadding(context.dpInt(14), context.dpInt(9), context.dpInt(12), context.dpInt(9))
            isClickable = true
            isFocusable = true
        }
        row.addView(rowTexts(title, subtitle))
        val toggle = CrowSwitch(context, checked).apply {
            contentDescription = title
            onChanged = onChange
        }
        row.addView(toggle, LinearLayout.LayoutParams(context.dpInt(42), context.dpInt(28)).apply {
            marginStart = context.dpInt(12)
        })
        row.setOnClickListener { toggle.checked = !toggle.checked }
        return row
    }

    private fun rowValue(title: String, subtitle: String, value: String, onClick: () -> Unit): View {
        val row = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            minimumHeight = context.dpInt(56)
            setPadding(context.dpInt(14), context.dpInt(9), context.dpInt(12), context.dpInt(9))
            background = rippleOnly(context.dpF(10))
            isClickable = true
            isFocusable = true
            setOnClickListener { onClick() }
        }
        row.addView(rowTexts(title, subtitle))
        if (value.isNotBlank()) {
            row.addView(
                crowText(context, value, 12.5f, CrowPalette.MUTED).apply {
                    setPadding(context.dpInt(8), 0, context.dpInt(4), 0)
                },
            )
        }
        row.addView(
            CrowIconView(context, CrowIcon.CHEVRON_RIGHT, CrowPalette.FAINT),
            LinearLayout.LayoutParams(context.dpInt(16), context.dpInt(16)),
        )
        return row
    }

    private fun rowAction(title: String, subtitle: String, onClick: () -> Unit): View =
        rowValue(title, subtitle, "", onClick)

    private fun rowInfo(title: String, subtitle: String, value: String): View {
        val row = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            minimumHeight = context.dpInt(56)
            setPadding(context.dpInt(14), context.dpInt(9), context.dpInt(14), context.dpInt(9))
        }
        row.addView(rowTexts(title, subtitle))
        row.addView(
            crowText(context, value, 12.5f, CrowPalette.TEXT).apply {
                setPadding(context.dpInt(8), 0, 0, 0)
            },
        )
        return row
    }

    private fun chooseOption(title: String, options: List<Pair<String, Boolean>>, onPick: (Int) -> Unit) {
        host.overlay.showSheet(title = title) { column ->
            options.forEachIndexed { index, (label, selected) ->
                column.addView(
                    host.overlay.sheetRow(label, checked = selected) {
                        host.overlay.dismissSheet(notify = false)
                        onPick(index)
                    },
                )
            }
            column.addView(View(context), LinearLayout.LayoutParams(1, context.dpInt(8)))
        }
    }

    private fun showAddEngineDialog() {
        host.overlay.showDialog(
            title = "Add search engine",
            message = "Enter a name and a search URL. Put %s or {query} where the search words go.",
            fields = listOf(
                CrowField(hint = "Name", label = "Name", allowEmpty = false),
                CrowField(
                    hint = "https://example.com/search?q=%s",
                    label = "Search URL",
                    inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI,
                    allowEmpty = false,
                ),
            ),
            buttons = listOf(
                CrowDialogButton("Add", CrowButtonStyle.PRIMARY) { values ->
                    val result = host.settings.addCustomEngine(values[0], values[1])
                    if (result.second == null) {
                        host.settingsEngineChanged()
                        host.settingsToast("Search engine added")
                    } else {
                        host.settingsToast(result.second.orEmpty())
                    }
                    render()
                },
            ),
            validate = { values ->
                when (val result = CustomEngines.validate(values[0], values[1])) {
                    is CustomEngines.Result.Valid -> null
                    is CustomEngines.Result.Invalid -> result.message
                }
            },
        )
    }
}

/** Per-site permission overrides: tap a permission to cycle Ask, Allow and Block. */
class SitePermissionsSheet(
    private val context: Context,
    private val overlay: CrowOverlayController,
    private val settings: CrowSettings,
    private val onChanged: () -> Unit,
) {
    private var column: LinearLayout? = null

    fun show() {
        overlay.showSheet(
            title = "Site permissions",
            subtitle = "Tap a permission to change it.",
            onDismiss = { column = null },
        ) { col ->
            column = col
            render()
        }
    }

    private fun render() {
        val col = column ?: return
        col.removeAllViews()
        col.addView(
            crowText(
                context,
                "Tap a saved permission to cycle Ask, Allow and Block. A site disappears from this list when all its choices are Ask.",
                11.5f,
                CrowPalette.MUTED,
            ).apply {
                setLineSpacing(context.dpF(2f), 1f)
                setPadding(context.dpInt(18), context.dpInt(2), context.dpInt(18), context.dpInt(10))
            },
        )
        val sites = settings.sitePermissions
        if (sites.isEmpty()) {
            col.addView(
                crowText(context, "No site choices are saved yet. Choices you make on site prompts appear here.", 12.5f, CrowPalette.FAINT).apply {
                    gravity = Gravity.CENTER
                    setPadding(context.dpInt(18), context.dpInt(18), context.dpInt(18), context.dpInt(26))
                },
            )
            return
        }
        sites.toSortedMap().forEach { (origin, map) ->
            val header = LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                setPadding(context.dpInt(18), context.dpInt(12), context.dpInt(10), context.dpInt(4))
            }
            header.addView(
                crowText(context, origin.removePrefix("https://").removePrefix("http://"), 13.5f, CrowPalette.TEXT, bold = true).apply {
                    maxLines = 1
                    ellipsize = TextUtils.TruncateAt.MIDDLE
                },
                LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f),
            )
            header.addView(
                crowText(context, "Reset site", 12f, CrowPalette.MUTED).apply {
                    setPadding(context.dpInt(10), context.dpInt(6), context.dpInt(10), context.dpInt(6))
                    background = rippleOnly(context.dpF(8))
                    crowPressable {
                        settings.sitePermissions = Permissions.resetSite(settings.sitePermissions, origin)
                        onChanged()
                        render()
                    }
                },
            )
            col.addView(header)
            SitePermission.ALL.forEach { kind ->
                val decision = map[kind] ?: PermissionDecision.ASK
                val row = LinearLayout(context).apply {
                    orientation = LinearLayout.HORIZONTAL
                    gravity = Gravity.CENTER_VERTICAL
                    minimumHeight = context.dpInt(44)
                    setPadding(context.dpInt(18), context.dpInt(4), context.dpInt(16), context.dpInt(4))
                }
                row.addView(
                    crowText(context, kind.label, 13f, CrowPalette.MUTED),
                    LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f),
                )
                val color = when (decision) {
                    PermissionDecision.ALLOW -> CrowPalette.BLUE
                    PermissionDecision.BLOCK -> CrowPalette.DANGER
                    PermissionDecision.ASK -> CrowPalette.MUTED
                }
                val fill = when (decision) {
                    PermissionDecision.ALLOW -> alphaColor(CrowPalette.BLUE, 30)
                    PermissionDecision.BLOCK -> alphaColor(CrowPalette.DANGER, 30)
                    PermissionDecision.ASK -> Color.TRANSPARENT
                }
                row.addView(
                    crowText(context, decision.label, 12f, color, bold = decision != PermissionDecision.ASK).apply {
                        setPadding(context.dpInt(13), context.dpInt(6), context.dpInt(13), context.dpInt(6))
                        background = rippleDrawable(fill, CrowPalette.CARD_BORDER, context.dpF(13))
                        crowPressable {
                            val next = when (decision) {
                                PermissionDecision.ASK -> PermissionDecision.ALLOW
                                PermissionDecision.ALLOW -> PermissionDecision.BLOCK
                                PermissionDecision.BLOCK -> PermissionDecision.ASK
                            }
                            settings.setSitePermission(origin, kind, next)
                            onChanged()
                            render()
                        }
                    },
                )
                col.addView(row)
            }
            col.addView(View(context).apply { setBackgroundColor(CrowPalette.CARD_BORDER) }, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 1).apply {
                setMargins(context.dpInt(18), context.dpInt(6), context.dpInt(18), context.dpInt(2))
            })
        }
        col.addView(View(context), LinearLayout.LayoutParams(1, context.dpInt(8)))
    }
}

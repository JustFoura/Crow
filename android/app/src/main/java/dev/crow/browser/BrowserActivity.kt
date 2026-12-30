package dev.crow.browser

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Color
import android.net.ConnectivityManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.Settings as AndroidSettings
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.util.TypedValue
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.webkit.URLUtil
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsAnimationCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import org.mozilla.geckoview.AllowOrDeny
import org.mozilla.geckoview.GeckoResult
import org.mozilla.geckoview.GeckoSession
import org.mozilla.geckoview.GeckoSession.PromptDelegate.PromptResponse
import org.mozilla.geckoview.WebResponse
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL
import java.util.Locale
import javax.net.ssl.HttpsURLConnection

/**
 * Mobile adaptation of the desktop Crow browser shell. Owns the top bar with
 * the address pill, suggestions, sidebar drawer, tabs, home and settings
 * views, overlays, permissions, downloads and session restore.
 */
class BrowserActivity : ComponentActivity(), HomeHost, SettingsHost, SidebarListener {

    override lateinit var settings: CrowSettings
    override lateinit var overlay: CrowOverlayController

    private lateinit var historyStore: HistoryStore
    private lateinit var bookmarksStore: BookmarksStore
    private lateinit var sessionStore: SessionStore
    private lateinit var downloadStore: DownloadStore
    private lateinit var faviconStore: FaviconStore
    private lateinit var downloads: DownloadCoordinator
    private lateinit var pagePrompts: PagePrompts
    private lateinit var tabController: BrowserTabController
    private lateinit var sidebar: SidebarView
    private lateinit var bookmarksManager: BookmarksManager
    private lateinit var bookmarksBar: BookmarksBarView
    private var downloadsSheet: DownloadsSheet? = null

    private lateinit var root: FrameLayout
    private lateinit var mainColumn: LinearLayout
    private lateinit var header: LinearLayout
    private lateinit var headerRow: LinearLayout
    private lateinit var pageHost: FrameLayout
    private lateinit var overlayHost: FrameLayout
    private lateinit var suggestionsHost: FrameLayout
    private lateinit var suggestionsDismissArea: View
    private lateinit var suggestionsCard: LinearLayout
    private lateinit var sidebarButton: CrowIconButton
    private lateinit var addressPill: LinearLayout
    private lateinit var addressLeadingHost: FrameLayout
    private lateinit var engineBadge: CrowEngineBadge
    private lateinit var siteFavicon: CrowFaviconView
    private lateinit var addressInput: EditText
    private lateinit var pillAction: CrowIconButton
    private lateinit var progressBar: CrowProgressView
    private lateinit var overflowButton: CrowIconButton
    private lateinit var findBar: LinearLayout
    private lateinit var findInput: EditText
    private lateinit var findResult: TextView

    private var folders: List<TabFolder> = emptyList()
    private var shellLayout: ShellLayout = ShellLayout.MOBILE
    private var pendingSavedState: Bundle? = null
    private val recentlyClosed = ArrayDeque<RecentlyClosed>()
    private var booted = false
    private var fullScreen = false
    private var inspectAvailable = false
    private var addressFocused = false
    private var updatingAddress = false
    private var sidebarDirty = true
    private var bookmarksBarDirty = true
    private var faviconUrlInPill: String? = null
    private var findOpen = false
    private var findQuery = ""
    private var imeVisible = false
    private var imeAnimationRunning = false
    private var latestInsets: WindowInsetsCompat? = null

    private val suggestHandler = Handler(Looper.getMainLooper())
    private val mainHandler = Handler(Looper.getMainLooper())
    private var suggestGeneration = 0
    private var remoteForQuery: String? = null
    private var remoteTerms: List<String> = emptyList()

    private data class RecentlyClosed(val url: String, val title: String)

    private enum class PermissionAnswer { ALLOW_ONCE, ALLOW_ALWAYS, BLOCK }

    private class RuntimeRequest(val permissions: List<String>, val onResult: (Boolean) -> Unit)

    private val runtimeQueue = ArrayList<RuntimeRequest>()
    private var runtimeRequestRunning = false

    private val filePicker = PendingPicker<PromptResponse>()
    private var pendingFilePrompt: GeckoSession.PromptDelegate.FilePrompt? = null
    private lateinit var fileChooserLauncher: ActivityResultLauncher<Intent>
    private lateinit var runtimePermissionLauncher: ActivityResultLauncher<Array<String>>

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        DownloadIO.prepare(this)
        pendingSavedState = savedInstanceState
        settings = CrowSettings.from(this)
        CrowPalette.apply(settings.themeMode)
        configureSystemBars()

        historyStore = HistoryStore(this)
        bookmarksStore = BookmarksStore(java.io.File(filesDir, "bookmarks.json"))
        sessionStore = SessionStore(java.io.File(filesDir, "session.json"))
        downloadStore = DownloadStore(this)
        faviconStore = FaviconStore(this)
        if (!settings.legacyPrivateCleaned && PrivateTabPolicy.clearLegacyPrivateProfiles(this)) {
            settings.legacyPrivateCleaned = true
        }

        fileChooserLauncher = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
            handleFileChooserResult(result.resultCode, result.data)
        }
        runtimePermissionLauncher = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { result ->
            runtimeRequestRunning = false
            if (runtimeQueue.isNotEmpty()) {
                val current = runtimeQueue.removeAt(0)
                val granted = current.permissions.all { result[it] == true }
                current.onResult(granted)
            }
            runNextRuntimeRequest()
        }

        setContentView(createShell())
        ViewCompat.requestApplyInsets(window.decorView)

        tabController = BrowserTabController(pageHost, { id -> createBrowserTab(id, isPrivate = false) }, onDispose = { tab ->
            filePicker.cancelOwner(tab.id)
        })
        downloads = DownloadCoordinator(
            context = this,
            store = downloadStore,
            onChanged = { downloadsSheet?.refresh() },
            notifyEnabled = { settings.downloadNotify },
        )
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                if (handleBack()) {
                    refreshChrome()
                } else {
                    isEnabled = false
                    finish()
                }
            }
        })

        // The shell paints first; the engine boots after the first frame so a
        // slow or failed engine start can never leave the app with no UI.
        window.decorView.post {
            if (isDestroyed || isFinishing) return@post
            bootEngine()
        }
        refreshChrome()
    }

    private fun configureSystemBars() {
        WindowCompat.setDecorFitsSystemWindows(window, false)
        val controller = WindowInsetsControllerCompat(window, window.decorView)
        controller.isAppearanceLightStatusBars = CrowPalette.isLight
        controller.isAppearanceLightNavigationBars = CrowPalette.isLight
        if (fullScreen) {
            controller.hide(WindowInsetsCompat.Type.systemBars())
            controller.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        }
    }

    // ---- Shell ----

    private fun createShell(): View {
        val host = if (::pageHost.isInitialized) pageHost else FrameLayout(this)
        (host.parent as? ViewGroup)?.removeView(host)
        host.setBackgroundColor(CrowPalette.PANEL)
        pageHost = host

        root = FrameLayout(this).apply { setBackgroundColor(CrowPalette.PANEL) }
        ViewCompat.setOnApplyWindowInsetsListener(root) { view, insets ->
            latestInsets = insets
            applyRootInsets(view, insets, useAnimationFrame = false)
            insets
        }
        ViewCompat.setWindowInsetsAnimationCallback(
            root,
            object : WindowInsetsAnimationCompat.Callback(DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
                override fun onPrepare(animation: WindowInsetsAnimationCompat) {
                    if ((animation.typeMask and WindowInsetsCompat.Type.ime()) != 0) imeAnimationRunning = true
                }

                override fun onProgress(
                    insets: WindowInsetsCompat,
                    runningAnimations: MutableList<WindowInsetsAnimationCompat>,
                ): WindowInsetsCompat {
                    latestInsets = insets
                    applyRootInsets(root, insets, useAnimationFrame = true)
                    return insets
                }

                override fun onEnd(animation: WindowInsetsAnimationCompat) {
                    if ((animation.typeMask and WindowInsetsCompat.Type.ime()) == 0) return
                    imeAnimationRunning = false
                    val finalInsets = latestInsets ?: ViewCompat.getRootWindowInsets(root)
                    finalInsets?.let { applyRootInsets(root, it, useAnimationFrame = true) }
                }
            },
        )

        mainColumn = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        root.addView(mainColumn, FrameLayout.LayoutParams(MATCH, MATCH))

        header = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(CrowPalette.GLASS)
        }
        headerRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(6), dp(6), dp(6), dp(6))
        }
        sidebarButton = CrowIconButton(this, CrowIcon.SIDEBAR, "Sidebar", sizeDp = 40, iconDp = 20) {
            toggleSidebar()
        }
        headerRow.addView(sidebarButton, LinearLayout.LayoutParams(dp(40), dp(40)))

        addressPill = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            minimumHeight = dp(40)
            setPadding(dp(4), 0, dp(4), 0)
            background = roundedDrawable(CrowPalette.FIELD, CrowPalette.FIELD_BORDER, dpF(12))
        }
        addressLeadingHost = FrameLayout(this)
        engineBadge = CrowEngineBadge(this).apply {
            background = rippleOnly(dpF(15))
            contentDescription = "Search engine"
            isClickable = true
            isFocusable = true
            setOnClickListener { showEnginePicker() }
        }
        siteFavicon = CrowFaviconView(this)
        addressLeadingHost.addView(engineBadge, FrameLayout.LayoutParams(dp(28), dp(28), Gravity.CENTER))
        addressLeadingHost.addView(siteFavicon, FrameLayout.LayoutParams(dp(22), dp(22), Gravity.CENTER))
        addressPill.addView(addressLeadingHost, LinearLayout.LayoutParams(dp(32), dp(32)))

        addressInput = EditText(this).apply {
            crowFieldStyle()
            hint = getString(R.string.search_address_hint)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14.5f)
            inputType = InputType.TYPE_CLASS_TEXT
            imeOptions = EditorInfo.IME_ACTION_GO or EditorInfo.IME_FLAG_NO_EXTRACT_UI or
                EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
            importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
            maxLines = 1
            isSingleLine = true
        }
        addressPill.addView(addressInput, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        pillAction = CrowIconButton(this, CrowIcon.RELOAD, "Reload", sizeDp = 32, iconDp = 17) {
            onPillAction()
        }.apply { setIconTint(CrowPalette.MUTED) }
        addressPill.addView(pillAction, LinearLayout.LayoutParams(dp(32), dp(32)))
        headerRow.addView(addressPill, LinearLayout.LayoutParams(0, dp(40), 1f).apply {
            marginStart = dp(2)
            marginEnd = dp(2)
        })
        overflowButton = CrowIconButton(this, CrowIcon.MORE, "Menu", sizeDp = 40, iconDp = 20) {
            showOverflowSheet()
        }
        headerRow.addView(overflowButton, LinearLayout.LayoutParams(dp(40), dp(40)))
        header.addView(headerRow, LinearLayout.LayoutParams(MATCH, ViewGroup.LayoutParams.WRAP_CONTENT))

        progressBar = CrowProgressView(this).apply { progress = null }
        header.addView(progressBar, LinearLayout.LayoutParams(MATCH, dp(3)))

        findBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = roundedDrawable(CrowPalette.FIELD, CrowPalette.FIELD_BORDER, dpF(12))
            setPadding(dp(9), dp(2), dp(2), dp(2))
            visibility = View.GONE
        }
        findInput = EditText(this).apply {
            crowFieldStyle()
            hint = "Find in page"
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13.5f)
            inputType = InputType.TYPE_CLASS_TEXT
            imeOptions = EditorInfo.IME_ACTION_SEARCH
            importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
            isSingleLine = true
            addTextChangedListener(object : TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
                override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
                override fun afterTextChanged(s: Editable?) {
                    onFindQueryChanged(s?.toString().orEmpty())
                }
            })
            setOnEditorActionListener { _, _, _ ->
                stepFind(true)
                true
            }
        }
        findBar.addView(findInput, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        findResult = crowText(this, "", 11.5f, CrowPalette.MUTED).apply {
            setPadding(dp(6), 0, dp(6), 0)
        }
        findBar.addView(findResult)
        findBar.addView(CrowIconButton(this, CrowIcon.ARROW_UP, "Previous match", sizeDp = 32, iconDp = 16) {
            stepFind(false)
        }.apply { setIconTint(CrowPalette.MUTED) }, LinearLayout.LayoutParams(dp(32), dp(32)))
        findBar.addView(CrowIconButton(this, CrowIcon.ARROW_DOWN, "Next match", sizeDp = 32, iconDp = 16) {
            stepFind(true)
        }.apply { setIconTint(CrowPalette.MUTED) }, LinearLayout.LayoutParams(dp(32), dp(32)))
        findBar.addView(CrowIconButton(this, CrowIcon.CLOSE, "Close find bar", sizeDp = 32, iconDp = 15) {
            closeFind()
        }.apply { setIconTint(CrowPalette.MUTED) }, LinearLayout.LayoutParams(dp(32), dp(32)))
        header.addView(findBar, LinearLayout.LayoutParams(MATCH, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
            setMargins(dp(8), 0, dp(8), dp(6))
        })

        bookmarksBar = BookmarksBarView(
            context = this,
            faviconStore = faviconStore,
            onOpen = { url -> openUrlInActiveTab(url) },
            onShowAll = { showBookmarks(BookmarksStore.DEFAULT_FOLDER) },
        ).apply { visibility = View.GONE }
        header.addView(bookmarksBar, LinearLayout.LayoutParams(MATCH, ViewGroup.LayoutParams.WRAP_CONTENT))
        header.addView(View(this).apply { setBackgroundColor(CrowPalette.PANEL_BORDER) }, LinearLayout.LayoutParams(MATCH, 1))

        mainColumn.addView(header, LinearLayout.LayoutParams(MATCH, ViewGroup.LayoutParams.WRAP_CONTENT))
        mainColumn.addView(pageHost, LinearLayout.LayoutParams(MATCH, 0, 1f))

        // Address suggestions float over the page under the address pill.
        suggestionsHost = FrameLayout(this).apply { visibility = View.GONE }
        suggestionsDismissArea = View(this).apply {
            setBackgroundColor(Color.TRANSPARENT)
            setOnClickListener { dismissAddress() }
        }
        suggestionsHost.addView(suggestionsDismissArea, FrameLayout.LayoutParams(MATCH, MATCH))
        suggestionsCard = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = roundedDrawable(CrowPalette.MODAL_SURFACE, CrowPalette.MODAL_BORDER, dpF(14))
            elevation = dpF(10)
            isClickable = true
        }
        suggestionsHost.addView(
            suggestionsCard,
            FrameLayout.LayoutParams(MATCH, ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.TOP).apply {
                setMargins(dp(8), dp(56), dp(8), 0)
            },
        )
        root.addView(suggestionsHost, FrameLayout.LayoutParams(MATCH, MATCH))

        sidebar = SidebarView(this, faviconStore, this)
        root.addView(sidebar, FrameLayout.LayoutParams(MATCH, MATCH))

        overlayHost = FrameLayout(this)
        root.addView(overlayHost, FrameLayout.LayoutParams(MATCH, MATCH))
        overlay = CrowOverlayController(overlayHost, this)
        pagePrompts = PagePrompts(this, overlay)
        bookmarksManager = BookmarksManager(
            context = this,
            overlay = overlay,
            store = bookmarksStore,
            faviconStore = faviconStore,
            onOpen = { url, newTab -> openUrlFromLibrary(url, newTab) },
            onChanged = { onBookmarksChanged() },
            onDismissed = { refreshChrome() },
        )
        downloadsSheet = null

        addressInput.setOnFocusChangeListener { _, focused -> onAddressFocusChanged(focused) }
        addressInput.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
            override fun afterTextChanged(s: Editable?) {
                if (!updatingAddress && addressFocused) onAddressTyped(s?.toString().orEmpty())
            }
        })
        addressInput.setOnEditorActionListener { _, actionId, event ->
            val enter = event?.keyCode == KeyEvent.KEYCODE_ENTER && event.action == KeyEvent.ACTION_DOWN
            if (enter || actionId == EditorInfo.IME_ACTION_GO || actionId == EditorInfo.IME_ACTION_DONE ||
                actionId == EditorInfo.IME_ACTION_SEARCH
            ) {
                submitAddress()
                true
            } else {
                false
            }
        }
        sidebarDirty = true
        bookmarksBarDirty = true
        applyShellLayout()
        return root
    }

    private fun applyRootInsets(view: View, windowInsets: WindowInsetsCompat, useAnimationFrame: Boolean) {
        val bars = windowInsets.getInsets(WindowInsetsCompat.Type.systemBars())
        val cutout = windowInsets.getInsets(WindowInsetsCompat.Type.displayCutout())
        val ime = windowInsets.getInsets(WindowInsetsCompat.Type.ime())
        imeVisible = windowInsets.isVisible(WindowInsetsCompat.Type.ime())
        val systemBars = InsetsValues(bars.left, bars.top, bars.right, bars.bottom)
        val displayCutout = InsetsValues(cutout.left, cutout.top, cutout.right, cutout.bottom)
        val keyboard = InsetsValues(ime.left, ime.top, ime.right, ime.bottom)
        val padding = if (useAnimationFrame) {
            WindowInsetsPolicy.contentPadding(systemBars, displayCutout, keyboard)
        } else {
            WindowInsetsPolicy.contentPaddingForApply(systemBars, displayCutout, keyboard, imeAnimationRunning)
        }
        view.setPadding(padding.left, padding.top, padding.right, padding.bottom)
    }

    // ---- Boot, session, privacy ----

    private fun bootEngine() {
        try {
            applyPrivacyToEngine()
            CrowNotifications.install(this)
        } catch (_: Exception) {
            overlay.toast(getString(R.string.protection_unavailable))
        }
        CrowWebTools.whenReady({ inspectAvailable = true; refreshChrome() }, {})
        val restored = pendingSavedState?.let { tabController.restoreState(it) } ?: false
        pendingSavedState = null
        if (!restored) applyStartupPlan()
        booted = true
        refreshChrome()
    }

    private fun applyStartupPlan() {
        when (val plan = SessionPlan.plan(sessionStore.cleanExit, sessionStore.saved, sessionStore.lastSession, settings.reopenLastSession)) {
            is StartupPlan.AutoRestore -> {
                folders = plan.snapshot.folders
                if (!restoreSnapshot(plan.snapshot)) tabController.createBlank()
            }
            is StartupPlan.CrashPrompt -> {
                val placeholder = tabController.createBlank()
                refreshChrome()
                overlay.showDialog(
                    title = "Restore your tabs?",
                    message = "Crow closed before your last session ended. Restore ${plan.snapshot.tabs.size} ${if (plan.snapshot.tabs.size == 1) "tab" else "tabs"}?",
                    buttons = listOf(
                        CrowDialogButton("Restore tabs", CrowButtonStyle.PRIMARY) {
                            folders = plan.snapshot.folders
                            restoreSnapshot(plan.snapshot, placeholderId = placeholder.id)
                        },
                    ),
                    onCancel = {
                        sessionStore.rememberLastSession(plan.snapshot)
                        refreshChrome()
                    },
                )
            }
            is StartupPlan.FreshWithLastSession -> {
                folders = emptyList()
                tabController.createBlank()
            }
            StartupPlan.Fresh -> {
                folders = emptyList()
                tabController.createBlank()
            }
        }
    }

    /** Creates tabs from a saved snapshot. Returns true when at least one tab was created. */
    private fun restoreSnapshot(snapshot: SessionSnapshot, placeholderId: Long? = null): Boolean {
        val savedTabs = snapshot.tabs
        if (savedTabs.isEmpty()) return false
        val created = ArrayList<BrowserTab>()
        for (saved in savedTabs) {
            val tab = tabController.createBlank { id -> createBrowserTab(id, isPrivate = false) }
            tab.title = saved.title.takeIf { it.isNotBlank() } ?: getString(R.string.new_tab_title)
            tab.pinned = saved.pinned
            tab.folderId = saved.folderId
            if (saved.url.isNotBlank() && saved.url != "about:blank") {
                tabController.loadUrl(tab, saved.url)
            }
            created.add(tab)
        }
        if (placeholderId != null && tabController.tabs.any { it.id == placeholderId }) {
            tabController.close(placeholderId)
        }
        val activeIndex = snapshot.activeTab.coerceIn(0, created.lastIndex)
        tabController.select(created[activeIndex].id)
        sidebarDirty = true
        refreshChrome()
        return true
    }

    private fun restoreLastSession() {
        val last = sessionStore.lastSession
        if (!SessionPlan.hasRestorableTabs(last.tabs)) {
            overlay.toast("There is no previous session to restore.")
            return
        }
        folders = (folders + last.folders).distinctBy { it.id }
        if (restoreSnapshot(last)) {
            overlay.toast("Previous session restored")
            overlay.dismissTop()
        }
    }

    private fun snapshotSession(): SessionSnapshot {
        if (!::tabController.isInitialized) return SessionSnapshot()
        val persisted = tabController.tabs.filterNot { it.isPrivate }
        val saved = persisted.map { tab ->
            SavedTab(
                tabId = tab.id,
                url = if (tab.isHome || tab.isSettings || tab.url == "about:blank") "" else tab.url,
                title = tab.title,
                pinned = tab.pinned,
                folderId = tab.folderId,
            )
        }
        val active = tabController.activeTab()
        val activeIndex = if (active != null && !active.isPrivate) {
            persisted.indexOfFirst { it.id == active.id }.coerceAtLeast(0)
        } else {
            0
        }
        val usedFolders = persisted.mapNotNull { it.folderId }.toSet()
        return SessionSnapshot(saved, folders.filter { it.id in usedFolders }, activeIndex)
    }

    private fun applyPrivacyToEngine() {
        CrowRuntime.setTrackerBlocking(this, settings.trackerBlocking)
        CrowRuntime.setThirdPartyCookieBlocking(this, settings.thirdPartyCookieBlocking)
        CrowRuntime.applyFingerprintShield(
            this,
            antiFingerprinting = settings.antiFingerprinting,
            hardwareSpoofing = settings.hardwareSpoofing,
            locationProtection = settings.locationProtection,
        )
        CrowRuntime.applyTransportShield(this, settings.encryptedDns, settings.httpsOnly)
        CrowWebTools.updatePolicy()
    }

    // ---- Tabs ----

    private fun createHomePage(tab: BrowserTab): HomePage = HomePage(this, tab.isPrivate, this)

    private fun createBrowserTab(
        id: Long,
        isPrivate: Boolean,
        openImmediately: Boolean = true,
        inheritedContext: String? = null,
    ): BrowserTab {
        lateinit var tab: BrowserTab
        val container = FrameLayout(this).apply {
            setBackgroundColor(Color.TRANSPARENT)
            isSaveFromParentEnabled = !isPrivate
        }
        val engine = GeckoPageEngine(this, isPrivate, openImmediately, inheritedContext)
        tab = BrowserTab(id, container, HomePage(this, isPrivate, this), SettingsView(this, this), engine)
        tab.isPrivate = isPrivate
        tab.title = getString(R.string.new_tab_title)
        tab.homeView.visibility = View.VISIBLE
        tab.settingsView.visibility = View.GONE

        engine.listener = object : GeckoPageEngine.Listener {
            private val isActive: Boolean get() = tabController.activeTab()?.id == tab.id

            override fun onLocationChanged(url: String) {
                if (!tab.hasPage) return
                tab.url = url
                sidebarDirty = true
                if (isActive) refreshChrome()
            }

            override fun onPageStarted(url: String) {
                filePicker.cancelOwner(tab.id)
                if (!tab.hasPage) return
                tab.url = url
                tab.loading = true
                tab.progress = 0.08f
                if (tab.title.isBlank() || tab.title == getString(R.string.new_tab_title)) {
                    tab.title = Urls.compactAddress(url)
                }
                sidebarDirty = true
                if (isActive) refreshChrome()
            }

            override fun onPageFinished(success: Boolean) {
                if (!tab.hasPage) return
                tab.loading = false
                tab.progress = null
                if (tab.title.isBlank()) tab.title = Urls.compactAddress(tab.url)
                if (success && !tab.isPrivate && (tab.url.startsWith("https://", true) || tab.url.startsWith("http://", true))) {
                    historyStore.record(tab.url, tab.title, System.currentTimeMillis())
                }
                sidebarDirty = true
                if (isActive) refreshChrome()
            }

            override fun onTitleChanged(title: String) {
                if (!tab.hasPage) return
                tab.title = title.takeIf { it.isNotBlank() } ?: Urls.compactAddress(tab.url)
                sidebarDirty = true
                if (isActive) refreshChrome()
            }

            override fun onNavStateMayHaveChanged() {
                if (isActive) refreshChrome()
            }

            override fun onProgressChanged(progress: Int) {
                if (!tab.hasPage) return
                tab.progress = when {
                    progress in 1..99 -> progress / 100f
                    progress >= 100 -> null
                    else -> tab.progress
                }
                if (isActive) refreshChrome()
            }

            override fun onFullScreen(fullScreen: Boolean) {
                if (isActive) setFullScreen(fullScreen)
            }

            override fun onCloseRequested() {
                closeTab(tab.id)
            }

            override fun onFindResult(activeOrdinal: Int, total: Int) {
                if (isActive && findOpen) {
                    findResult.text = if (total <= 0) "0/0" else "$activeOrdinal/$total"
                }
            }

            override fun onContextMenu(target: WebContextMenuTarget) {
                showWebContextMenu(tab, target)
            }

            override fun onDownloadReady(response: WebResponse) {
                handleDownloadResponse(tab, response)
            }

            override fun onMediaDownloaded(media: DownloadedMedia) {
                handleMediaDownloaded(tab, media)
            }

            override fun onDownloadFailed() {
                overlay.toast(getString(R.string.download_failed))
            }

            override fun onNewWindowRequested(): GeckoSession? {
                val newTab = tabController.createBlank { newId ->
                    createBrowserTab(newId, tab.isPrivate, openImmediately = false, inheritedContext = tab.engine.privateContextId)
                }
                tabController.showPage(newTab)
                sidebarDirty = true
                refreshChrome()
                return newTab.engine.session
            }

            override fun onExternalUri(uri: Uri) {
                openExternalUri(uri)
            }

            override fun onUnsafeSite(url: String) {
                if (settings.notifyUnsafe) CrowNotifications.notifyUnsafe(this@BrowserActivity, url)
                overlay.toast("Unsafe site blocked")
            }

            override fun onCrashed() {
                val wasPrivate = tab.isPrivate
                val wasActive = isActive
                tabController.close(tab.id)
                val recreated = tabController.createBlank { id -> createBrowserTab(id, isPrivate = wasPrivate) }
                if (wasActive) {
                    sidebarDirty = true
                    refreshChrome()
                }
                overlay.toast("The page crashed. The tab was reopened.")
            }

            override fun onProtectionUnavailable() {
                overlay.toast(getString(R.string.protection_unavailable))
            }

            override fun onInspectorFailed() {
                tab.inspectEnabled = false
                refreshChrome()
                overlay.toast(getString(R.string.inspector_unavailable))
            }

            override fun shouldBlockRequest(url: String): Boolean {
                if (!settings.trackerBlocking) return false
                if (!AdTrackerBlocker.shouldBlock(url)) return false
                AdTrackerBlocker.noteBlocked()
                return true
            }

            override fun onFilePrompt(prompt: GeckoSession.PromptDelegate.FilePrompt): GeckoResult<PromptResponse> {
                if (filePicker.busy || prompt.type == GeckoSession.PromptDelegate.FilePrompt.Type.FOLDER) {
                    return GeckoResult.fromValue(prompt.dismiss())
                }
                val response = GeckoResult<PromptResponse>()
                filePicker.begin(tab.id, prompt::dismiss, response::complete, response::completeExceptionally)
                pendingFilePrompt = prompt
                val types = prompt.mimeTypes?.filter { it.matches(Regex("[a-zA-Z0-9!#$&^_.+*-]+/[a-zA-Z0-9!#$&^_.+*-]+")) }.orEmpty()
                val intent = Intent(Intent.ACTION_GET_CONTENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = types.singleOrNull() ?: "*/*"
                    if (types.size > 1) putExtra(Intent.EXTRA_MIME_TYPES, types.toTypedArray())
                    if (prompt.type == GeckoSession.PromptDelegate.FilePrompt.Type.MULTIPLE) {
                        putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
                    }
                }
                try {
                    fileChooserLauncher.launch(Intent.createChooser(intent, null))
                } catch (_: Exception) {
                    pendingFilePrompt = null
                    filePicker.finishCancelled()
                    overlay.toast(getString(R.string.no_file_picker))
                }
                return response
            }

            override fun onPagePrompt(prompt: GeckoSession.PromptDelegate.BasePrompt): GeckoResult<PromptResponse> {
                val response = GeckoResult<PromptResponse>()
                val settle = OnceResponse<PromptResponse>(response::complete, response::completeExceptionally)
                try {
                    pagePrompts.show(prompt, settle)
                } catch (_: Exception) {
                    settle.resolve(prompt::dismiss)
                }
                return response
            }

            override fun onContentPermission(permission: GeckoSession.PermissionDelegate.ContentPermission): GeckoResult<Int>? =
                handleContentPermission(permission)

            override fun onMediaPermission(
                uri: String,
                video: Array<out GeckoSession.PermissionDelegate.MediaSource>?,
                audio: Array<out GeckoSession.PermissionDelegate.MediaSource>?,
                callback: GeckoSession.PermissionDelegate.MediaCallback,
            ): Boolean = handleMediaPermission(tab, uri, video, audio, callback)

            override fun onAndroidPermissionsRequest(
                permissions: Array<out String>?,
                callback: GeckoSession.PermissionDelegate.Callback,
            ): Boolean = handleAndroidPermissionsRequest(permissions, callback)
        }

        container.addView(tab.homeView, FrameLayout.LayoutParams(MATCH, MATCH))
        container.addView(tab.settingsView, FrameLayout.LayoutParams(MATCH, MATCH))
        container.addView(engine.view, FrameLayout.LayoutParams(MATCH, MATCH))
        return tab
    }

    private fun newTab(private: Boolean) {
        if (private && !PrivateTabPolicy.isSupported()) {
            overlay.toast(getString(R.string.private_tab_unsupported))
            return
        }
        dismissAddress()
        hideKeyboard(currentFocus ?: addressInput)
        if (sidebar.isOpen) sidebar.close()
        hideFindBar()
        val tab = tabController.createBlank { id -> createBrowserTab(id, isPrivate = private) }
        tab.homeView.refresh()
        sidebarDirty = true
        refreshChrome()
    }

    private fun selectTab(id: Long) {
        if (fullScreen) setFullScreen(false)
        dismissAddress()
        hideFindBar()
        if (sidebar.isOpen) sidebar.close()
        tabController.select(id) ?: return
        sidebarDirty = true
        refreshChrome()
    }

    private fun recordRecentlyClosed(tab: BrowserTab) {
        if (tab.isPrivate) return
        val url = if (tab.isHome || tab.isSettings || tab.url == "about:blank") "" else tab.url
        val title = tab.title.takeIf { it.isNotBlank() } ?: "New tab"
        if (url.isBlank() && (tab.isHome || tab.isSettings)) return
        if (url.isBlank() && title == getString(R.string.new_tab_title)) return
        recentlyClosed.addLast(RecentlyClosed(url, title))
        while (recentlyClosed.size > 12) recentlyClosed.removeFirst()
    }

    private fun closeTab(id: Long) {
        val tab = tabController.tabs.firstOrNull { it.id == id } ?: return
        val wasActive = tabController.activeTab()?.id == id
        recordRecentlyClosed(tab)
        if (wasActive) {
            dismissAddress()
            hideFindBar()
        }
        tabController.close(id)
        sidebarDirty = true
        refreshChrome()
    }

    private fun closeOtherTabs(keepId: Long) {
        val keep = tabController.tabs.firstOrNull { it.id == keepId } ?: return
        tabController.tabs.toList().forEach { other ->
            if (other.id != keepId) {
                recordRecentlyClosed(other)
                tabController.close(other.id)
            }
        }
        tabController.select(keep.id)
        dismissAddress()
        hideFindBar()
        sidebarDirty = true
        refreshChrome()
    }

    private fun closeTabsToRight(keepId: Long) {
        val tabs = tabController.tabs
        val index = tabs.indexOfFirst { it.id == keepId }
        if (index < 0) return
        tabs.drop(index + 1).forEach { other ->
            recordRecentlyClosed(other)
            tabController.close(other.id)
        }
        tabController.select(keepId)
        sidebarDirty = true
        refreshChrome()
    }

    private fun reopenClosedTab() {
        val entry = recentlyClosed.removeLastOrNull() ?: return
        dismissAddress()
        hideKeyboard(currentFocus ?: addressInput)
        val tab = tabController.createBlank { id -> createBrowserTab(id, isPrivate = false) }
        if (entry.url.isNotBlank()) {
            tabController.loadUrl(tab, entry.url)
        }
        sidebarDirty = true
        refreshChrome()
    }

    private fun duplicateTab(tab: BrowserTab) {
        dismissAddress()
        val next = tabController.createBlank { id ->
            createBrowserTab(
                id,
                isPrivate = tab.isPrivate,
                inheritedContext = if (tab.isPrivate) tab.engine.privateContextId else null,
            )
        }
        if (tab.hasPage && tab.url.isNotBlank()) {
            tabController.loadUrl(next, tab.url)
        } else {
            next.title = tab.title
            next.homeView.refresh()
        }
        sidebarDirty = true
        refreshChrome()
    }

    private fun openUrlInActiveTab(url: String) {
        val active = tabController.activeTab() ?: return
        dismissAddress()
        hideKeyboard(currentFocus ?: window.decorView)
        tabController.loadUrl(active, url)
        sidebarDirty = true
        refreshChrome()
    }

    private fun navigateActive(input: String) {
        val target = NavigationResolver.resolve(input, settings.engineChoice, settings.customEngines) ?: return
        val active = tabController.activeTab() ?: return
        dismissAddress()
        hideKeyboard(currentFocus ?: window.decorView)
        tabController.loadUrl(active, target)
        sidebarDirty = true
        refreshChrome()
    }

    private fun openUrlInNewTab(from: BrowserTab, url: String) {
        dismissAddress()
        val priv = from.isPrivate
        val next = tabController.createBlank { id ->
            createBrowserTab(id, isPrivate = priv, inheritedContext = if (priv) from.engine.privateContextId else null)
        }
        tabController.loadUrl(next, url)
        sidebarDirty = true
        refreshChrome()
    }

    private fun openUrlFromLibrary(url: String, newTab: Boolean) {
        hideKeyboard(currentFocus ?: window.decorView)
        val active = tabController.activeTab()
        if (newTab || active == null) {
            val priv = active?.isPrivate == true
            val next = tabController.createBlank { id ->
                createBrowserTab(id, isPrivate = priv, inheritedContext = if (priv) active?.engine?.privateContextId else null)
            }
            tabController.loadUrl(next, url)
        } else {
            tabController.loadUrl(active, url)
        }
        sidebarDirty = true
        refreshChrome()
    }

    private fun toggleDesktopMode() {
        val tab = tabController.activeTab()?.takeIf { !it.isHome && !it.isSettings } ?: return
        tab.desktopMode = !tab.desktopMode
        tab.engine.setDesktopMode(tab.desktopMode)
        refreshChrome()
    }

    private fun toggleInspector() {
        val tab = tabController.activeTab()?.takeIf { !it.isHome && !it.isSettings } ?: return
        tab.inspectEnabled = !tab.inspectEnabled
        tab.engine.setInspector(tab.inspectEnabled)
        refreshChrome()
    }

    private fun holdClearTab(id: Long) {
        val tab = tabController.tabs.firstOrNull { it.id == id } ?: return
        val host = Urls.hostOf(tab.url)
        if (host.isNullOrBlank()) {
            closeTab(id)
            return
        }
        runCatching {
            val flags = org.mozilla.geckoview.StorageController.ClearFlags.COOKIES or
                org.mozilla.geckoview.StorageController.ClearFlags.DOM_STORAGES or
                org.mozilla.geckoview.StorageController.ClearFlags.ALL_CACHES
            CrowRuntime.get(this).storageController.clearDataFromHost(host, flags)
        }
        Urls.originOf(tab.url)?.let { origin ->
            settings.sitePermissions = Permissions.resetSite(settings.sitePermissions, origin)
        }
        overlay.toast("Site data cleared")
        closeTab(id)
    }

    // ---- Shell layout ----

    private val sidebarDocked: Boolean
        get() = shellLayout == ShellLayout.TABLET_LANDSCAPE && !fullScreen

    private fun computeShellLayout(): ShellLayout {
        val config = resources.configuration
        return TabletLayoutPolicy.layout(
            windowWidthDp = config.screenWidthDp,
            windowHeightDp = config.screenHeightDp,
            smallestWidthDp = config.smallestScreenWidthDp,
        )
    }

    /**
     * Applies the automatic shell layout. On a landscape tablet the sidebar
     * docks beside the main column and the main column leaves room for it;
     * everywhere else the sidebar stays a drawer.
     */
    private fun applyShellLayout() {
        if (!::mainColumn.isInitialized || !::sidebar.isInitialized) return
        shellLayout = computeShellLayout()
        val docked = sidebarDocked
        val widthDp = TabletLayoutPolicy.dockedSidebarWidthDp(resources.configuration.screenWidthDp)
        val occupied = if (docked) dp(widthDp + SidebarView.DRAWER_MARGIN_DP * 2) else 0
        val left = if (docked && settings.sidebarSide == SidebarSide.LEFT) occupied else 0
        val right = if (docked && settings.sidebarSide == SidebarSide.RIGHT) occupied else 0
        val params = mainColumn.layoutParams as? FrameLayout.LayoutParams
        if (params != null && (params.leftMargin != left || params.rightMargin != right)) {
            params.leftMargin = left
            params.rightMargin = right
            mainColumn.layoutParams = params
        }
        sidebar.setDocked(docked)
        if (docked) sidebarDirty = true
    }

    // ---- Sidebar ----

    private fun toggleSidebar() {
        if (sidebarDocked) return
        if (sidebar.isOpen) {
            sidebar.close()
        } else {
            dismissAddress()
            hideKeyboard(currentFocus ?: window.decorView)
            sidebarDirty = true
            refreshSidebarData()
            sidebar.show()
            refreshChrome()
        }
    }

    private fun refreshSidebarData() {
        sidebarDirty = false
        val tabs = tabController.tabs.map { tab ->
            SidebarTab(
                id = tab.id,
                title = tab.title.ifBlank { if (tab.isSettings) "Settings" else getString(R.string.new_tab_title) },
                url = tab.url,
                isPrivate = tab.isPrivate,
                isHome = tab.isHome,
                isSettings = tab.isSettings,
                pinned = tab.pinned,
                folderId = tab.folderId,
            )
        }
        sidebar.refresh(
            tabs = tabs,
            folders = folders,
            activeId = tabController.activeTab()?.id,
            side = settings.sidebarSide,
            compact = settings.compactTabs,
            docked = sidebarDocked,
        )
    }

    override fun sidebarSelectTab(id: Long) = selectTab(id)

    override fun sidebarCloseTab(id: Long) = closeTab(id)

    override fun sidebarHoldClearTab(id: Long) = holdClearTab(id)

    override fun sidebarTabActions(id: Long) {
        if (sidebar.isOpen) sidebar.close()
        showTabActionsSheet(id)
    }

    override fun sidebarNewTab() = newTab(false)

    override fun sidebarNewPrivateTab() = newTab(true)

    override fun sidebarOpenBookmarks() {
        if (sidebar.isOpen) sidebar.close()
        showBookmarks(null)
    }

    override fun sidebarOpenHistory() {
        if (sidebar.isOpen) sidebar.close()
        showHistory()
    }

    override fun sidebarOpenDownloads() {
        if (sidebar.isOpen) sidebar.close()
        showDownloads()
    }

    override fun sidebarOpenSettings() {
        if (sidebar.isOpen) sidebar.close()
        openSettings()
    }

    override fun sidebarToggleFolder(id: Long) {
        folders = folders.map { if (it.id == id) it.copy(collapsed = !it.collapsed) else it }
        sidebarDirty = true
        refreshChrome()
    }

    override fun sidebarClosed() {
        refreshChrome()
    }

    // ---- Address bar and suggestions ----

    private fun onPillAction() {
        if (addressFocused) {
            updatingAddress = true
            addressInput.setText("")
            updatingAddress = false
            hideSuggestions()
            return
        }
        val tab = tabController.activeTab()?.takeIf { !it.isHome && !it.isSettings } ?: return
        if (tab.loading) {
            tab.engine.stopLoading()
            tab.loading = false
            tab.progress = null
        } else {
            tab.engine.reload()
        }
        refreshChrome()
    }

    private fun onAddressFocusChanged(focused: Boolean) {
        if (updatingAddress) return
        if (focused) {
            addressFocused = true
            val active = tabController.activeTab()
            val full = active?.url?.takeIf { active != null && !active.isHome && !active.isSettings && it.isNotBlank() }.orEmpty()
            updatingAddress = true
            addressInput.setText(full)
            addressInput.setSelection(full.length)
            updatingAddress = false
            remoteForQuery = null
            remoteTerms = emptyList()
            hideSuggestions()
            refreshChrome()
        } else {
            addressFocused = false
            hideSuggestions()
            updatingAddress = true
            addressInput.setText("")
            updatingAddress = false
            refreshChrome()
        }
    }

    private fun submitAddress() {
        val raw = addressInput.text.toString()
        if (raw.isBlank()) return
        val target = NavigationResolver.resolve(raw, settings.engineChoice, settings.customEngines) ?: return
        val active = tabController.activeTab() ?: return
        hideKeyboard(addressInput)
        addressFocused = false
        addressInput.clearFocus()
        hideSuggestions()
        updatingAddress = true
        addressInput.setText("")
        updatingAddress = false
        tabController.loadUrl(active, target)
        sidebarDirty = true
        refreshChrome()
    }

    private fun dismissAddress() {
        hideSuggestions()
        if (addressInput.hasFocus() || addressFocused) {
            hideKeyboard(addressInput)
            addressFocused = false
            addressInput.clearFocus()
        }
    }

    private fun suggestionsShowing(): Boolean =
        ::suggestionsHost.isInitialized && suggestionsHost.visibility == View.VISIBLE

    private fun onAddressTyped(query: String) {
        suggestHandler.removeCallbacksAndMessages(null)
        suggestGeneration++
        val generation = suggestGeneration
        val clean = query.trim()
        if (clean.isEmpty()) {
            hideSuggestions()
            return
        }
        val cachedRemote = if (remoteForQuery == clean) remoteTerms else emptyList()
        renderSuggestions(clean, cachedRemote)
        if (!settings.searchSuggestions || !Suggestions.shouldFetchRemote(clean)) return
        val endpoint = Suggestions.suggestEndpoint(settings.engineChoice, clean) ?: return
        suggestHandler.postDelayed({
            if (!addressFocused || generation != suggestGeneration) return@postDelayed
            Thread {
                val terms = fetchSuggestions(endpoint)
                mainHandler.post {
                    if (generation != suggestGeneration || !addressFocused) return@post
                    if (addressInput.text.toString().trim() != clean) return@post
                    remoteForQuery = clean
                    remoteTerms = terms
                    renderSuggestions(clean, terms)
                }
            }.start()
        }, 180L)
    }

    private fun fetchSuggestions(endpoint: String): List<String> {
        if (!endpoint.startsWith("https://", true)) return emptyList()
        var connection: HttpsURLConnection? = null
        return try {
            connection = URL(endpoint).openConnection() as HttpsURLConnection
            connection.connectTimeout = 4_000
            connection.readTimeout = 4_000
            connection.instanceFollowRedirects = false
            connection.useCaches = false
            connection.setRequestProperty("User-Agent", "Crow-Browser")
            connection.setRequestProperty("Accept", "application/json")
            if (connection.responseCode != 200) return emptyList()
            val body = connection.inputStream.use { input ->
                val out = ByteArrayOutputStream()
                val buffer = ByteArray(8_192)
                var total = 0
                while (true) {
                    val read = input.read(buffer)
                    if (read < 0) break
                    total += read
                    if (total > 64_000) return emptyList()
                    out.write(buffer, 0, read)
                }
                out.toString(Charsets.UTF_8.name())
            }
            Suggestions.parseOpenSearch(body)
        } catch (_: Exception) {
            emptyList()
        } finally {
            connection?.disconnect()
        }
    }

    private fun renderSuggestions(query: String, remote: List<String>) {
        val label = settings.engineChoice.label(settings.customEngines)
        val items = ArrayList<SuggestionItem>()
        items.add(SuggestionItem(SuggestionKind.SEARCH, "Search for “$query”", "Search with $label", query))
        items.addAll(
            Suggestions.build(
                rawQuery = query,
                bookmarks = bookmarksStore.all(),
                history = historyStore.all(),
                remoteSuggestions = remote,
                engineLabel = label,
                maxItems = 7,
            ),
        )
        suggestionsCard.removeAllViews()
        items.forEach { item ->
            val icon = when (item.kind) {
                SuggestionKind.BOOKMARK -> CrowIcon.STAR
                SuggestionKind.HISTORY -> CrowIcon.CLOCK
                SuggestionKind.SEARCH -> CrowIcon.SEARCH
            }
            val row = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                gravity = Gravity.CENTER_VERTICAL
                minimumHeight = dp(48)
                setPadding(dp(13), dp(6), dp(13), dp(6))
                background = rippleOnly(dpF(10))
                isClickable = true
                isFocusable = true
                setOnClickListener { pickSuggestion(item) }
            }
            row.addView(
                CrowIconView(this, icon, CrowPalette.MUTED),
                LinearLayout.LayoutParams(dp(18), dp(18)).apply { marginEnd = dp(12) },
            )
            val texts = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
            texts.addView(
                crowText(this@BrowserActivity, item.label, 13.5f, CrowPalette.TEXT).apply {
                    maxLines = 1
                    ellipsize = android.text.TextUtils.TruncateAt.END
                },
            )
            texts.addView(
                crowText(this@BrowserActivity, item.subtitle, 11f, CrowPalette.FAINT).apply {
                    maxLines = 1
                    ellipsize = android.text.TextUtils.TruncateAt.END
                    setPadding(0, dp(2), 0, 0)
                },
            )
            row.addView(texts, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            suggestionsCard.addView(row, LinearLayout.LayoutParams(MATCH, ViewGroup.LayoutParams.WRAP_CONTENT))
        }
        suggestionsHost.visibility = View.VISIBLE
        positionSuggestions()
    }

    private fun positionSuggestions() {
        if (!::suggestionsCard.isInitialized || !::header.isInitialized) return
        val params = suggestionsCard.layoutParams as? FrameLayout.LayoutParams ?: return
        var left = dp(8)
        var right = dp(8)
        if (sidebarDocked) {
            val widthDp = TabletLayoutPolicy.dockedSidebarWidthDp(resources.configuration.screenWidthDp)
            val occupied = dp(widthDp + SidebarView.DRAWER_MARGIN_DP * 2)
            if (settings.sidebarSide == SidebarSide.LEFT) left += occupied else right += occupied
        }
        params.topMargin = header.bottom + dp(3)
        params.leftMargin = left
        params.rightMargin = right
        suggestionsCard.layoutParams = params
    }

    private fun pickSuggestion(item: SuggestionItem) {
        if (item.kind == SuggestionKind.SEARCH) {
            updatingAddress = true
            addressInput.setText(item.target)
            addressInput.setSelection(item.target.length)
            updatingAddress = false
            submitAddress()
            return
        }
        val active = tabController.activeTab() ?: return
        hideKeyboard(addressInput)
        addressFocused = false
        addressInput.clearFocus()
        hideSuggestions()
        tabController.loadUrl(active, item.target)
        sidebarDirty = true
        refreshChrome()
    }

    private fun hideSuggestions() {
        suggestGeneration++
        suggestHandler.removeCallbacksAndMessages(null)
        if (::suggestionsHost.isInitialized) {
            suggestionsHost.visibility = View.GONE
            suggestionsCard.removeAllViews()
        }
    }

    // ---- Chrome refresh ----

    private fun refreshChrome() {
        if (!::tabController.isInitialized || !::overlay.isInitialized || !::header.isInitialized) return
        val active = tabController.activeTab()
        header.visibility = if (fullScreen) View.GONE else View.VISIBLE
        sidebarButton.visibility = if (settings.sidebarVisible && !sidebarDocked) View.VISIBLE else View.GONE

        if (!addressFocused) {
            val display = when {
                active == null -> ""
                active.isSettings || active.isHome -> ""
                else -> Urls.compactAddress(active.url)
            }
            if (addressInput.text.toString() != display) {
                updatingAddress = true
                addressInput.setText(display)
                updatingAddress = false
            }
            addressPill.background = roundedDrawable(CrowPalette.FIELD, CrowPalette.FIELD_BORDER, dpF(12))
        } else {
            addressPill.background = roundedDrawable(CrowPalette.FIELD, CrowPalette.FIELD_FOCUS, dpF(12))
        }

        val pageTab = active?.takeIf { !it.isHome && !it.isSettings && it.url.isNotBlank() }
        val showSite = !addressFocused && pageTab != null &&
            (pageTab.url.startsWith("https://", true) || pageTab.url.startsWith("http://", true))
        if (showSite && pageTab != null) {
            engineBadge.visibility = View.GONE
            siteFavicon.visibility = View.VISIBLE
            val url = pageTab.url
            if (faviconUrlInPill != url) {
                faviconUrlInPill = url
                val host = Urls.hostOf(url)
                val title = pageTab.title
                val cached = faviconStore.cached(url)
                siteFavicon.show(cached, host, title)
                if (cached == null) {
                    faviconStore.request(url) { bitmap ->
                        if (faviconUrlInPill == url) siteFavicon.show(bitmap, host, title)
                    }
                }
            }
        } else {
            faviconUrlInPill = null
            engineBadge.visibility = View.VISIBLE
            siteFavicon.visibility = View.GONE
            val choice = settings.engineChoice
            engineBadge.setChoice(choice, choice.label(settings.customEngines))
        }

        when {
            addressFocused -> {
                pillAction.setIcon(CrowIcon.CLOSE)
                pillAction.contentDescription = "Clear address"
                pillAction.isEnabled = true
            }
            active != null && !active.isHome && !active.isSettings -> {
                pillAction.setIcon(CrowIcon.RELOAD)
                pillAction.contentDescription = "Reload"
                pillAction.isEnabled = true
            }
            else -> {
                pillAction.setIcon(CrowIcon.RELOAD)
                pillAction.isEnabled = false
            }
        }

        progressBar.progress = if (active != null && !active.isHome && !active.isSettings && active.loading) {
            active.progress ?: 0.06f
        } else {
            null
        }

        if (!findOpen) {
            findBar.visibility = View.GONE
        } else if (active?.hasPage == true) {
            findBar.visibility = View.VISIBLE
        } else {
            findOpen = false
            findQuery = ""
            findBar.visibility = View.GONE
        }

        if (bookmarksBarDirty) {
            bookmarksBarDirty = false
            val visible = settings.bookmarksBarVisible && bookmarksBar.refresh(bookmarksStore)
            bookmarksBar.visibility = if (visible) View.VISIBLE else View.GONE
        }
        if (suggestionsShowing()) {
            positionSuggestions()
            suggestionsHost.translationY = 0f
        }
        if (sidebarDirty) refreshSidebarData()
    }

    private fun refreshHomeViews() {
        if (!::tabController.isInitialized) return
        tabController.tabs.forEach { it.homeView.refresh() }
    }

    private fun refreshSettingsViews() {
        if (!::tabController.isInitialized) return
        tabController.tabs.forEach { if (it.isSettings) it.settingsView.refresh() }
    }

    private fun onBookmarksChanged() {
        bookmarksBarDirty = true
        refreshHomeViews()
        refreshChrome()
    }

    private fun onHistoryChanged() {
        refreshHomeViews()
        refreshChrome()
    }

    private fun onEngineChanged() {
        refreshHomeViews()
        refreshSettingsViews()
        refreshChrome()
    }

    private fun applyTheme(mode: ThemeMode) {
        settings.themeMode = mode
        CrowPalette.apply(mode)
        fullScreen = false
        configureSystemBars()
        if (!::tabController.isInitialized) {
            setContentView(createShell())
            return
        }
        tabController.tabs.forEach { tab ->
            tab.container.removeView(tab.homeView)
            tab.container.removeView(tab.settingsView)
            tab.homeView = HomePage(this, tab.isPrivate, this).apply {
                visibility = if (tab.isHome) View.VISIBLE else View.GONE
            }
            tab.settingsView = SettingsView(this, this).apply {
                visibility = if (tab.isSettings) View.VISIBLE else View.GONE
            }
            tab.container.addView(tab.homeView, 0, FrameLayout.LayoutParams(MATCH, MATCH))
            tab.container.addView(tab.settingsView, 1, FrameLayout.LayoutParams(MATCH, MATCH))
        }
        addressFocused = false
        findOpen = false
        setContentView(createShell())
        configureSystemBars()
        sidebarDirty = true
        bookmarksBarDirty = true
        refreshChrome()
        ViewCompat.requestApplyInsets(root)
    }

    // ---- Settings host ----

    override fun settingsVersionName(): String =
        runCatching { packageManager.getPackageInfo(packageName, 0).versionName }.getOrNull() ?: "0.1.36"

    override fun settingsThemeChanged() = applyTheme(settings.themeMode)

    override fun settingsPrivacyChanged() {
        applyPrivacyToEngine()
        refreshChrome()
    }

    override fun settingsEngineChanged() = onEngineChanged()

    override fun settingsPermissionsChanged() {
        refreshChrome()
    }

    override fun settingsSidebarChanged() {
        sidebarDirty = true
        bookmarksBarDirty = true
        if (!settings.sidebarVisible && sidebar.isOpen) sidebar.close()
        applyShellLayout()
        refreshChrome()
    }

    override fun settingsShowEnginePicker() = showEnginePicker()

    override fun settingsShowClearData() = showClearDataSheet()

    override fun settingsShowBookmarks() = showBookmarks(null)

    override fun settingsOpenNotificationSettings() {
        val intent = Intent(AndroidSettings.ACTION_APP_NOTIFICATION_SETTINGS)
            .putExtra(AndroidSettings.EXTRA_APP_PACKAGE, packageName)
        try {
            startActivity(intent)
        } catch (_: ActivityNotFoundException) {
            overlay.toast(getString(R.string.no_external_app))
        }
    }

    override fun settingsToast(message: String) = overlay.toast(message)

    override fun settingsTrackerCount(): Long = AdTrackerBlocker.blocksThisSession()

    // ---- Home host ----

    override fun homeOpen(input: String) = navigateActive(input)

    override fun homePickEngine() = showEnginePicker()

    override fun homeOpenTile(tile: HomeTile) = openUrlInActiveTab(tile.url)

    override fun homeTileActions(tile: HomeTile) {
        overlay.showSheet(
            title = Urls.hostOf(tile.url) ?: Urls.compactAddress(tile.url),
            subtitle = tile.url.take(140),
        ) { column ->
            column.addView(overlay.sheetRow("Open", CrowIcon.EXTERNAL) {
                overlay.dismissSheet(notify = false)
                openUrlInActiveTab(tile.url)
            })
            column.addView(overlay.sheetRow("Open in new tab", CrowIcon.PLUS) {
                overlay.dismissSheet(notify = false)
                tabController.activeTab()?.let { openUrlInNewTab(it, tile.url) }
            })
            if (tile.bookmarkId != null) {
                column.addView(overlay.sheetDivider())
                column.addView(overlay.sheetRow("Remove bookmark", CrowIcon.TRASH, danger = true) {
                    overlay.dismissSheet(notify = false)
                    bookmarksStore.remove(tile.bookmarkId)
                    onBookmarksChanged()
                })
            } else if (tile.historyIds.isNotEmpty()) {
                column.addView(overlay.sheetDivider())
                column.addView(overlay.sheetRow("Forget this site", CrowIcon.TRASH, danger = true) {
                    overlay.dismissSheet(notify = false)
                    historyStore.delete(tile.historyIds)
                    onHistoryChanged()
                })
            }
        }
    }

    override fun homeOpenBookmarks() = showBookmarks(null)

    override fun homeHistoryStore(): HistoryStore = historyStore

    override fun homeBookmarksStore(): BookmarksStore = bookmarksStore

    override fun homeFaviconStore(): FaviconStore = faviconStore

    override fun homeEngineChoice(): EngineChoice = settings.engineChoice

    override fun homeEngineLabel(): String = settings.engineChoice.label(settings.customEngines)

    // ---- Sheets and dialogs ----

    private fun openSettings() {
        val tab = tabController.activeTab() ?: return
        if (tab.isSettings) return
        dismissAddress()
        hideKeyboard(currentFocus ?: window.decorView)
        tabController.showSettings(tab)
        sidebarDirty = true
        refreshChrome()
    }

    private fun closeSettings() {
        val tab = tabController.activeTab() ?: return
        tabController.dismissSettings(tab)
        refreshChrome()
    }

    private fun showHistory() {
        dismissAddress()
        hideKeyboard(currentFocus ?: window.decorView)
        HistorySheet(
            context = this,
            overlay = overlay,
            store = historyStore,
            faviconStore = faviconStore,
            onOpen = { url -> openUrlInActiveTab(url) },
            onChanged = { onHistoryChanged() },
        ).show()
    }

    private fun showDownloads() {
        dismissAddress()
        hideKeyboard(currentFocus ?: window.decorView)
        val sheet = DownloadsSheet(
            context = this,
            overlay = overlay,
            coordinator = downloads,
            store = downloadStore,
            settings = settings,
            onOpenFile = { record ->
                if (!openDownloadedFile(this, record)) overlay.toast(getString(R.string.downloads_open_failed))
            },
            onDismissed = {
                downloadsSheet = null
                refreshChrome()
            },
        )
        downloadsSheet = sheet
        sheet.show()
    }

    private fun showBookmarks(initialFolder: String?) {
        dismissAddress()
        hideKeyboard(currentFocus ?: window.decorView)
        bookmarksManager.show(initialFolder)
    }

    private fun showTabActionsSheet(id: Long) {
        val tab = tabController.tabs.firstOrNull { it.id == id } ?: return
        val index = tabController.tabs.indexOfFirst { it.id == id }
        val title = tab.title.ifBlank {
            if (tab.isHome) getString(R.string.new_tab_title) else Urls.compactAddress(tab.url).ifBlank { "Tab" }
        }
        overlay.showSheet(title = title, subtitle = if (tab.hasPage) tab.url.take(140) else null) { column ->
            fun act(label: String, icon: CrowIcon, enabled: Boolean = true, danger: Boolean = false, action: () -> Unit) {
                column.addView(overlay.sheetRow(label, icon, enabled = enabled, danger = danger) {
                    overlay.dismissSheet(notify = false)
                    action()
                })
            }
            if (tab.hasPage) act("Reload", CrowIcon.RELOAD) { tab.engine.reload() }
            act("Duplicate", CrowIcon.COPY) { duplicateTab(tab) }
            act(if (tab.pinned) "Unpin tab" else "Pin tab", CrowIcon.PIN) {
                tab.pinned = !tab.pinned
                if (tab.pinned) tab.folderId = null
                sidebarDirty = true
                refreshChrome()
            }
            act("Move up", CrowIcon.ARROW_UP, enabled = index > 0) {
                if (tabController.moveTab(tab.id, -1)) {
                    sidebarDirty = true
                    refreshChrome()
                }
            }
            act("Move down", CrowIcon.ARROW_DOWN, enabled = index < tabController.tabs.lastIndex) {
                if (tabController.moveTab(tab.id, 1)) {
                    sidebarDirty = true
                    refreshChrome()
                }
            }
            act("Move to folder…", CrowIcon.FOLDER) { showMoveToFolderSheet(tab) }
            act("New folder…", CrowIcon.PLUS) { promptNewFolder(tab) }
            if (tab.hasPage) act("Save as PDF", CrowIcon.PRINT) { printTab(tab) }
            column.addView(overlay.sheetDivider())
            act("Close tab", CrowIcon.CLOSE, danger = true) { closeTab(tab.id) }
            act("Close other tabs", CrowIcon.CLOSE, enabled = tabController.tabs.size > 1, danger = true) {
                closeOtherTabs(tab.id)
            }
            act("Close tabs to the right", CrowIcon.CLOSE, enabled = index < tabController.tabs.lastIndex, danger = true) {
                closeTabsToRight(tab.id)
            }
        }
    }

    private fun showMoveToFolderSheet(tab: BrowserTab) {
        overlay.showSheet(title = "Move to folder", subtitle = tab.title.take(80)) { column ->
            fun pick(folderId: Long?) {
                tab.folderId = folderId
                if (folderId != null) tab.pinned = false
                overlay.dismissSheet(notify = false)
                sidebarDirty = true
                refreshChrome()
            }
            column.addView(overlay.sheetRow("No folder", CrowIcon.FOLDER, checked = tab.folderId == null) { pick(null) })
            folders.forEach { folder ->
                column.addView(overlay.sheetRow(folder.name, CrowIcon.FOLDER, checked = tab.folderId == folder.id) {
                    pick(folder.id)
                })
            }
            column.addView(overlay.sheetDivider())
            column.addView(overlay.sheetRow("New folder…", CrowIcon.PLUS) {
                overlay.dismissSheet(notify = false)
                promptNewFolder(tab)
            })
            column.addView(View(this), LinearLayout.LayoutParams(1, dp(8)))
        }
    }

    private fun promptNewFolder(tab: BrowserTab) {
        overlay.showDialog(
            title = "New folder",
            message = "Name the folder. The tab moves into it.",
            fields = listOf(CrowField(hint = "Folder name", label = "Folder name", allowEmpty = false)),
            buttons = listOf(
                CrowDialogButton("Create", CrowButtonStyle.PRIMARY) { values ->
                    val name = values[0].trim().take(40)
                    if (name.isNotEmpty()) {
                        val id = (folders.maxOfOrNull { it.id } ?: 0L) + 1L
                        folders = folders + TabFolder(id = id, name = name)
                        tab.folderId = id
                        tab.pinned = false
                        sidebarDirty = true
                        refreshChrome()
                    }
                },
            ),
            validate = { values ->
                val name = values[0].trim()
                when {
                    name.isEmpty() -> "Enter a folder name."
                    folders.any { it.name.equals(name, ignoreCase = true) } -> "A folder with this name already exists."
                    else -> null
                }
            },
        )
    }

    private fun showOverflowSheet() {
        val active = tabController.activeTab()
        dismissAddress()
        hideKeyboard(currentFocus ?: window.decorView)
        val pageTab = active?.takeIf { !it.isHome && !it.isSettings }
        overlay.showSheet(
            title = "Crow",
            subtitle = when {
                active == null -> null
                active.isSettings -> "Settings"
                active.isHome -> if (active.isPrivate) "Private tab" else "New tab"
                else -> Urls.compactAddress(active.url)
            },
        ) { column ->
            fun act(label: String, icon: CrowIcon, subtitle: String? = null, trailing: String? = null, checked: Boolean = false, enabled: Boolean = true, danger: Boolean = false, action: () -> Unit) {
                column.addView(overlay.sheetRow(label, icon, subtitle = subtitle, trailing = trailing, checked = checked, enabled = enabled, danger = danger) {
                    overlay.dismissSheet(notify = false)
                    action()
                })
            }
            if (pageTab != null) {
                val bookmarked = bookmarksStore.isBookmarked(pageTab.url)
                act(
                    if (bookmarked) "Remove bookmark" else "Add bookmark",
                    if (bookmarked) CrowIcon.STAR_FILLED else CrowIcon.STAR,
                ) { toggleBookmarkActive() }
                act("Find in page", CrowIcon.SEARCH) { showFind() }
                act("Desktop site", CrowIcon.DESKTOP, checked = pageTab.desktopMode) { toggleDesktopMode() }
                act(
                    "Inspect element",
                    CrowIcon.CODE,
                    subtitle = if (inspectAvailable) null else "Not ready for this page",
                    checked = pageTab.inspectEnabled,
                    enabled = inspectAvailable,
                ) { toggleInspector() }
                act("Share", CrowIcon.SHARE) { shareActivePage() }
                act("Save as PDF", CrowIcon.PRINT) { printTab(pageTab) }
                column.addView(overlay.sheetDivider())
            } else if (active?.isSettings == true) {
                act("Close settings", CrowIcon.CHEVRON_LEFT) { closeSettings() }
                column.addView(overlay.sheetDivider())
            }
            act("Tabs", CrowIcon.SIDEBAR, trailing = tabController.tabs.size.toString()) {
                sidebarDirty = true
                refreshSidebarData()
                sidebar.show()
            }
            act("New tab", CrowIcon.PLUS) { newTab(false) }
            act("New private tab", CrowIcon.SHIELD) { newTab(true) }
            if (recentlyClosed.isNotEmpty()) {
                act(
                    "Reopen closed tab",
                    CrowIcon.RELOAD,
                    subtitle = recentlyClosed.last().title.take(60),
                ) { reopenClosedTab() }
            }
            if (SessionPlan.hasRestorableTabs(sessionStore.lastSession.tabs)) {
                act("Restore previous session", CrowIcon.CLOCK) { restoreLastSession() }
            }
            column.addView(overlay.sheetDivider())
            act("Bookmarks", CrowIcon.BOOKMARK) { showBookmarks(null) }
            act("History", CrowIcon.CLOCK) { showHistory() }
            act("Downloads", CrowIcon.DOWNLOAD) { showDownloads() }
            column.addView(overlay.sheetDivider())
            act("Settings", CrowIcon.SETTINGS) { openSettings() }
            column.addView(View(this), LinearLayout.LayoutParams(1, dp(8)))
        }
    }

    private fun toggleBookmarkActive() {
        val tab = tabController.activeTab()?.takeIf { !it.isHome && !it.isSettings } ?: return
        if (tab.url.isBlank()) return
        val existing = bookmarksStore.bookmarkForUrl(tab.url)
        if (existing != null) {
            bookmarksStore.remove(existing.id)
            overlay.toast(getString(R.string.bookmark_removed))
        } else {
            bookmarksStore.add(tab.url, tab.title.ifBlank { Urls.compactAddress(tab.url) }, createdAt = System.currentTimeMillis())
            overlay.toast(getString(R.string.bookmark_added))
        }
        onBookmarksChanged()
    }

    private fun shareActivePage() {
        val tab = tabController.activeTab() ?: return
        val url = tab.url.takeIf { it.isNotBlank() } ?: return
        val send = Intent(Intent.ACTION_SEND).apply {
            type = "text/plain"
            putExtra(Intent.EXTRA_TEXT, url)
        }
        try {
            startActivity(Intent.createChooser(send, getString(R.string.share_page)))
        } catch (_: Exception) {
            overlay.toast(getString(R.string.no_external_app))
        }
    }

    private fun showEnginePicker() {
        dismissAddress()
        overlay.showSheet(title = "Search engine", subtitle = "Used for searches from the address bar.") { column ->
            fun pick(choice: EngineChoice) {
                settings.setEngineChoice(choice)
                overlay.dismissSheet(notify = false)
                onEngineChanged()
            }
            val custom = settings.customEngines
            val choices = SearchEngine.entries.map { EngineChoice.Builtin(it) } +
                custom.map { EngineChoice.Custom(it.id) }
            val selected = settings.engineChoice
            choices.forEach { choice ->
                val label = choice.label(custom)
                val isSelected = choice.key() == selected.key()
                val row = LinearLayout(this).apply {
                    orientation = LinearLayout.HORIZONTAL
                    gravity = Gravity.CENTER_VERTICAL
                    minimumHeight = dp(50)
                    setPadding(dp(16), dp(7), dp(14), dp(7))
                    background = rippleOnly(dpF(10))
                    isClickable = true
                    isFocusable = true
                    setOnClickListener { pick(choice) }
                }
                val badge = CrowEngineBadge(this)
                badge.setChoice(choice, label)
                row.addView(badge, LinearLayout.LayoutParams(dp(30), dp(30)))
                row.addView(
                    crowText(this@BrowserActivity, label, 14f, CrowPalette.TEXT).apply {
                        setPadding(dp(12), 0, 0, 0)
                    },
                    LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f),
                )
                if (isSelected) {
                    row.addView(
                        CrowIconView(this@BrowserActivity, CrowIcon.CHECK, CrowPalette.BLUE),
                        LinearLayout.LayoutParams(dp(20), dp(20)),
                    )
                }
                column.addView(row, LinearLayout.LayoutParams(MATCH, ViewGroup.LayoutParams.WRAP_CONTENT))
            }
            column.addView(overlay.sheetDivider())
            column.addView(overlay.sheetRow("Add search engine", CrowIcon.PLUS, subtitle = "Use %s or {query} in the search URL.") {
                overlay.dismissSheet(notify = false)
                showAddEngineDialog()
            })
            column.addView(View(this), LinearLayout.LayoutParams(1, dp(8)))
        }
    }

    private fun showAddEngineDialog() {
        overlay.showDialog(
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
                    val result = settings.addCustomEngine(values[0], values[1])
                    if (result.second == null) {
                        onEngineChanged()
                        overlay.toast("Search engine added")
                    } else {
                        overlay.toast(result.second.orEmpty())
                    }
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

    private fun showClearDataSheet() {
        var clearHistory = true
        var clearCookies = true
        var clearCache = true
        var armed = false
        var deleteButton: TextView? = null
        var confirmNote: TextView? = null
        overlay.showSheet(title = getString(R.string.clear_data_title), subtitle = "Choose what to delete.") { column ->
            fun switchRow(title: String, subtitle: String, initial: Boolean, onChange: (Boolean) -> Unit): View {
                val row = LinearLayout(this).apply {
                    orientation = LinearLayout.HORIZONTAL
                    gravity = Gravity.CENTER_VERTICAL
                    setPadding(dp(18), dp(9), dp(18), dp(9))
                }
                val texts = LinearLayout(this).apply {
                    orientation = LinearLayout.VERTICAL
                    layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
                }
                texts.addView(crowText(this@BrowserActivity, title, 13.5f, CrowPalette.TEXT))
                if (subtitle.isNotBlank()) {
                    texts.addView(crowText(this@BrowserActivity, subtitle, 11f, CrowPalette.MUTED).apply {
                        setPadding(0, dp(2), 0, 0)
                    })
                }
                row.addView(texts)
                val toggle = CrowSwitch(this@BrowserActivity, initial).apply {
                    contentDescription = title
                    onChanged = onChange
                }
                row.addView(toggle, LinearLayout.LayoutParams(dp(42), dp(28)).apply { marginStart = dp(12) })
                row.isClickable = true
                row.setOnClickListener { toggle.checked = !toggle.checked }
                return row
            }
            column.addView(switchRow(getString(R.string.clear_data_history), "", clearHistory) { clearHistory = it })
            column.addView(switchRow(getString(R.string.clear_data_cookies), "", clearCookies) { clearCookies = it })
            column.addView(switchRow(getString(R.string.clear_data_cache), "", clearCache) { clearCache = it })
            confirmNote = crowText(this, getString(R.string.clear_data_confirm), 11.5f, CrowPalette.MUTED).apply {
                visibility = View.GONE
                setPadding(dp(18), dp(8), dp(18), 0)
                setLineSpacing(dpF(2f), 1f)
            }
            column.addView(confirmNote)
            deleteButton = crowText(this, getString(R.string.clear_data_delete), 14f, CrowPalette.ON_ACCENT, bold = true).apply {
                gravity = Gravity.CENTER
                setPadding(0, dp(12), 0, dp(12))
                background = rippleDrawable(CrowPalette.ACCENT, Color.TRANSPARENT, dpF(12), alphaColor(CrowPalette.ON_ACCENT, 40))
                crowPressable {
                    if (!armed) {
                        armed = true
                        confirmNote?.visibility = View.VISIBLE
                        text = getString(R.string.clear_data_confirm_delete)
                        return@crowPressable
                    }
                    if (clearHistory) historyStore.clear()
                    if (clearCookies || clearCache) CrowRuntime.clearBrowsingData(this@BrowserActivity, clearCookies, clearCache)
                    this@BrowserActivity.overlay.dismissSheet(notify = false)
                    this@BrowserActivity.overlay.toast(getString(R.string.clear_data_done))
                    onHistoryChanged()
                    refreshChrome()
                }
            }
            column.addView(deleteButton, LinearLayout.LayoutParams(MATCH, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                setMargins(dp(16), dp(10), dp(16), dp(10))
            })
        }
    }

    private fun showWebContextMenu(tab: BrowserTab, target: WebContextMenuTarget) {
        val href = target.href
        val src = target.src
        val primary = target.primaryUrl.orEmpty()
        val kindLabel = when (target.kind) {
            WebMediaKind.LINK -> getString(R.string.context_menu_link)
            WebMediaKind.IMAGE -> getString(R.string.context_menu_image)
            WebMediaKind.VIDEO -> getString(R.string.context_menu_video)
            WebMediaKind.AUDIO -> getString(R.string.context_menu_audio)
        }
        fun downloadable(url: String): Boolean =
            url.startsWith("http", true) || url.startsWith("blob", true) || url.startsWith("data", true)
        fun mediaLabel(): String = if (target.kind == WebMediaKind.IMAGE) getString(R.string.open_image) else getString(R.string.open_media)
        fun mediaNewTabLabel(): String = if (target.kind == WebMediaKind.IMAGE) getString(R.string.open_image_new_tab) else getString(R.string.open_media_new_tab)
        fun downloadLabel(): String = when (target.kind) {
            WebMediaKind.IMAGE -> getString(R.string.download_image)
            WebMediaKind.VIDEO -> getString(R.string.download_video)
            WebMediaKind.AUDIO -> getString(R.string.download_audio)
            WebMediaKind.LINK -> getString(R.string.download_link)
        }
        fun copyLabel(): String = when (target.kind) {
            WebMediaKind.IMAGE -> getString(R.string.copy_image_address)
            WebMediaKind.VIDEO -> getString(R.string.copy_video_address)
            WebMediaKind.AUDIO -> getString(R.string.copy_audio_address)
            WebMediaKind.LINK -> getString(R.string.copy_link_address)
        }
        dismissAddress()
        overlay.showSheet(title = kindLabel, subtitle = primary.take(140)) { column ->
            fun act(label: String, action: () -> Unit) {
                column.addView(overlay.sheetRow(label) {
                    overlay.dismissSheet(notify = false)
                    action()
                })
            }
            if (!href.isNullOrBlank()) {
                act(getString(R.string.open_link)) { openUrlInActiveTab(href) }
                act(getString(R.string.open_link_new_tab)) { openUrlInNewTab(tab, href) }
                if (!src.isNullOrBlank()) act(mediaLabel()) { openUrlInActiveTab(src) }
                if (downloadable(href) && (target.kind == WebMediaKind.LINK || WebMediaKinds.isDirectMediaUrl(target.kind, href))) {
                    act(getString(R.string.download_link)) {
                        downloadFromContextMenu(tab, WebContextMenuTarget(href, null, WebMediaKind.LINK))
                    }
                }
                act(getString(R.string.copy_link_address)) { copyToClipboard(href) }
            }
            if (!src.isNullOrBlank()) {
                if (src.startsWith("http", true)) {
                    act(mediaNewTabLabel()) { openUrlInNewTab(tab, src) }
                }
                if (downloadable(src)) {
                    act(downloadLabel()) { downloadFromContextMenu(tab, target) }
                }
                act(copyLabel()) { copyToClipboard(src) }
                if (target.kind == WebMediaKind.IMAGE) {
                    act(getString(R.string.copy_image)) { copyImageToClipboard(target) }
                }
                if (href.isNullOrBlank() && src.startsWith("http", true)) {
                    act(mediaLabel()) { openUrlInActiveTab(src) }
                }
            }
            column.addView(View(this), LinearLayout.LayoutParams(1, dp(8)))
        }
    }

    private fun copyToClipboard(text: String) {
        val clipboard = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager ?: return
        clipboard.setPrimaryClip(ClipData.newPlainText(getString(R.string.copy_link_address), text))
        overlay.toast(getString(R.string.copied_to_clipboard))
    }

    private fun copyImageToClipboard(target: WebContextMenuTarget) {
        val url = target.src ?: return
        Thread {
            val bytes = when {
                url.startsWith("data:", true) -> DataUrlParser.parse(url)?.second
                url.startsWith("http", true) -> fetchCappedBytes(url, 15_000_000)
                else -> null
            }
            if (bytes == null) {
                mainHandler.post { overlay.toast(getString(R.string.image_copy_failed)) }
                return@Thread
            }
            val directory = java.io.File(cacheDir, "clipboard").apply { mkdirs() }
            val extension = url.substringBefore('#').substringAfterLast('/').substringAfterLast('.', "")
                .take(5).ifBlank { "jpg" }
            val file = java.io.File(directory, "img-${System.currentTimeMillis()}.$extension")
            try {
                file.writeBytes(bytes)
            } catch (_: Exception) {
                mainHandler.post { overlay.toast(getString(R.string.image_copy_failed)) }
                return@Thread
            }
            mainHandler.post {
                try {
                    val uri = androidx.core.content.FileProvider.getUriForFile(this, "$packageName.files", file)
                    val clipboard = getSystemService(ClipboardManager::class.java)
                    clipboard?.setPrimaryClip(ClipData.newUri(contentResolver, "image", uri))
                    overlay.toast(getString(R.string.image_copied))
                } catch (_: Exception) {
                    overlay.toast(getString(R.string.image_copy_failed))
                }
            }
        }.start()
    }

    private fun fetchCappedBytes(url: String, cap: Int): ByteArray? = try {
        val connection = URL(url).openConnection() as HttpURLConnection
        connection.connectTimeout = 10_000
        connection.readTimeout = 15_000
        connection.instanceFollowRedirects = true
        connection.inputStream.use { stream ->
            val buffer = ByteArrayOutputStream()
            val chunk = ByteArray(32_768)
            var total = 0
            while (true) {
                val read = stream.read(chunk)
                if (read < 0) break
                total += read
                if (total > cap) return null
                buffer.write(chunk, 0, read)
            }
            buffer.toByteArray()
        }
    } catch (_: Exception) {
        null
    }

    // ---- External links ----

    private fun openExternalUri(uri: Uri) {
        if (uri.scheme.equals("intent", true)) {
            val parsedIntent = try {
                Intent.parseUri(uri.toString(), Intent.URI_INTENT_SCHEME)
            } catch (_: Exception) {
                overlay.toast(getString(R.string.link_cannot_open))
                return
            }
            val fallbackUrl = parsedIntent.getStringExtra("browser_fallback_url")
            val target = parsedIntent.data
            if (target == null || !ExternalNavigationPolicy.isSafeIntentTarget(target.scheme)) {
                overlay.toast(getString(R.string.link_cannot_open))
                return
            }
            if (target.scheme.equals("http", true) || target.scheme.equals("https", true)) {
                tabController.activeTab()?.let { tabController.loadUrl(it, target.toString()) }
                return
            }
            val safeIntent = Intent(Intent.ACTION_VIEW, target).addCategory(Intent.CATEGORY_BROWSABLE)
            parsedIntent.`package`?.let(safeIntent::setPackage)
            launchExternalIntent(safeIntent, fallbackUrl)
            return
        }
        val safeIntent = Intent(Intent.ACTION_VIEW, uri).addCategory(Intent.CATEGORY_BROWSABLE)
        launchExternalIntent(safeIntent, fallbackUrl = null)
    }

    private fun launchExternalIntent(intent: Intent, fallbackUrl: String?) {
        try {
            startActivity(intent)
        } catch (_: ActivityNotFoundException) {
            openSafeFallback(fallbackUrl)
        } catch (_: SecurityException) {
            openSafeFallback(fallbackUrl)
        }
    }

    private fun openSafeFallback(url: String?) {
        val uri = url?.let(Uri::parse) ?: run {
            overlay.toast(getString(R.string.no_external_app))
            return
        }
        if (!uri.scheme.equals("http", true) && !uri.scheme.equals("https", true)) {
            overlay.toast(getString(R.string.no_external_app))
            return
        }
        tabController.activeTab()?.let { tabController.loadUrl(it, uri.toString()) }
        refreshChrome()
    }

    // ---- Find in page ----

    private fun showFind() {
        val tab = tabController.activeTab()?.takeIf { it.hasPage } ?: return
        dismissAddress()
        findOpen = true
        findQuery = ""
        findResult.text = ""
        updatingAddress = false
        findInput.setText("")
        findBar.visibility = View.VISIBLE
        findInput.requestFocus()
        showKeyboard(findInput)
        refreshChrome()
    }

    private fun hideFindBar() {
        if (!findOpen) return
        findOpen = false
        findQuery = ""
        findInput.setText("")
        findResult.text = ""
        findBar.visibility = View.GONE
        hideKeyboard(findInput)
        tabController.tabs.forEach { it.engine.clearMatches() }
    }

    private fun closeFind() {
        hideFindBar()
        dismissKeyboard()
        refreshChrome()
    }

    private fun onFindQueryChanged(query: String) {
        if (!findOpen && query.isBlank()) return
        findQuery = query
        val tab = tabController.activeTab()?.takeIf { it.hasPage } ?: return
        if (query.isBlank()) {
            tab.engine.clearMatches()
            findResult.text = ""
        } else {
            tab.engine.find(query, true)
        }
    }

    private fun stepFind(forward: Boolean) {
        if (findQuery.isBlank()) return
        tabController.activeTab()?.takeIf { it.hasPage }?.engine?.find(findQuery, forward)
    }

    // ---- Downloads ----

    private fun isNetworkMetered(): Boolean =
        (getSystemService(CONNECTIVITY_SERVICE) as? ConnectivityManager)?.isActiveNetworkMetered == true

    private fun handleSiteDownload(tab: BrowserTab, origin: String?, onAllowed: (Boolean) -> Unit) {
        if (origin == null) {
            onAllowed(true)
            return
        }
        when (settings.effectivePermission(origin, SitePermission.DOWNLOADS)) {
            PermissionDecision.ALLOW -> onAllowed(true)
            PermissionDecision.BLOCK -> onAllowed(false)
            PermissionDecision.ASK -> askSitePermission(origin, listOf(SitePermission.DOWNLOADS)) { answer ->
                onAllowed(answer != PermissionAnswer.BLOCK)
            }
        }
    }

    private fun handleDownloadResponse(tab: BrowserTab, response: WebResponse) {
        fun reject(message: String) {
            runCatching { response.body?.close() }
            overlay.toast(message)
        }
        if (!TransportShieldPolicy.allowDownload(response.uri, settings.httpsOnly, tab.isPrivate)) {
            reject(getString(R.string.download_https_required))
            return
        }
        if (!settings.downloadMetered && isNetworkMetered()) {
            reject(getString(R.string.download_metered_disabled))
            return
        }
        val origin = Urls.originOf(response.uri) ?: Urls.originOf(tab.url)
        handleSiteDownload(tab, origin) { allowed ->
            if (!allowed) {
                reject("Downloads are blocked for this site.")
                return@handleSiteDownload
            }
            if (!downloads.downloadResponse(response, tab.isPrivate)) {
                reject(getString(R.string.download_failed))
            } else {
                overlay.toast(getString(R.string.download_started, "download"))
            }
        }
    }

    private fun handleMediaDownloaded(tab: BrowserTab, media: DownloadedMedia) {
        if (!settings.downloadMetered && isNetworkMetered()) {
            media.file.delete()
            overlay.toast(getString(R.string.download_metered_disabled))
            return
        }
        val origin = when {
            media.url.startsWith("blob:", true) -> Urls.originOf(tab.url)
            else -> Urls.originOf(media.url) ?: Urls.originOf(tab.url)
        }
        handleSiteDownload(tab, origin) { allowed ->
            if (!allowed) {
                media.file.delete()
                overlay.toast("Downloads are blocked for this site.")
                return@handleSiteDownload
            }
            if (!downloads.downloadMedia(media, tab.title)) {
                media.file.delete()
                overlay.toast(getString(R.string.download_failed))
            } else {
                overlay.toast(getString(R.string.download_started, "file"))
            }
        }
    }

    private fun downloadFromContextMenu(tab: BrowserTab, target: WebContextMenuTarget) {
        val url = target.downloadUrl ?: return
        if (url.startsWith("data:", true)) {
            saveDataMedia(url, tab.title)
            return
        }
        if (!settings.downloadMetered && isNetworkMetered()) {
            overlay.toast(getString(R.string.download_metered_disabled))
            return
        }
        if (target.downloadCandidates.none { candidate ->
                candidate.startsWith("blob:", true) ||
                    TransportShieldPolicy.allowDownload(candidate, settings.httpsOnly, tab.isPrivate)
            }
        ) {
            overlay.toast(getString(R.string.download_https_required))
            return
        }
        val origin = if (url.startsWith("blob:", true)) Urls.originOf(tab.url) else Urls.originOf(url) ?: Urls.originOf(tab.url)
        if (origin != null && settings.effectivePermission(origin, SitePermission.DOWNLOADS) == PermissionDecision.BLOCK) {
            overlay.toast("Downloads are blocked for this site.")
            return
        }
        if (tab.engine.download(target.downloadCandidates, target.kind)) {
            overlay.toast(getString(R.string.saving_media))
        } else {
            overlay.toast(getString(R.string.media_unavailable))
        }
    }

    private fun saveDataMedia(url: String, title: String) {
        overlay.toast(getString(R.string.saving_media))
        DownloadIO.files.execute {
            val temp = DownloadIO.temporary(this)
            val mime = try {
                temp.outputStream().buffered(32_768).use { DataUrlParser.writeTo(url, it) }
            } catch (_: Exception) {
                null
            }
            mainHandler.post {
                if (mime == null) {
                    temp.delete()
                    overlay.toast(getString(R.string.download_failed))
                } else if (!downloads.downloadMedia(DownloadedMedia(temp, mime, "blob:embedded", ""), title)) {
                    temp.delete()
                    overlay.toast(getString(R.string.download_failed))
                }
            }
        }
    }

    private fun printTab(tab: BrowserTab) {
        val result = tab.engine.saveAsPdf()
        if (result == null) {
            overlay.toast("This page could not be saved as a PDF.")
            return
        }
        result.then(
            object : GeckoResult.OnValueListener<InputStream, Void?> {
                override fun onValue(value: InputStream?): GeckoResult<Void?>? {
                    if (value == null) {
                        overlay.toast("This page could not be saved as a PDF.")
                        return null
                    }
                    val base = WebMediaNames.sanitizeFileName(tab.title.ifBlank { Urls.compactAddress(tab.url) })
                        .take(60).ifBlank { "page" } + ".pdf"
                    if (!downloads.downloadStream(base, "application/pdf", tab.url) { value }) {
                        runCatching { value.close() }
                        overlay.toast(getString(R.string.download_failed))
                    } else {
                        overlay.toast("Saving PDF…")
                    }
                    return null
                }
            },
            object : GeckoResult.OnExceptionListener<Void?> {
                override fun onException(error: Throwable): GeckoResult<Void?>? {
                    overlay.toast("This page could not be saved as a PDF.")
                    return null
                }
            },
        )
    }

    // ---- Permissions ----

    private fun handleContentPermission(permission: GeckoSession.PermissionDelegate.ContentPermission): GeckoResult<Int>? {
        val kind = when (permission.permission) {
            GeckoSession.PermissionDelegate.PERMISSION_GEOLOCATION -> SitePermission.LOCATION
            GeckoSession.PermissionDelegate.PERMISSION_DESKTOP_NOTIFICATION -> SitePermission.NOTIFICATIONS
            GeckoSession.PermissionDelegate.PERMISSION_AUTOPLAY_INAUDIBLE -> {
                return GeckoResult.fromValue(GeckoSession.PermissionDelegate.ContentPermission.VALUE_ALLOW)
            }
            else -> {
                return GeckoResult.fromValue(GeckoSession.PermissionDelegate.ContentPermission.VALUE_DENY)
            }
        }
        val origin = Urls.originOf(permission.uri) ?: Urls.originOf(tabController.activeTab()?.url)
            ?: return GeckoResult.fromValue(GeckoSession.PermissionDelegate.ContentPermission.VALUE_DENY)
        return when (settings.effectivePermission(origin, kind)) {
            PermissionDecision.ALLOW -> {
                if (kind == SitePermission.NOTIFICATIONS) ensureAndroidNotificationPermission()
                GeckoResult.fromValue(GeckoSession.PermissionDelegate.ContentPermission.VALUE_ALLOW)
            }
            PermissionDecision.BLOCK -> GeckoResult.fromValue(GeckoSession.PermissionDelegate.ContentPermission.VALUE_DENY)
            PermissionDecision.ASK -> {
                val result = GeckoResult<Int>()
                askSitePermission(origin, listOf(kind)) { answer ->
                    val allow = answer != PermissionAnswer.BLOCK
                    if (allow && kind == SitePermission.NOTIFICATIONS) ensureAndroidNotificationPermission()
                    result.complete(
                        if (allow) GeckoSession.PermissionDelegate.ContentPermission.VALUE_ALLOW
                        else GeckoSession.PermissionDelegate.ContentPermission.VALUE_DENY,
                    )
                }
                result
            }
        }
    }

    private fun ensureAndroidNotificationPermission() {
        if (Build.VERSION.SDK_INT < 33) return
        if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED) return
        requestAndroidPermissions(listOf(Manifest.permission.POST_NOTIFICATIONS)) { }
    }

    private fun askSitePermission(origin: String, kinds: List<SitePermission>, onResult: (PermissionAnswer) -> Unit) {
        val host = origin.removePrefix("https://").removePrefix("http://")
        val title = if (kinds.size == 1) {
            when (kinds[0]) {
                SitePermission.CAMERA -> "Allow $host to use your camera?"
                SitePermission.MICROPHONE -> "Allow $host to use your microphone?"
                SitePermission.LOCATION -> "Allow $host to use your location?"
                SitePermission.NOTIFICATIONS -> "Allow $host to show notifications?"
                SitePermission.DOWNLOADS -> "Allow $host to download files?"
            }
        } else {
            "Allow $host to use " + kinds.joinToString(" and ") { it.label.lowercase(Locale.US) } + "?"
        }
        fun persist(decision: PermissionDecision) {
            kinds.forEach { kind -> settings.setSitePermission(origin, kind, decision) }
        }
        overlay.showDialog(
            title = title,
            message = "You can change saved site choices in Settings, Permissions.",
            buttons = listOf(
                CrowDialogButton("Block", CrowButtonStyle.NORMAL) {
                    persist(PermissionDecision.BLOCK)
                    onResult(PermissionAnswer.BLOCK)
                },
                CrowDialogButton("Allow once", CrowButtonStyle.NORMAL) { onResult(PermissionAnswer.ALLOW_ONCE) },
                CrowDialogButton("Allow", CrowButtonStyle.PRIMARY) {
                    persist(PermissionDecision.ALLOW)
                    onResult(PermissionAnswer.ALLOW_ALWAYS)
                },
            ),
            showCancel = false,
            onCancel = { onResult(PermissionAnswer.BLOCK) },
        )
    }

    private fun handleMediaPermission(
        tab: BrowserTab,
        uri: String,
        video: Array<out GeckoSession.PermissionDelegate.MediaSource>?,
        audio: Array<out GeckoSession.PermissionDelegate.MediaSource>?,
        callback: GeckoSession.PermissionDelegate.MediaCallback,
    ): Boolean {
        val wantsVideo = !video.isNullOrEmpty()
        val wantsAudio = !audio.isNullOrEmpty()
        if (!wantsVideo && !wantsAudio) {
            callback.reject()
            return true
        }
        val origin = Urls.originOf(uri) ?: Urls.originOf(tab.url)
        if (origin == null) {
            callback.reject()
            return true
        }
        val kinds = ArrayList<SitePermission>()
        if (wantsVideo) kinds.add(SitePermission.CAMERA)
        if (wantsAudio) kinds.add(SitePermission.MICROPHONE)
        fun evaluate(decisions: Map<SitePermission, PermissionDecision>) {
            when {
                decisions.values.any { it == PermissionDecision.BLOCK } -> callback.reject()
                decisions.values.all { it == PermissionDecision.ALLOW } -> {
                    val android = ArrayList<String>()
                    if (wantsVideo) android.add(Manifest.permission.CAMERA)
                    if (wantsAudio) android.add(Manifest.permission.RECORD_AUDIO)
                    requestAndroidPermissions(android) { granted ->
                        if (granted) {
                            callback.grant(video?.firstOrNull(), audio?.firstOrNull())
                        } else {
                            callback.reject()
                        }
                    }
                }
                else -> {
                    val ask = kinds.filter { decisions[it] == PermissionDecision.ASK }
                    askSitePermission(origin, ask) { answer ->
                        val allow = answer != PermissionAnswer.BLOCK
                        if (!allow) {
                            callback.reject()
                        } else {
                            val effective = HashMap<SitePermission, PermissionDecision>()
                            kinds.forEach { kind ->
                                effective[kind] = if (kind in ask) PermissionDecision.ALLOW else decisions[kind] ?: PermissionDecision.ASK
                            }
                            evaluate(effective)
                        }
                    }
                }
            }
        }
        val initial = HashMap<SitePermission, PermissionDecision>()
        kinds.forEach { kind -> initial[kind] = settings.effectivePermission(origin, kind) }
        evaluate(initial)
        return true
    }

    private fun handleAndroidPermissionsRequest(
        permissions: Array<out String>?,
        callback: GeckoSession.PermissionDelegate.Callback,
    ): Boolean {
        if (permissions.isNullOrEmpty()) {
            callback.reject()
            return true
        }
        val list = permissions.toList()
        if (list.all { checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED }) {
            callback.grant()
            return true
        }
        requestAndroidPermissions(list) { granted ->
            if (granted) callback.grant() else callback.reject()
        }
        return true
    }

    private fun requestAndroidPermissions(permissions: List<String>, onResult: (Boolean) -> Unit) {
        val missing = permissions.filter { checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED }
        if (missing.isEmpty()) {
            onResult(true)
            return
        }
        runtimeQueue.add(RuntimeRequest(missing, onResult))
        runNextRuntimeRequest()
    }

    private fun runNextRuntimeRequest() {
        if (runtimeRequestRunning || runtimeQueue.isEmpty()) return
        val next = runtimeQueue.first()
        runtimeRequestRunning = true
        try {
            runtimePermissionLauncher.launch(next.permissions.toTypedArray())
        } catch (_: Exception) {
            runtimeQueue.removeAt(0)
            runtimeRequestRunning = false
            next.onResult(false)
            runNextRuntimeRequest()
        }
    }

    // ---- File chooser ----

    private fun handleFileChooserResult(resultCode: Int, data: Intent?) {
        val prompt = pendingFilePrompt ?: return
        pendingFilePrompt = null
        filePicker.finish {
            val picked = mutableListOf<Uri>()
            if (resultCode == RESULT_OK) {
                data?.clipData?.let { clip ->
                    for (index in 0 until clip.itemCount) picked += clip.getItemAt(index).uri
                } ?: data?.data?.let(picked::add)
            }
            val readable = picked.filter(::hasGrantedReadAccess).let {
                if (prompt.type == GeckoSession.PromptDelegate.FilePrompt.Type.MULTIPLE) it else it.take(1)
            }.toTypedArray()
            if (readable.isEmpty()) prompt.dismiss() else prompt.confirm(applicationContext, readable)
        }
    }

    private fun hasGrantedReadAccess(uri: Uri): Boolean =
        FileUploadPolicy.acceptsScheme(uri.scheme) &&
            checkUriPermission(
                uri,
                android.os.Process.myPid(),
                android.os.Process.myUid(),
                Intent.FLAG_GRANT_READ_URI_PERMISSION,
            ) == PackageManager.PERMISSION_GRANTED

    // ---- System ----

    private fun setFullScreen(on: Boolean) {
        if (fullScreen == on) return
        fullScreen = on
        header.visibility = if (on) View.GONE else View.VISIBLE
        if (on) dismissAddress()
        val controller = WindowInsetsControllerCompat(window, window.decorView)
        if (on) {
            controller.hide(WindowInsetsCompat.Type.systemBars())
            controller.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        } else {
            controller.show(WindowInsetsCompat.Type.systemBars())
        }
        configureSystemBars()
        applyShellLayout()
        refreshChrome()
    }

    private fun handleBack(): Boolean {
        if (fullScreen) {
            setFullScreen(false)
            return true
        }
        if (overlay.hasDialog || overlay.hasSheet) {
            overlay.dismissTop()
            return true
        }
        if (sidebar.isOpen) {
            sidebar.close()
            return true
        }
        if (addressFocused || suggestionsShowing()) {
            dismissAddress()
            return true
        }
        if (findOpen) {
            closeFind()
            return true
        }
        val active = tabController.activeTab()
        if (active?.isSettings == true && active.settingsView.handleBack()) {
            return true
        }
        val keyboardVisible = imeVisible ||
            ViewCompat.getRootWindowInsets(window.decorView)?.isVisible(WindowInsetsCompat.Type.ime()) == true
        if (keyboardVisible) {
            dismissKeyboard()
            return true
        }
        val handled = tabController.handleSystemBack(false) { dismissKeyboard() }
        if (handled) {
            hideFindBar()
            sidebarDirty = true
            return true
        }
        return false
    }

    private fun showKeyboard(view: View) {
        view.post {
            val imm = getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
            imm?.showSoftInput(view, InputMethodManager.SHOW_IMPLICIT)
        }
    }

    private fun hideKeyboard(view: View?) {
        view?.let {
            (getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager)
                ?.hideSoftInputFromWindow(it.windowToken, 0)
        }
    }

    private fun dismissKeyboard() {
        val focused = currentFocus ?: window.decorView
        hideKeyboard(focused)
        focused.clearFocus()
    }

    private fun dp(value: Int): Int = (value * resources.displayMetrics.density + 0.5f).toInt()

    private fun dpF(value: Number): Float = value.toFloat() * resources.displayMetrics.density

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        applyShellLayout()
        if (::root.isInitialized) root.requestLayout()
        if (::pageHost.isInitialized) pageHost.requestLayout()
        ViewCompat.requestApplyInsets(window.decorView)
        if (::tabController.isInitialized) refreshChrome()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        if (::tabController.isInitialized) tabController.saveState(outState)
        super.onSaveInstanceState(outState)
    }

    override fun onResume() {
        super.onResume()
        if (::tabController.isInitialized) {
            tabController.activeTab()?.takeIf { !it.isHome && !it.isSettings }?.engine?.setActive(true)
        }
    }

    override fun onPause() {
        if (::tabController.isInitialized) {
            tabController.activeTab()?.takeIf { !it.isHome && !it.isSettings }?.engine?.setActive(false)
        }
        super.onPause()
    }

    override fun onStop() {
        if (booted && ::tabController.isInitialized) {
            sessionStore.saveRunning(snapshotSession())
        }
        super.onStop()
    }

    override fun onDestroy() {
        if (booted && ::tabController.isInitialized && isFinishing && !isChangingConfigurations) {
            sessionStore.saveClean(snapshotSession())
        }
        pendingFilePrompt = null
        filePicker.finishCancelled()
        runtimeQueue.clear()
        if (::downloads.isInitialized) downloads.shutdown()
        if (::faviconStore.isInitialized) faviconStore.destroy()
        if (::historyStore.isInitialized) historyStore.destroy()
        if (::bookmarksStore.isInitialized) bookmarksStore.destroy()
        if (::tabController.isInitialized) tabController.destroyAll()
        super.onDestroy()
    }

    companion object {
        private const val MATCH = ViewGroup.LayoutParams.MATCH_PARENT
    }
}

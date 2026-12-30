package dev.crow.browser

import android.content.Context
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.View
import org.mozilla.geckoview.AllowOrDeny
import org.mozilla.geckoview.ContentBlocking
import org.mozilla.geckoview.GeckoResult
import org.mozilla.geckoview.GeckoRuntime
import org.mozilla.geckoview.GeckoSession
import org.mozilla.geckoview.GeckoSessionSettings
import org.mozilla.geckoview.GeckoView
import org.mozilla.geckoview.WebRequestError
import org.mozilla.geckoview.WebResponse
import java.io.InputStream
import java.util.UUID

/**
 * One tab's page, rendered by the Gecko engine. Owns the GeckoSession and
 * translates its delegates into the callbacks the browser shell consumes.
 * Engine-wide security defaults live in [CrowRuntime]; per-tab choices
 * (private mode, user-agent mode) live here.
 */
class GeckoPageEngine(context: Context, val isPrivate: Boolean, openImmediately: Boolean = true, inheritedContext: String? = null) :
    GeckoSession.NavigationDelegate,
    GeckoSession.ProgressDelegate,
    GeckoSession.ContentDelegate,
    GeckoSession.PromptDelegate,
    GeckoSession.PermissionDelegate,
    GeckoSession.ScrollDelegate,
    ContentBlocking.Delegate {

    /** Events the browser shell reacts to. All callbacks arrive on the UI thread. */
    interface Listener {
        fun onLocationChanged(url: String) {}
        fun onPageStarted(url: String) {}
        fun onPageFinished(success: Boolean) {}
        fun onTitleChanged(title: String) {}
        fun onNavStateMayHaveChanged() {}
        fun onScrolled(deltaY: Int) {}
        fun onFindResult(activeOrdinal: Int, total: Int) {}
        fun onContextMenu(target: WebContextMenuTarget) {}
        fun onDownloadReady(response: WebResponse) {}
        fun onNewWindowRequested(): GeckoSession? = null
        fun onExternalUri(uri: Uri) {}
        fun onUnsafeSite(url: String) {}
        fun onCrashed() {}
        fun onProtectionUnavailable() {}
        fun onInspectorFailed() {}
        fun onMediaDownloaded(media: DownloadedMedia) {}
        fun onDownloadFailed() {}
        fun onFilePrompt(prompt: GeckoSession.PromptDelegate.FilePrompt): GeckoResult<GeckoSession.PromptDelegate.PromptResponse>? = null

        /** Every other page prompt: alert, confirm, text, auth, choice, color, and date/time. */
        fun onPagePrompt(prompt: GeckoSession.PromptDelegate.BasePrompt): GeckoResult<GeckoSession.PromptDelegate.PromptResponse>? = null

        /** True when Crow's own blocklist refuses this request outright. */
        fun shouldBlockRequest(url: String): Boolean = false

        /** Page load progress, 0..100. */
        fun onProgressChanged(progress: Int) {}

        /** HTML5 fullscreen requests. */
        fun onFullScreen(fullScreen: Boolean) {}

        /** The page asked its window to close. */
        fun onCloseRequested() {}

        /** Site permission (geolocation, notifications, autoplay); null keeps the strict default. */
        fun onContentPermission(permission: GeckoSession.PermissionDelegate.ContentPermission): GeckoResult<Int>? = null

        /** Camera/microphone request; true means the shell owns the callback. */
        fun onMediaPermission(
            uri: String,
            video: Array<out GeckoSession.PermissionDelegate.MediaSource>?,
            audio: Array<out GeckoSession.PermissionDelegate.MediaSource>?,
            callback: GeckoSession.PermissionDelegate.MediaCallback,
        ): Boolean = false

        /** Android runtime permissions Gecko asked for; true means the shell owns the callback. */
        fun onAndroidPermissionsRequest(
            permissions: Array<out String>?,
            callback: GeckoSession.PermissionDelegate.Callback,
        ): Boolean = false
    }

    private val appContext = context.applicationContext
    val privateContextId = PrivateTabPolicy.contextId(isPrivate, UUID.randomUUID().toString(), inheritedContext)
    val view: GeckoView = GeckoView(context).apply {
        // The engine surface stacks on top of the home and settings views in
        // every tab; it stays hidden until a page transition shows it, exactly
        // like the WebView it replaced.
        // Keep one texture-backed surface for browsing and live previews so a
        // tab does not switch display backends while moving between parents.
        setViewBackend(GeckoView.BACKEND_TEXTURE_VIEW)
        visibility = View.GONE
        isSaveEnabled = !isPrivate
        if (isPrivate) importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
    }
    val session: GeckoSession = GeckoSession(
        GeckoSessionSettings.Builder()
            .usePrivateMode(isPrivate)
            .contextId(privateContextId)
            .useTrackingProtection(true)
            .build(),
    )

    var listener: Listener? = null

    private val main = Handler(Looper.getMainLooper())
    private val pageTools = PageTools(appContext, session, isPrivate,
        onInspectorFailed = { listener?.onInspectorFailed() },
        onDownloaded = { media -> listener?.let { it.onMediaDownloaded(media) } ?: media.file.delete() },
        onDownloadFailed = { listener?.onDownloadFailed() },
    )
    private var canGoBack = false
    private var canGoForward = false
    private var lastScrollY = 0
    private var lastSessionState: GeckoSession.SessionState? = null
    private var destroyed = false
    private var navigationGeneration = 0L

    init {
        privateContextId?.let(PrivateTabPolicy.contexts::retain)
        session.navigationDelegate = this
        session.progressDelegate = this
        session.contentDelegate = this
        session.promptDelegate = this
        session.permissionDelegate = this
        session.scrollDelegate = this
        session.contentBlockingDelegate = this
        if (openImmediately) session.open(CrowRuntime.get(context))
        view.setSession(session)
    }

    fun loadUrl(url: String) {
        navigationGeneration++
        session.loadUri(url)
    }

    fun canGoBack(): Boolean = canGoBack

    fun canGoForward(): Boolean = canGoForward

    fun goBack() {
        if (canGoBack) session.goBack()
    }

    fun goForward() {
        if (canGoForward) session.goForward()
    }

    fun reload() {
        session.reload()
    }

    fun stopLoading() {
        navigationGeneration++
        session.stop()
    }

    /** True keeps the page compositing; false parks the tab like WebView.onPause. */
    fun setActive(active: Boolean) {
        if (!destroyed) session.setActive(active)
    }

    fun setDesktopMode(enabled: Boolean) {
        session.settings.setUserAgentMode(
            if (enabled) {
                GeckoSessionSettings.USER_AGENT_MODE_DESKTOP
            } else {
                GeckoSessionSettings.USER_AGENT_MODE_MOBILE
            },
        )
        session.reload()
    }

    /** Runs find-in-page; repeating with the same query steps through matches. */
    fun find(query: String, forward: Boolean) {
        val flags =
            if (forward) GeckoSession.FINDER_FIND_FORWARD else GeckoSession.FINDER_FIND_BACKWARDS
        session.finder.find(query, flags).then(
            object : GeckoResult.OnValueListener<GeckoSession.FinderResult, Unit> {
                override fun onValue(value: GeckoSession.FinderResult?): GeckoResult<Unit>? {
                    value?.let { found ->
                        main.post { listener?.onFindResult(found.current, found.total) }
                    }
                    return null
                }
            },
        )
    }

    fun clearMatches() {
        session.finder.clear()
    }

    fun setInspector(enabled: Boolean) = pageTools.setInspector(enabled)
    fun download(urls: List<String>, kind: WebMediaKind): Boolean = !destroyed && pageTools.download(urls, kind)

    /** Saves the current page as PDF; the stream completes with the document bytes. */
    fun saveAsPdf(): GeckoResult<InputStream>? = if (destroyed) null else session.saveAsPdf()

    fun beginLivePreview() {
        if (destroyed) return
        session.setActive(false)
    }

    fun endLivePreview(active: Boolean) {
        if (destroyed) return
        session.setActive(active)
    }

    fun saveState(out: Bundle) {
        lastSessionState?.let { out.putParcelable(KEY_SESSION_STATE, it) }
    }

    /** Returns true when a session history was restored and no load is needed. */
    fun restoreState(saved: Bundle): Boolean {
        val state = saved.getParcelable<GeckoSession.SessionState>(KEY_SESSION_STATE) ?: return false
        if (!destroyed) session.restoreState(state)
        return true
    }

    fun destroy() {
        if (destroyed) return
        destroyed = true
        navigationGeneration++
        pageTools.destroy()
        listener = null
        view.releaseSession()
        if (session.isOpen) {
            session.stop()
            session.close()
        }
        privateContextId?.let {
            if (PrivateTabPolicy.contexts.release(it)) CrowRuntime.get(appContext).storageController.clearDataForSessionContext(it)
        }
    }

    // ------------------------------------------------------------- navigation

    override fun onLocationChange(
        session: GeckoSession,
        url: String?,
        perms: MutableList<GeckoSession.PermissionDelegate.ContentPermission>,
        hasUserGesture: Boolean,
    ) {
        listener?.onLocationChanged(url.orEmpty())
        listener?.onNavStateMayHaveChanged()
    }

    override fun onCanGoBack(session: GeckoSession, canGoBack: Boolean) {
        this.canGoBack = canGoBack
        listener?.onNavStateMayHaveChanged()
    }

    override fun onCanGoForward(session: GeckoSession, canGoForward: Boolean) {
        this.canGoForward = canGoForward
        listener?.onNavStateMayHaveChanged()
    }

    override fun onLoadRequest(
        session: GeckoSession,
        request: GeckoSession.NavigationDelegate.LoadRequest,
    ): GeckoResult<AllowOrDeny>? {
        val uri = Uri.parse(request.uri)
        val isMainFrame = request.target == GeckoSession.NavigationDelegate.TARGET_WINDOW_CURRENT ||
            request.target == GeckoSession.NavigationDelegate.TARGET_WINDOW_NEW
        return when (WebNavigationPolicy.classify(uri.scheme)) {
            WebNavigationAction.INTERNAL ->
                if (listener?.shouldBlockRequest(request.uri) == true) {
                    GeckoResult.fromValue(AllowOrDeny.DENY)
                } else {
                    null
                }
            WebNavigationAction.BLOCKED -> GeckoResult.fromValue(AllowOrDeny.DENY)
            WebNavigationAction.EXTERNAL -> {
                if (ExternalNavigationPolicy.shouldLaunch(
                        scheme = uri.scheme,
                        isMainFrame = isMainFrame,
                        hasGesture = request.hasUserGesture,
                    )
                ) {
                    main.post { listener?.onExternalUri(uri) }
                }
                GeckoResult.fromValue(AllowOrDeny.DENY)
            }
        }
    }

    override fun onNewSession(
        session: GeckoSession,
        uri: String,
    ): GeckoResult<GeckoSession>? {
        val newSession = listener?.onNewWindowRequested() ?: return null
        return GeckoResult.fromValue(newSession)
    }

    override fun onSubframeLoadRequest(
        session: GeckoSession,
        request: GeckoSession.NavigationDelegate.LoadRequest,
    ): GeckoResult<AllowOrDeny>? {
        if (listener?.shouldBlockRequest(request.uri) == true) {
            return GeckoResult.fromValue(AllowOrDeny.DENY)
        }
        return null
    }

    override fun onLoadError(
        session: GeckoSession,
        uri: String?,
        error: WebRequestError,
    ): GeckoResult<String>? {
        val kind = BrowserFailurePage.kind(error.category)
        if (kind == BrowserFailurePage.Kind.HARMFUL) main.post { listener?.onUnsafeSite(uri.orEmpty()) }
        val title = appContext.getString(when (kind) {
            BrowserFailurePage.Kind.HARMFUL -> R.string.page_harmful_title
            BrowserFailurePage.Kind.SECURITY -> R.string.page_security_title
            BrowserFailurePage.Kind.NETWORK -> R.string.page_network_title
        })
        val message = appContext.getString(when (kind) {
            BrowserFailurePage.Kind.HARMFUL -> R.string.page_harmful_note
            BrowserFailurePage.Kind.SECURITY -> R.string.page_security_note
            BrowserFailurePage.Kind.NETWORK -> R.string.page_network_note
        })
        val host = runCatching { Uri.parse(uri.orEmpty()).host }.getOrNull().orEmpty()
        return GeckoResult.fromValue("data:text/html;charset=utf-8," + Uri.encode(BrowserFailurePage.html(title, message, host)))
    }

    // ------------------------------------------------------------- progress

    override fun onPageStart(session: GeckoSession, url: String) {
        listener?.onPageStarted(url)
        listener?.onNavStateMayHaveChanged()
    }

    override fun onProgressChange(session: GeckoSession, progress: Int) {
        listener?.onProgressChanged(progress)
    }

    override fun onPageStop(session: GeckoSession, success: Boolean) {
        listener?.onPageFinished(success)
        listener?.onNavStateMayHaveChanged()
    }

    override fun onSessionStateChange(
        session: GeckoSession,
        state: GeckoSession.SessionState,
    ) {
        lastSessionState = state
    }

    // ------------------------------------------------------------- content

    override fun onTitleChange(session: GeckoSession, title: String?) {
        listener?.onTitleChanged(title.orEmpty())
    }

    override fun onContextMenu(
        session: GeckoSession,
        screenX: Int,
        screenY: Int,
        element: GeckoSession.ContentDelegate.ContextElement,
    ) {
        val href = element.linkUri?.takeIf { it.isNotBlank() }
        val src = element.srcUri?.takeIf { it.isNotBlank() }
        val kind = when (element.type) {
            GeckoSession.ContentDelegate.ContextElement.TYPE_IMAGE -> WebMediaKind.IMAGE
            GeckoSession.ContentDelegate.ContextElement.TYPE_VIDEO -> WebMediaKind.VIDEO
            GeckoSession.ContentDelegate.ContextElement.TYPE_AUDIO -> WebMediaKind.AUDIO
            else -> if (href != null) WebMediaKind.LINK else return
        }
        if (href == null && src == null) return
        val refined = WebMediaKinds.refine(kind, src ?: href)
        main.post { listener?.onContextMenu(WebContextMenuTarget(href, src, refined)) }
    }

    override fun onExternalResponse(session: GeckoSession, response: WebResponse) {
        main.post {
            val callback = listener
            if (callback == null) runCatching { response.body?.close() }
            else callback.onDownloadReady(response)
        }
    }

    override fun onCrash(session: GeckoSession) {
        main.post { listener?.onCrashed() }
    }

    override fun onFullScreen(session: GeckoSession, fullScreen: Boolean) {
        main.post { listener?.onFullScreen(fullScreen) }
    }

    override fun onCloseRequest(session: GeckoSession) {
        main.post { listener?.onCloseRequested() }
    }

    // ------------------------------------------------------------- prompts, permissions

    override fun onFilePrompt(
        session: GeckoSession,
        prompt: GeckoSession.PromptDelegate.FilePrompt,
    ): GeckoResult<GeckoSession.PromptDelegate.PromptResponse>? =
        listener?.onFilePrompt(prompt) ?: GeckoResult.fromValue(prompt.dismiss())

    override fun onAlertPrompt(
        session: GeckoSession,
        prompt: GeckoSession.PromptDelegate.AlertPrompt,
    ): GeckoResult<GeckoSession.PromptDelegate.PromptResponse>? = routePrompt(prompt)

    override fun onButtonPrompt(
        session: GeckoSession,
        prompt: GeckoSession.PromptDelegate.ButtonPrompt,
    ): GeckoResult<GeckoSession.PromptDelegate.PromptResponse>? = routePrompt(prompt)

    override fun onTextPrompt(
        session: GeckoSession,
        prompt: GeckoSession.PromptDelegate.TextPrompt,
    ): GeckoResult<GeckoSession.PromptDelegate.PromptResponse>? = routePrompt(prompt)

    override fun onAuthPrompt(
        session: GeckoSession,
        prompt: GeckoSession.PromptDelegate.AuthPrompt,
    ): GeckoResult<GeckoSession.PromptDelegate.PromptResponse>? = routePrompt(prompt)

    override fun onChoicePrompt(
        session: GeckoSession,
        prompt: GeckoSession.PromptDelegate.ChoicePrompt,
    ): GeckoResult<GeckoSession.PromptDelegate.PromptResponse>? = routePrompt(prompt)

    override fun onColorPrompt(
        session: GeckoSession,
        prompt: GeckoSession.PromptDelegate.ColorPrompt,
    ): GeckoResult<GeckoSession.PromptDelegate.PromptResponse>? = routePrompt(prompt)

    override fun onDateTimePrompt(
        session: GeckoSession,
        prompt: GeckoSession.PromptDelegate.DateTimePrompt,
    ): GeckoResult<GeckoSession.PromptDelegate.PromptResponse>? = routePrompt(prompt)

    override fun onBeforeUnloadPrompt(
        session: GeckoSession,
        prompt: GeckoSession.PromptDelegate.BeforeUnloadPrompt,
    ): GeckoResult<GeckoSession.PromptDelegate.PromptResponse>? = routePrompt(prompt)

    override fun onRepostConfirmPrompt(
        session: GeckoSession,
        prompt: GeckoSession.PromptDelegate.RepostConfirmPrompt,
    ): GeckoResult<GeckoSession.PromptDelegate.PromptResponse>? = routePrompt(prompt)

    private fun routePrompt(
        prompt: GeckoSession.PromptDelegate.BasePrompt,
    ): GeckoResult<GeckoSession.PromptDelegate.PromptResponse>? =
        listener?.onPagePrompt(prompt) ?: GeckoResult.fromValue(prompt.dismiss())

    override fun onContentPermissionRequest(
        session: GeckoSession,
        perm: GeckoSession.PermissionDelegate.ContentPermission,
    ): GeckoResult<Int>? {
        listener?.onContentPermission(perm)?.let { return it }
        // Allow silent autoplay for video-backed GIF previews. Audible autoplay,
        // location, notifications, XR, storage access and other prompts stay denied.
        val value = if (perm.permission == GeckoSession.PermissionDelegate.PERMISSION_AUTOPLAY_INAUDIBLE) {
            GeckoSession.PermissionDelegate.ContentPermission.VALUE_ALLOW
        } else {
            GeckoSession.PermissionDelegate.ContentPermission.VALUE_DENY
        }
        return GeckoResult.fromValue(
            value,
        )
    }

    override fun onAndroidPermissionsRequest(
        session: GeckoSession,
        permissions: Array<out String>?,
        callback: GeckoSession.PermissionDelegate.Callback,
    ) {
        if (listener?.onAndroidPermissionsRequest(permissions, callback) == true) return
        callback.reject()
    }

    override fun onMediaPermissionRequest(
        session: GeckoSession,
        uri: String,
        video: Array<out GeckoSession.PermissionDelegate.MediaSource>?,
        audio: Array<out GeckoSession.PermissionDelegate.MediaSource>?,
        callback: GeckoSession.PermissionDelegate.MediaCallback,
    ) {
        if (listener?.onMediaPermission(uri, video, audio, callback) == true) return
        callback.reject()
    }

    override fun onPopupPrompt(
        session: GeckoSession,
        prompt: GeckoSession.PromptDelegate.PopupPrompt,
    ): GeckoResult<GeckoSession.PromptDelegate.PromptResponse> =
        GeckoResult.fromValue(prompt.confirm(AllowOrDeny.DENY))

    // ------------------------------------------------------------- scroll

    override fun onScrollChanged(session: GeckoSession, scrollX: Int, scrollY: Int) {
        val delta = scrollY - lastScrollY
        lastScrollY = scrollY
        if (delta != 0) main.post { listener?.onScrolled(delta) }
    }

    // ------------------------------------------------------------- blocking

    override fun onContentBlocked(
        session: GeckoSession,
        event: ContentBlocking.BlockEvent,
    ) {
        AdTrackerBlocker.noteBlocked()
    }

    companion object {
        private const val KEY_SESSION_STATE = "crow.browser.engine.session-state"
    }
}

package dev.crow.browser

import android.content.Context
import android.os.Handler
import android.os.Looper
import org.json.JSONArray
import org.json.JSONObject
import org.mozilla.geckoview.GeckoResult
import org.mozilla.geckoview.GeckoRuntime
import org.mozilla.geckoview.GeckoSession
import org.mozilla.geckoview.WebExtension
import java.util.WeakHashMap

/** Bundled request protection. Native messages are accepted only from this extension. */
object CrowWebTools {
    private const val EXTENSION_ID = "crow-tools@crow.browser"
    const val NATIVE_APP = "crow_tools"
    private var context: Context? = null
    private var extension: WebExtension? = null
    private var backgroundPort: WebExtension.Port? = null
    private var backgroundReady = false
    private var privateAllowed = false
    private var completed = false
    private var failed = false
    private var readiness = GeckoResult<WebExtension>()
    private val bindings = WeakHashMap<GeckoSession, WebExtension.MessageDelegate>()

    fun initialize(context: Context, runtime: GeckoRuntime) {
        this.context = context.applicationContext
        try {
            runtime.webExtensionController.ensureBuiltIn("resource://android/assets/crow-tools/", EXTENSION_ID).accept({ value ->
                val installed = value ?: run { fail(IllegalStateException("Missing bundled extension")); return@accept }
                extension = installed
                installed.setMessageDelegate(backgroundDelegate, NATIVE_APP)
                bindings.forEach { (session, delegate) ->
                    session.webExtensionController.setMessageDelegate(installed, delegate, NATIVE_APP)
                }
                runtime.webExtensionController.setAllowedInPrivateBrowsing(installed, true).accept({ allowed ->
                    extension = allowed ?: installed
                    privateAllowed = true
                    publishReady()
                }, ::fail)
            }, ::fail)
        } catch (error: Exception) {
            fail(error)
        }
        Handler(Looper.getMainLooper()).postDelayed({
            if (!completed) fail(IllegalStateException("Bundled protection did not become ready"))
        }, 10_000)
    }

    fun whenReady(action: () -> Unit, onError: () -> Unit) {
        if (backgroundReady && privateAllowed) action()
        else readiness.accept({ action() }, { onError() })
    }

    fun bindSession(session: GeckoSession, delegate: WebExtension.MessageDelegate) {
        bindings[session] = delegate
        extension?.let { session.webExtensionController.setMessageDelegate(it, delegate, NATIVE_APP) }
    }

    fun unbindSession(session: GeckoSession) {
        bindings.remove(session)
        extension?.let { session.webExtensionController.setMessageDelegate(it, null, NATIVE_APP) }
    }

    fun updatePolicy() {
        val app = context ?: return
        val preferences = app.getSharedPreferences(app.getString(R.string.preferences_name), Context.MODE_PRIVATE)
        backgroundPort?.postMessage(JSONObject().apply {
            put("type", "policy")
            put("domains", JSONArray(AdTrackerBlocker.domains()))
            put("enabled", preferences.getBoolean("privacy.tracker-blocking", true))
            put("httpsOnly", preferences.getBoolean("privacy.https-only", TransportShieldPolicy.HTTPS_ONLY_DEFAULT))
        })
    }

    private fun publishReady() {
        val installed = extension ?: return
        if (!backgroundReady || !privateAllowed) return
        if (failed) {
            readiness = GeckoResult()
            completed = false
            failed = false
        }
        if (!completed) {
            completed = true
            readiness.complete(installed)
        }
    }

    private fun fail(error: Throwable?) {
        if (completed) return
        completed = true
        failed = true
        readiness.completeExceptionally(error ?: IllegalStateException("Bundled protection failed"))
    }

    private val backgroundDelegate = object : WebExtension.MessageDelegate {
        override fun onConnect(port: WebExtension.Port) {
            val sender = port.sender
            if (sender.webExtension.id != EXTENSION_ID || sender.session != null ||
                sender.environmentType != WebExtension.MessageSender.ENV_TYPE_EXTENSION) {
                port.disconnect()
                return
            }
            backgroundPort = port
            backgroundReady = false
            port.setDelegate(object : WebExtension.PortDelegate {
                override fun onPortMessage(message: Any, source: WebExtension.Port) {
                    if (source !== backgroundPort) return
                    val value = message as? JSONObject ?: return
                    when (value.optString("type")) {
                        "policyApplied" -> { backgroundReady = true; publishReady() }
                        "blocked" -> AdTrackerBlocker.noteBlocked()
                    }
                }

                override fun onDisconnect(source: WebExtension.Port) {
                    if (source !== backgroundPort) return
                    backgroundPort = null
                    backgroundReady = false
                    readiness = GeckoResult()
                    completed = false
                    failed = false
                }
            })
            updatePolicy()
        }
    }
}

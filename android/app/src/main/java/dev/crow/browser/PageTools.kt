package dev.crow.browser

import android.content.Context
import org.json.JSONObject
import org.mozilla.geckoview.GeckoSession
import org.mozilla.geckoview.WebExtension

/** A page cannot issue native commands; this port belongs to the bundled isolated script. */
class PageTools(
    context: Context,
    private val session: GeckoSession,
    privateTab: Boolean,
    private val onInspectorFailed: () -> Unit,
    onDownloaded: (DownloadedMedia) -> Unit,
    onDownloadFailed: () -> Unit,
) {
    private var port: WebExtension.Port? = null
    private var inspect = false
    private val downloads = NativeDownloads(context, privateTab, onDownloaded, onDownloadFailed)

    fun download(urls: List<String>, kind: WebMediaKind): Boolean =
        port?.let { downloads.request(it, urls, kind) } ?: false

    fun setInspector(enabled: Boolean) {
        inspect = enabled
        sendInspector()
    }

    fun destroy() {
        downloads.destroy()
        inspect = false
        port?.disconnect()
        port = null
        CrowWebTools.unbindSession(session)
    }

    private fun sendInspector() {
        port?.postMessage(JSONObject().put("type", "inspector").put("enabled", inspect))
    }

    private val delegate = object : WebExtension.MessageDelegate {
        override fun onConnect(incoming: WebExtension.Port) {
            val sender = incoming.sender
            if (sender.webExtension.id != "crow-tools@crow.browser" || sender.session !== session ||
                sender.environmentType != WebExtension.MessageSender.ENV_TYPE_CONTENT_SCRIPT || !sender.isTopLevel) {
                incoming.disconnect()
                return
            }
            port?.takeIf { it !== incoming }?.let(downloads::disconnected)
            port = incoming
            incoming.setDelegate(object : WebExtension.PortDelegate {
                override fun onPortMessage(message: Any, source: WebExtension.Port) {
                    if (source !== port) return
                    val value = message as? JSONObject ?: return
                    when (value.optString("type")) {
                        "ready" -> if (inspect) sendInspector()
                        "inspectorError" -> { inspect = false; onInspectorFailed() }
                        else -> downloads.receive(source, value)
                    }
                }

                override fun onDisconnect(source: WebExtension.Port) {
                    downloads.disconnected(source)
                    if (source === port) port = null
                }
            })
        }
    }

    init { CrowWebTools.bindSession(session, delegate) }
}

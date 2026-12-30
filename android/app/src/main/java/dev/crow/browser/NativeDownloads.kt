package dev.crow.browser

import android.content.Context
import android.os.Handler
import android.os.Looper
import org.json.JSONArray
import org.json.JSONObject
import org.mozilla.geckoview.WebExtension
import java.io.File
import java.util.Base64
import java.util.UUID
import java.util.concurrent.Executors
import java.util.concurrent.Semaphore

data class DownloadedMedia(val file: File, val mime: String, val url: String, val disposition: String)

object DownloadIO {
    val files = Executors.newFixedThreadPool(2)
    val streams = Semaphore(4)
    private var prepared = false

    @Synchronized
    fun prepare(context: Context) {
        if (prepared) return
        prepared = true
        val directory = directory(context)
        // Only this process's dedicated spool format is owned here.
        directory.listFiles()?.filter { it.name.matches(Regex("[0-9a-f-]{36}\\.part")) }?.forEach { it.delete() }
    }

    fun directory(context: Context): File = File(context.cacheDir, "crow-transfers").apply { mkdirs() }
    fun temporary(context: Context): File = File(directory(context), "${UUID.randomUUID()}.part")
}

/** Only native-requested tokens on the originating session's verified port can write files. */
class NativeDownloads(
    context: Context,
    private val privateTab: Boolean,
    private val downloaded: (DownloadedMedia) -> Unit,
    private val failed: () -> Unit,
) {
    private val app = context.applicationContext
    private val main = Handler(Looper.getMainLooper())
    private class Job(
        val id: String,
        val source: WebExtension.Port,
        val requestedUrls: List<String>,
        val kind: WebMediaKind,
    ) {
        val requestedUrl: String get() = requestedUrls.first()
        var nextSeq = 0
        var busy = false
        @Volatile var cancelled = false
        var buffer: DownloadBuffer? = null
        var url = requestedUrl
        var mime = "application/octet-stream"
        var disposition = ""
    }
    private val jobs = mutableMapOf<String, Job>()

    fun request(source: WebExtension.Port, urls: List<String>, kind: WebMediaKind): Boolean {
        if (jobs.size >= 4) return false
        val preferences = app.getSharedPreferences(app.getString(R.string.preferences_name), Context.MODE_PRIVATE)
        val httpsOnly = preferences.getBoolean("privacy.https-only", TransportShieldPolicy.HTTPS_ONLY_DEFAULT)
        val candidates = urls.asSequence().filter(String::isNotBlank).distinct()
            .filter { url ->
                url.startsWith("blob:", true) || TransportShieldPolicy.allowDownload(url, httpsOnly, privateTab)
            }
            .take(4)
            .toList()
        if (candidates.isEmpty()) return false
        val id = UUID.randomUUID().toString()
        val job = Job(id, source, candidates, kind)
        jobs[id] = job
        return try {
            source.postMessage(
                JSONObject()
                    .put("type", "download")
                    .put("id", id)
                    .put("urls", JSONArray(candidates))
                    .put("kind", kind.name.lowercase()),
            )
            true
        } catch (_: Exception) { jobs.remove(id); false }
    }

    fun receive(source: WebExtension.Port, value: JSONObject) {
        val job = jobs[value.optString("id")] ?: return
        if (source !== job.source) return
        val type = value.optString("type")
        if (type == "downloadError") { cancel(job, notify = true); return }
        if (type !in setOf("downloadMeta", "downloadChunk", "downloadDone")) return
        val seq = value.optInt("seq", -1)
        if (job.busy || seq != job.nextSeq) { cancel(job, notify = true); return }
        job.busy = true
        DownloadIO.files.execute {
            if (job.cancelled) return@execute
            try {
                var finished: File? = null
                when (type) {
                    "downloadMeta" -> {
                        require(seq == 0 && job.buffer == null)
                        val url = value.optString("url", job.requestedUrl)
                        val preferences = app.getSharedPreferences(app.getString(R.string.preferences_name), Context.MODE_PRIVATE)
                        val httpsOnly = preferences.getBoolean("privacy.https-only", TransportShieldPolicy.HTTPS_ONLY_DEFAULT)
                        val isRequestedBlob = job.requestedUrls.any { it.startsWith("blob:") && it == url }
                        require(isRequestedBlob || TransportShieldPolicy.allowDownload(url, httpsOnly, privateTab))
                        job.url = url
                        val responseMime = value.optString("mime").substringBefore(';').trim().take(200).let {
                            if (it.matches(Regex("[a-zA-Z0-9!#$&^_.+*-]+/[a-zA-Z0-9!#$&^_.+*-]+"))) it else "application/octet-stream"
                        }
                        require(job.kind == WebMediaKind.LINK ||
                            (!responseMime.equals("text/html", true) && !responseMime.equals("application/xhtml+xml", true)))
                        job.mime = responseMime
                        job.disposition = value.optString("disposition").take(4096)
                        job.buffer = DownloadBuffer(DownloadIO.temporary(app))
                    }
                    "downloadChunk" -> {
                        val encoded = value.optString("data")
                        require(encoded.length <= 43_692)
                        val bytes = Base64.getDecoder().decode(encoded)
                        requireNotNull(job.buffer).append(value.optLong("offset", -1), bytes)
                    }
                    "downloadDone" -> finished = requireNotNull(job.buffer).finish(value.optLong("total", -1))
                }
                main.post {
                    if (job.cancelled) {
                        DownloadIO.files.execute { job.buffer?.abort(); finished?.delete() }
                        return@post
                    }
                    job.busy = false
                    job.nextSeq++
                    source.postMessage(JSONObject().put("type", "ack").put("id", job.id).put("seq", seq))
                    finished?.let {
                        jobs.remove(job.id)
                        downloaded(DownloadedMedia(it, job.mime, job.url, job.disposition))
                    }
                }
            } catch (_: Exception) {
                main.post { if (!job.cancelled) cancel(job, notify = true) }
            }
        }
    }

    fun disconnected(source: WebExtension.Port) {
        jobs.values.filter { it.source === source }.toList().forEach { cancel(it, notify = false) }
    }

    fun destroy() { jobs.values.toList().forEach { cancel(it, notify = false) } }

    private fun cancel(job: Job, notify: Boolean) {
        job.cancelled = true
        jobs.remove(job.id)
        runCatching { job.source.postMessage(JSONObject().put("type", "cancel").put("id", job.id)) }
        DownloadIO.files.execute { job.buffer?.abort() }
        if (notify) failed()
    }
}

package dev.crow.browser

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Color
import android.os.Handler
import android.os.Looper
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.webkit.MimeTypeMap
import android.webkit.URLUtil
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import org.mozilla.geckoview.WebResponse
import java.io.InputStream
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors

/**
 * Runs downloads: records each item in [DownloadStore], streams bytes from a
 * response, extension transfer, PDF or data URL to a [MediaSaver.Sink], reports
 * progress, supports cancel, then publishes the file and announces completion.
 */
class DownloadCoordinator(
    context: Context,
    private val store: DownloadStore,
    private val onChanged: () -> Unit,
    private val notifyEnabled: () -> Boolean,
) {
    private val app = context.applicationContext
    private val main = Handler(Looper.getMainLooper())
    private val io = Executors.newFixedThreadPool(3)
    private val cancelFlags = ConcurrentHashMap<String, Boolean>()
    private val openStreams = ConcurrentHashMap<String, InputStream>()

    fun downloadResponse(response: WebResponse, privateTab: Boolean): Boolean {
        val body = response.body ?: return false
        val url = response.uri
        val headers = response.headers
        val mime = headers["content-type"].orEmpty().substringBefore(';').trim()
            .ifBlank { "application/octet-stream" }
        val disposition = headers["content-disposition"].orEmpty()
        val length = headers["content-length"]?.trim()?.toLongOrNull()?.takeIf { it > 0 } ?: 0L
        val fallback = app.getString(R.string.download_filename_fallback)
        val filename = WebMediaNames.sanitizeFileName(URLUtil.guessFileName(url, disposition, mime))
            .take(180).ifBlank { fallback }
        return start(url, filename, mime, length, openBody = { body }, cleanup = { runCatching { body.close() } })
    }

    fun downloadMedia(media: DownloadedMedia, title: String?): Boolean {
        val fallback = app.getString(R.string.download_filename_fallback)
        val filename = if (media.url.startsWith("blob:", true)) {
            WebMediaNames.deriveFileName(title, media.mime, fallback, (System.nanoTime() % 1_000_000).toString())
        } else {
            WebMediaNames.sanitizeFileName(URLUtil.guessFileName(media.url, media.disposition, media.mime))
                .take(180).ifBlank { fallback }
        }
        return start(media.url, filename, media.mime, media.file.length(), openBody = { media.file.inputStream() }, cleanup = { media.file.delete() })
    }

    fun downloadStream(name: String, mime: String, url: String, open: () -> InputStream?): Boolean {
        val clean = WebMediaNames.sanitizeFileName(name).take(180).ifBlank { "download.bin" }
        return start(url, clean, mime, 0L, openBody = open)
    }

    private fun start(
        url: String,
        filename: String,
        mime: String,
        totalBytes: Long,
        openBody: () -> InputStream?,
        cleanup: () -> Unit = {},
    ): Boolean {
        val guid = UUID.randomUUID().toString()
        val record = DownloadRecord(
            guid = guid,
            url = url,
            filename = filename,
            state = DownloadState.IN_PROGRESS,
            receivedBytes = 0L,
            totalBytes = totalBytes,
            startedAtMs = System.currentTimeMillis(),
        )
        store.add(record)
        notifyChanged()
        io.execute {
            if (!DownloadIO.streams.tryAcquire()) {
                finishFailed(guid, filename, cleanup, app.getString(R.string.download_failed))
                return@execute
            }
            val sink = MediaSaver.openSink(app, filename, mime)
            if (sink == null) {
                DownloadIO.streams.release()
                finishFailed(guid, filename, cleanup, app.getString(R.string.download_failed))
                return@execute
            }
            val body = try {
                openBody()
            } catch (_: Exception) {
                null
            }
            if (body == null) {
                sink.abort()
                DownloadIO.streams.release()
                finishFailed(guid, filename, cleanup, app.getString(R.string.download_failed))
                return@execute
            }
            openStreams[guid] = body
            var received = 0L
            var lastPush = 0L
            var cancelled = false
            var error: String? = null
            try {
                body.use { input ->
                    val buffer = ByteArray(32_768)
                    while (true) {
                        if (cancelFlags.containsKey(guid)) {
                            cancelled = true
                            break
                        }
                        val read = input.read(buffer)
                        if (read < 0) break
                        if (read == 0) continue
                        sink.output.write(buffer, 0, read)
                        received += read
                        val now = System.currentTimeMillis()
                        if (now - lastPush >= PROGRESS_INTERVAL_MS) {
                            lastPush = now
                            store.update(guid) { item ->
                                item.copy(receivedBytes = received)
                            }
                            notifyChanged()
                        }
                    }
                }
            } catch (_: Exception) {
                if (cancelFlags.containsKey(guid)) cancelled = true else error = app.getString(R.string.download_failed)
            } finally {
                openStreams.remove(guid)
                DownloadIO.streams.release()
                runCatching { cleanup() }
            }
            cancelFlags.remove(guid)
            if (cancelled) {
                sink.abort()
                store.remove(guid)
                notifyChanged()
                return@execute
            }
            if (error != null) {
                sink.abort()
                finishFailed(guid, filename, {}, error, cleanupAlreadyDone = true)
                return@execute
            }
            if (!sink.commit()) {
                finishFailed(guid, filename, {}, app.getString(R.string.download_failed), cleanupAlreadyDone = true)
                return@execute
            }
            val uriText = sink.uri?.toString()
            store.update(guid) { item ->
                item.copy(
                    state = DownloadState.DONE,
                    receivedBytes = received,
                    totalBytes = if (item.totalBytes > 0) item.totalBytes else received,
                    path = uriText,
                    error = null,
                )
            }
            notifyChanged()
            main.post { MediaSaver.announce(app, filename, saved = true, notify = notifyEnabled()) }
        }
        return true
    }

    private fun finishFailed(
        guid: String,
        filename: String,
        cleanup: () -> Unit,
        error: String,
        cleanupAlreadyDone: Boolean = false,
    ) {
        if (!cleanupAlreadyDone) runCatching { cleanup() }
        store.update(guid) { item -> item.copy(state = DownloadState.FAILED, error = error) }
        notifyChanged()
        main.post { MediaSaver.announce(app, filename, saved = false, notify = false) }
    }

    /** Cancels a running download and closes its stream so the worker wakes. */
    fun cancel(guid: String) {
        cancelFlags[guid] = true
        runCatching { openStreams[guid]?.close() }
    }

    fun remove(guid: String) {
        cancel(guid)
        store.remove(guid)
        notifyChanged()
    }

    fun clearFinished() {
        store.clearFinished()
        notifyChanged()
    }

    fun shutdown() {
        cancelFlags.keys.toList().forEach { cancel(it) }
        io.shutdownNow()
    }

    private fun notifyChanged() {
        main.post { onChanged() }
    }

    private companion object {
        const val PROGRESS_INTERVAL_MS = 220L
    }
}

/** Downloads sheet: live records with progress, cancel, open and remove. */
class DownloadsSheet(
    private val context: Context,
    private val overlay: CrowOverlayController,
    private val coordinator: DownloadCoordinator,
    private val store: DownloadStore,
    private val settings: CrowSettings,
    private val onOpenFile: (DownloadRecord) -> Unit,
    private val onDismissed: () -> Unit,
) {
    private var listColumn: LinearLayout? = null
    private var subtitleView: TextView? = null
    private var active = false

    val isOpen: Boolean get() = active

    fun show() {
        active = true
        overlay.showSheet(onDismiss = {
            clearRefs()
            if (active) {
                active = false
                onDismissed()
            }
        }) { column ->
            column.addView(buildHeader())
            column.addView(
                switchRow(
                    title = context.getString(R.string.downloads_notify),
                    subtitle = context.getString(R.string.downloads_notify_note),
                    checked = settings.downloadNotify,
                    onChange = { settings.downloadNotify = it },
                ),
            )
            column.addView(
                switchRow(
                    title = context.getString(R.string.downloads_metered),
                    subtitle = context.getString(R.string.downloads_metered_note),
                    checked = settings.downloadMetered,
                    onChange = { settings.downloadMetered = it },
                ),
            )
            column.addView(View(context).apply { setBackgroundColor(CrowPalette.CARD_BORDER) }, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 1).apply {
                setMargins(context.dpInt(14), context.dpInt(4), context.dpInt(14), context.dpInt(4))
            })
            listColumn = LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(0, context.dpInt(4), 0, context.dpInt(8))
            }
            column.addView(listColumn, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
            render()
        }
    }

    private fun clearRefs() {
        listColumn = null
        subtitleView = null
    }

    fun refresh() {
        if (active) render()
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
        texts.addView(crowText(context, "Downloads", 15f, CrowPalette.TEXT, bold = true))
        subtitleView = crowText(context, "", 11.5f, CrowPalette.MUTED).apply {
            setPadding(0, context.dpInt(3), 0, 0)
        }
        texts.addView(subtitleView)
        row.addView(texts)
        row.addView(
            CrowIconButton(context, CrowIcon.TRASH, "Remove finished downloads", sizeDp = 34, iconDp = 17) {
                coordinator.clearFinished()
                render()
            }.apply { setIconTint(CrowPalette.MUTED) },
        )
        row.addView(
            CrowIconButton(context, CrowIcon.CLOSE, "Close", sizeDp = 34, iconDp = 16) {
                overlay.dismissSheet(notify = true)
            }.apply { setIconTint(CrowPalette.MUTED) },
        )
        return row
    }

    private fun switchRow(title: String, subtitle: String, checked: Boolean, onChange: (Boolean) -> Unit): View {
        val row = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(context.dpInt(18), context.dpInt(7), context.dpInt(18), context.dpInt(7))
        }
        val texts = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        texts.addView(crowText(context, title, 13f, CrowPalette.TEXT))
        texts.addView(
            crowText(context, subtitle, 11f, CrowPalette.MUTED).apply {
                setPadding(0, context.dpInt(2), 0, 0)
            },
        )
        row.addView(texts)
        val toggle = CrowSwitch(context, checked).apply {
            contentDescription = title
            onChanged = onChange
        }
        row.addView(toggle, LinearLayout.LayoutParams(context.dpInt(42), context.dpInt(28)).apply {
            marginStart = context.dpInt(12)
        })
        row.isClickable = true
        row.setOnClickListener { toggle.checked = !toggle.checked }
        return row
    }

    private fun render() {
        val column = listColumn ?: return
        column.removeAllViews()
        val items = store.sorted()
        val activeCount = items.count { it.state == DownloadState.IN_PROGRESS }
        subtitleView?.text = buildString {
            append("${items.size} ${if (items.size == 1) "item" else "items"}")
            if (activeCount > 0) append(" · $activeCount downloading")
        }
        if (items.isEmpty()) {
            column.addView(
                crowText(context, context.getString(R.string.downloads_empty), 12.5f, CrowPalette.FAINT).apply {
                    gravity = Gravity.CENTER
                    setPadding(context.dpInt(16), context.dpInt(26), context.dpInt(16), context.dpInt(26))
                },
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
            )
            return
        }
        items.forEach { record -> column.addView(downloadRow(record)) }
    }

    private fun downloadRow(record: DownloadRecord): View {
        val container = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            background = if (record.state == DownloadState.DONE) {
                rippleDrawable(Color.TRANSPARENT, Color.TRANSPARENT, context.dpF(10))
            } else {
                roundedDrawable(Color.TRANSPARENT, Color.TRANSPARENT, context.dpF(10))
            }
            setPadding(context.dpInt(10), context.dpInt(7), context.dpInt(4), context.dpInt(7))
            if (record.state == DownloadState.DONE) {
                isClickable = true
                isFocusable = true
                setOnClickListener { onOpenFile(record) }
            }
        }
        val line = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        val iconTint = when (record.state) {
            DownloadState.IN_PROGRESS -> CrowPalette.BLUE
            DownloadState.FAILED -> CrowPalette.DANGER
            DownloadState.DONE -> CrowPalette.MUTED
        }
        val iconFrame = FrameLayout(context).apply {
            background = roundedDrawable(CrowPalette.FIELD, CrowPalette.FIELD_BORDER, context.dpF(10))
            addView(
                CrowIconView(context, CrowIcon.DOWNLOAD, iconTint),
                FrameLayout.LayoutParams(context.dpInt(18), context.dpInt(18), Gravity.CENTER),
            )
        }
        line.addView(iconFrame, LinearLayout.LayoutParams(context.dpInt(36), context.dpInt(36)).apply {
            marginEnd = context.dpInt(11)
        })
        val texts = LinearLayout(context).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        }
        texts.addView(
            crowText(context, record.filename, 13.5f, CrowPalette.TEXT).apply {
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.MIDDLE
            },
        )
        val status = when (record.state) {
            DownloadState.IN_PROGRESS -> {
                val received = formatBytes(record.receivedBytes)
                if (record.totalBytes > 0) {
                    val percent = (record.progress * 100).toInt()
                    "Downloading… $percent% · $received of ${formatBytes(record.totalBytes)}"
                } else {
                    "Downloading… $received"
                }
            }
            DownloadState.FAILED -> record.error?.takeIf { it.isNotBlank() } ?: context.getString(R.string.download_failed)
            DownloadState.DONE -> "Done · ${formatBytes(record.receivedBytes)}"
        }
        texts.addView(
            crowText(context, status, 11f, if (record.state == DownloadState.FAILED) CrowPalette.DANGER else CrowPalette.MUTED).apply {
                setPadding(0, context.dpInt(3), 0, 0)
                maxLines = 2
                ellipsize = TextUtils.TruncateAt.END
            },
        )
        line.addView(texts)
        when (record.state) {
            DownloadState.IN_PROGRESS -> line.addView(
                CrowIconButton(context, CrowIcon.CLOSE, "Cancel download", sizeDp = 34, iconDp = 15) {
                    coordinator.cancel(record.guid)
                }.apply { setIconTint(CrowPalette.MUTED) },
            )
            DownloadState.FAILED, DownloadState.DONE -> line.addView(
                CrowIconButton(context, CrowIcon.TRASH, "Remove download", sizeDp = 34, iconDp = 16) {
                    coordinator.remove(record.guid)
                }.apply { setIconTint(CrowPalette.MUTED) },
            )
        }
        container.addView(line, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        if (record.state == DownloadState.IN_PROGRESS && record.totalBytes > 0) {
            container.addView(
                CrowProgressView(context).apply {
                    progress = record.progress.coerceAtLeast(0.02f)
                },
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, context.dpInt(3)).apply {
                    setMargins(context.dpInt(47), context.dpInt(6), context.dpInt(10), 0)
                },
            )
        }
        return container.apply {
            layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                setMargins(context.dpInt(6), 0, context.dpInt(6), 0)
            }
        }
    }

    private companion object {
        fun formatBytes(bytes: Long): String {
            if (bytes < 1024) return "$bytes B"
            val kb = bytes / 1024.0
            if (kb < 1024) return String.format(java.util.Locale.US, "%.1f KB", kb)
            val mb = kb / 1024.0
            if (mb < 1024) return String.format(java.util.Locale.US, "%.1f MB", mb)
            return String.format(java.util.Locale.US, "%.2f GB", mb / 1024.0)
        }
    }
}

/** Opens a finished download through the system viewer. */
internal fun openDownloadedFile(activity: Activity, record: DownloadRecord): Boolean {
    val uri = record.path?.takeIf { it.isNotBlank() }?.let(android.net.Uri::parse) ?: return false
    val extension = record.filename.substringAfterLast('.', "").lowercase()
    val mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension) ?: "*/*"
    val intent = Intent(Intent.ACTION_VIEW).apply {
        setDataAndType(uri, mime)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }
    return try {
        activity.startActivity(intent)
        true
    } catch (_: ActivityNotFoundException) {
        false
    } catch (_: SecurityException) {
        false
    }
}

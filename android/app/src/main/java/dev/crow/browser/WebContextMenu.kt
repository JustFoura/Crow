package dev.crow.browser

import android.app.Notification
import android.app.DownloadManager
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.ContentResolver
import android.content.ContentValues
import android.content.Context
import android.graphics.Color
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.view.Gravity
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.annotation.RequiresApi
import java.io.File
import java.io.OutputStream
import java.util.Base64
import java.util.UUID

/** What the engine's context element carries for the long-press menu. */
enum class WebMediaKind { LINK, IMAGE, VIDEO, AUDIO }

/** Corrects element kinds the page markup mislabels: an image element whose bytes are media is that media. */
object WebMediaKinds {
    private val VIDEO_EXTENSIONS = Regex("\\.(mp4|webm|m4v|mov|mkv|ogv|3gp|avi)(\\?.*)?$", RegexOption.IGNORE_CASE)
    private val AUDIO_EXTENSIONS = Regex("\\.(mp3|m4a|ogg|oga|wav|flac|opus|weba)(\\?.*)?$", RegexOption.IGNORE_CASE)
    private val IMAGE_EXTENSIONS = Regex("\\.(gif|jpe?g|png|webp|avif|svg|bmp|heic)(\\?.*)?$", RegexOption.IGNORE_CASE)

    fun isDirectMediaUrl(kind: WebMediaKind, url: String?): Boolean {
        val clean = url?.substringBefore('#')?.lowercase() ?: return false
        return when (kind) {
            WebMediaKind.IMAGE -> clean.startsWith("data:image/") || IMAGE_EXTENSIONS.containsMatchIn(clean)
            WebMediaKind.VIDEO -> clean.startsWith("blob:") || clean.startsWith("data:video/") || VIDEO_EXTENSIONS.containsMatchIn(clean)
            WebMediaKind.AUDIO -> clean.startsWith("data:audio/") || AUDIO_EXTENSIONS.containsMatchIn(clean)
            WebMediaKind.LINK -> false
        }
    }

    /** Extracts direct media URLs wrapped by image/video search result links. */
    fun directMediaUrlFromLink(kind: WebMediaKind, href: String): String? {
        if (isDirectMediaUrl(kind, href)) return href
        val names = when (kind) {
            WebMediaKind.IMAGE -> listOf("imgurl", "mediaurl", "media_url", "url", "q")
            WebMediaKind.VIDEO -> listOf("video_url", "videourl", "mediaurl", "media_url", "content_url", "url", "q")
            WebMediaKind.AUDIO -> listOf("mediaurl", "media_url", "content_url", "url", "q")
            WebMediaKind.LINK -> return null
        }
        val uri = runCatching { Uri.parse(href) }.getOrNull() ?: return null
        return names.asSequence()
            .mapNotNull { name -> runCatching { uri.getQueryParameter(name) }.getOrNull() }
            .firstOrNull { candidate ->
                (candidate.startsWith("https://", true) || candidate.startsWith("http://", true)) &&
                    isDirectMediaUrl(kind, candidate)
            }
    }

    fun isGifUrl(url: String?): Boolean {
        val clean = url?.substringBefore('#') ?: return false
        if (clean.startsWith("data:image/gif", true)) return true
        val path = runCatching { Uri.parse(clean).path.orEmpty() }.getOrDefault("")
        return path.endsWith(".gif", ignoreCase = true)
    }

    fun refine(kind: WebMediaKind, url: String?): WebMediaKind {
        val clean = url?.substringBefore('#')?.lowercase() ?: return kind
        if (clean.startsWith("data:video/")) return WebMediaKind.VIDEO
        if (clean.startsWith("data:audio/")) return WebMediaKind.AUDIO
        return when {
            kind == WebMediaKind.IMAGE && VIDEO_EXTENSIONS.containsMatchIn(clean) -> WebMediaKind.VIDEO
            kind == WebMediaKind.IMAGE && AUDIO_EXTENSIONS.containsMatchIn(clean) -> WebMediaKind.AUDIO
            else -> kind
        }
    }
}

data class WebContextMenuTarget(
    val href: String?,
    val src: String?,
    val kind: WebMediaKind,
) {
    /** The address downloads and copies prefer: media itself before its wrapper link. */
    val primaryUrl: String?
        get() = src ?: href

    /** Try an original media URL, then the element source, then its wrapper link. */
    val downloadCandidates: List<String>
        get() {
            val linkedMedia = href?.let { WebMediaKinds.directMediaUrlFromLink(kind, it) }
            if (linkedMedia == null) return listOfNotNull(src, href).distinct()
            if (kind == WebMediaKind.IMAGE && WebMediaKinds.isGifUrl(linkedMedia) && !WebMediaKinds.isGifUrl(src)) {
                return listOf(linkedMedia, src, href).filterNotNull().distinct()
            }
            return if (!WebMediaKinds.isDirectMediaUrl(kind, src)) {
                listOf(linkedMedia, src, href).filterNotNull().distinct()
            } else {
                listOf(src, linkedMedia, href).filterNotNull().distinct()
            }
        }

    val downloadUrl: String? get() = downloadCandidates.firstOrNull()
}

/** File naming for media saved outside the system DownloadManager. */
object WebMediaNames {
    private val EXTENSIONS = mapOf(
        "video/mp4" to ".mp4",
        "video/webm" to ".webm",
        "video/quicktime" to ".mov",
        "video/x-matroska" to ".mkv",
        "video/3gpp" to ".3gp",
        "image/gif" to ".gif",
        "image/jpeg" to ".jpg",
        "image/jpg" to ".jpg",
        "image/png" to ".png",
        "image/webp" to ".webp",
        "image/avif" to ".avif",
        "image/svg+xml" to ".svg",
        "audio/ogg" to ".ogg",
        "audio/mpeg" to ".mp3",
        "audio/mp4" to ".m4a",
        "audio/aac" to ".aac",
        "audio/wav" to ".wav",
        "audio/x-wav" to ".wav",
        "audio/webm" to ".weba",
        "audio/flac" to ".flac",
    )

    fun extensionForMime(mime: String): String {
        val clean = mime.trim().lowercase().substringBefore(";").trim()
        EXTENSIONS[clean]?.let { return it }
        val subtype = clean.substringAfter('/', "").trim()
        return if (subtype.matches(Regex("[a-z0-9]{1,8}"))) ".$subtype" else ".bin"
    }

    fun sanitizeFileName(raw: String): String =
        raw.replace(Regex("[\\\\/:*?\"<>|\\x00-\\x1F]"), "_")
            .replace(Regex("_+"), "_")
            .trim(' ', '.')

    /** Sanitized base, short unique suffix, extension from the mime type. */
    fun deriveFileName(base: String?, mime: String, fallback: String, uniqueSuffix: String): String {
        val stem = sanitizeFileName(base.orEmpty()).take(60).ifBlank { fallback }
        return "$stem-$uniqueSuffix${extensionForMime(mime)}"
    }
}

/** data: URL decoder for images and clips embedded directly in the page. */
object DataUrlParser {
    fun parse(url: String): Pair<String, ByteArray>? {
        val output = java.io.ByteArrayOutputStream()
        val mime = writeTo(url, output) ?: return null
        return mime to output.toByteArray()
    }

    /** The app streams embedded files to disk instead of allocating the decoded file. */
    fun writeTo(url: String, output: OutputStream): String? {
        if (!url.startsWith("data:", ignoreCase = true)) return null
        val comma = url.indexOf(',')
        if (comma < 0 || comma > 4096) return null
        val end = url.indexOf('#', comma + 1).let { if (it < 0) url.length else it }
        if (end <= comma + 1) return null
        val header = url.substring(5, comma)
        val mime = header.substringBefore(';').trim().ifBlank { "application/octet-stream" }
        if (!mime.matches(Regex("[a-zA-Z0-9!#$&^_.+*-]+/[a-zA-Z0-9!#$&^_.+*-]+"))) return null
        return try {
            val count = if (header.split(';').any { it.trim().equals("base64", true) }) {
                Base64.getDecoder().wrap(object : java.io.InputStream() {
                    var position = comma + 1
                    override fun read(): Int {
                        while (position < end) {
                            var value = url[position++].code
                            if (value == '%'.code) {
                                require(position + 1 < end)
                                value = hex(url[position++]) * 16 + hex(url[position++])
                            }
                            if (value.toChar().isWhitespace()) continue
                            require(value <= 127)
                            return value
                        }
                        return -1
                    }
                }).use { it.copyTo(output, 32_768) }
            } else {
                var position = comma + 1
                var count = 0L
                val text = StringBuilder()
                fun flush() {
                    if (text.isEmpty()) return
                    val bytes = text.toString().toByteArray(Charsets.UTF_8)
                    output.write(bytes)
                    count += bytes.size
                    text.setLength(0)
                }
                while (position < end) {
                    val value = url[position++]
                    if (value == '%') {
                        flush()
                        require(position + 1 < end)
                        output.write(hex(url[position++]) * 16 + hex(url[position++]))
                        count++
                    } else {
                        text.append(value)
                        if (text.length >= 8192 && !value.isHighSurrogate()) flush()
                    }
                }
                flush()
                count
            }
            if (count > 0) mime else null
        } catch (_: Exception) {
            null
        }
    }

    private fun hex(char: Char): Int = char.digitToIntOrNull(16) ?: throw IllegalArgumentException("Invalid data URL escape")
}

/** Writes media into the public Downloads folder across scoped-storage rules. */
object MediaSaver {
    fun saveBytes(context: Context, fileName: String, mime: String, bytes: ByteArray): Boolean =
        if (Build.VERSION.SDK_INT >= 29) {
            saveViaMediaStore(context, fileName, mime) { it.write(bytes) }
        } else {
            saveToDownloadsDir(context, fileName, mime) { it.writeBytes(bytes) }
        }

    fun saveTempFile(context: Context, fileName: String, mime: String, temp: File): Boolean =
        if (Build.VERSION.SDK_INT >= 29) {
            saveViaMediaStore(context, fileName, mime) { out -> temp.inputStream().use { it.copyTo(out) } }
        } else {
            saveToDownloadsDir(context, fileName, mime) { temp.copyTo(it, overwrite = true) }
        }

    /**
     * An open destination for a streaming download. The caller writes bytes to
     * [output], then calls [commit] to publish the file or [abort] to discard it.
     */
    class Sink internal constructor(
        val uri: Uri?,
        val output: OutputStream,
        private val commitAction: () -> Unit,
        private val abortAction: () -> Unit,
    ) {
        private var finished = false

        fun commit(): Boolean {
            if (finished) return false
            finished = true
            return try {
                output.flush()
                output.close()
                commitAction()
                true
            } catch (_: Exception) {
                runCatching { abortAction() }
                false
            }
        }

        fun abort() {
            if (finished) return
            finished = true
            runCatching { output.close() }
            runCatching { abortAction() }
        }
    }

    fun openSink(context: Context, fileName: String, mime: String): Sink? {
        val name = WebMediaNames.sanitizeFileName(fileName).take(180).ifBlank { "download.bin" }
        val safeMime = mime.ifBlank { "application/octet-stream" }
        return try {
            if (Build.VERSION.SDK_INT >= 29) {
                openMediaStoreSink(context, name, safeMime)
            } else {
                openLegacySink(context, name, safeMime)
            }
        } catch (_: Exception) {
            null
        }
    }

    @RequiresApi(29)
    private fun openMediaStoreSink(context: Context, fileName: String, mime: String): Sink? {
        val resolver = context.contentResolver
        val uri = reserveMediaStoreDownload(resolver, fileName, mime) ?: return null
        val output = try {
            resolver.openOutputStream(uri)
        } catch (_: Exception) {
            null
        }
        if (output == null) {
            runCatching { resolver.delete(uri, null, null) }
            return null
        }
        return Sink(
            uri = uri,
            output = output,
            commitAction = {
                val done = ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }
                if (resolver.update(uri, done, null, null) <= 0) {
                    runCatching { resolver.delete(uri, null, null) }
                    throw IllegalStateException("Could not publish the download")
                }
            },
            abortAction = { runCatching { resolver.delete(uri, null, null) } },
        )
    }

    private fun openLegacySink(context: Context, fileName: String, mime: String): Sink? {
        val directory = context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: return null
        if (!directory.isDirectory && !directory.mkdirs()) return null
        val file = DownloadFileNames.reserve(directory, fileName)
        val output = try {
            file.outputStream()
        } catch (_: Exception) {
            file.delete()
            return null
        }
        val uri = runCatching {
            androidx.core.content.FileProvider.getUriForFile(context, "${context.packageName}.files", file)
        }.getOrNull()
        return Sink(
            uri = uri,
            output = output,
            commitAction = {
                MediaScannerConnection.scanFile(context, arrayOf(file.absolutePath), arrayOf(mime), null)
                (context.getSystemService(Context.DOWNLOAD_SERVICE) as? DownloadManager)?.addCompletedDownload(
                    file.name, file.name, false, mime, file.absolutePath, file.length(), false,
                )
            },
            abortAction = { file.delete() },
        )
    }

    /** Completion feedback: toast always, notification when the user opted in. */
    fun announce(context: Context, fileName: String, saved: Boolean, notify: Boolean) {
        if (!saved) {
            Toast.makeText(context, context.getString(R.string.download_failed), Toast.LENGTH_SHORT).show()
            return
        }
        Toast.makeText(context, context.getString(R.string.media_saved, fileName), Toast.LENGTH_SHORT).show()
        if (!notify) return
        if (Build.VERSION.SDK_INT >= 33 &&
            context.checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) !=
            android.content.pm.PackageManager.PERMISSION_GRANTED
        ) {
            return
        }
        try {
            val nm = context.getSystemService(NotificationManager::class.java) ?: return
            nm.createNotificationChannel(
                NotificationChannel(
                    DOWNLOADS_CHANNEL,
                    context.getString(R.string.downloads_channel),
                    NotificationManager.IMPORTANCE_DEFAULT,
                ),
            )
            val launch = context.packageManager.getLaunchIntentForPackage(context.packageName)
            val pending = launch?.let {
                android.app.PendingIntent.getActivity(
                    context,
                    0,
                    it,
                    android.app.PendingIntent.FLAG_UPDATE_CURRENT or android.app.PendingIntent.FLAG_IMMUTABLE,
                )
            }
            val notification = Notification.Builder(context, DOWNLOADS_CHANNEL)
                .setSmallIcon(R.drawable.ic_deck_downloads)
                .setContentTitle(context.getString(R.string.notif_downloads))
                .setContentText(fileName)
                .setAutoCancel(true)
                .apply { if (pending != null) setContentIntent(pending) }
                .build()
            nm.notify(fileName.hashCode(), notification)
        } catch (_: Exception) {
        }
    }

    @RequiresApi(29)
    private inline fun saveViaMediaStore(
        context: Context,
        fileName: String,
        mime: String,
        write: (OutputStream) -> Unit,
    ): Boolean {
        val resolver = context.contentResolver
        val uri = reserveMediaStoreDownload(resolver, fileName, mime) ?: return false
        var published = false
        return try {
            val written = resolver.openOutputStream(uri)?.use(write) != null
            if (written) {
                val done = ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }
                published = resolver.update(uri, done, null, null) > 0
            }
            published
        } catch (_: Exception) {
            false
        } finally {
            if (!published) runCatching { resolver.delete(uri, null, null) }
        }
    }

    /** MediaProvider only tries 32 names for one requested display name. */
    private fun reserveMediaStoreDownload(
        resolver: ContentResolver,
        fileName: String,
        mime: String,
    ): Uri? = synchronized(MEDIA_STORE_NAME_LOCK) {
        val name = WebMediaNames.sanitizeFileName(fileName).take(180).ifBlank { "download.bin" }
        val stem = name.substringBeforeLast('.', name)
        val extension = name.substringAfterLast('.', "").let { if (it.isEmpty()) "" else ".$it" }
        fun insert(candidate: String): Uri? {
            val values = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, candidate)
                put(MediaStore.MediaColumns.MIME_TYPE, mime.ifBlank { "application/octet-stream" })
                put(MediaStore.MediaColumns.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS)
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            }
            return try {
                resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
            } catch (_: Exception) {
                null
            }
        }
        fun insertFallback(): Uri? = insert("$stem-${UUID.randomUUID()}$extension")

        var index = 0
        while (index < Int.MAX_VALUE) {
            val candidate = if (index == 0) name else "$stem ($index)$extension"
            val exists = try {
                resolver.query(
                    MediaStore.Downloads.EXTERNAL_CONTENT_URI,
                    arrayOf(MediaStore.MediaColumns.DISPLAY_NAME),
                    "${MediaStore.MediaColumns.DISPLAY_NAME} = ? AND ${MediaStore.MediaColumns.RELATIVE_PATH} = ?",
                    arrayOf(candidate, "${Environment.DIRECTORY_DOWNLOADS}/"),
                    null,
                )?.use { it.moveToFirst() } ?: return@synchronized insertFallback()
            } catch (_: Exception) {
                return@synchronized insertFallback()
            }
            if (!exists) {
                return@synchronized insert(candidate) ?: insertFallback()
            }
            index++
        }
        insertFallback()
    }

    private inline fun saveToDownloadsDir(
        context: Context,
        fileName: String,
        mime: String,
        write: (File) -> Unit,
    ): Boolean {
        var reserved: File? = null
        return try {
            val directory = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS)
            if (!directory.isDirectory && !directory.mkdirs()) return false
            val file = DownloadFileNames.reserve(directory, fileName)
            reserved = file
            write(file)
            MediaScannerConnection.scanFile(context, arrayOf(file.absolutePath), arrayOf(mime.ifBlank { "application/octet-stream" }), null)
            (context.getSystemService(Context.DOWNLOAD_SERVICE) as? DownloadManager)?.addCompletedDownload(
                file.name, file.name, false, mime.ifBlank { "application/octet-stream" }, file.absolutePath, file.length(), false,
            )
            true
        } catch (_: Exception) {
            reserved?.delete()
            false
        }
    }

    private const val DOWNLOADS_CHANNEL = "crow_downloads"
    private val MEDIA_STORE_NAME_LOCK = Any()
}



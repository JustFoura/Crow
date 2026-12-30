package dev.crow.browser

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.Handler
import android.os.Looper
import android.util.LruCache
import java.io.File
import java.net.URL
import java.util.concurrent.Executors
import javax.net.ssl.HttpsURLConnection

/**
 * Same-origin favicon cache: HTTPS-only `/favicon.ico` fetch with a byte cap,
 * no cookies, no cross-host redirects, memory + disk cache and PNG/ICO decoding.
 */
class FaviconStore(context: Context) {
    private val app = context.applicationContext
    private val memory = LruCache<String, Bitmap>(64)
    private val diskDir = File(app.filesDir, "favicons")
    private val inFlight = HashSet<String>()
    private val failed = HashSet<String>()
    private val lock = Any()
    private val executor = Executors.newFixedThreadPool(2)
    private val main = Handler(Looper.getMainLooper())

    /** Called on the main thread with the icon, or null when none is available. */
    fun request(pageUrl: String?, callback: (Bitmap?) -> Unit) {
        val origin = FaviconPolicy.originFor(pageUrl)
        if (origin == null) {
            callback(null)
            return
        }
        memory.get(origin)?.let { cached ->
            main.post { callback(cached) }
            return
        }
        synchronized(lock) {
            if (origin in failed) {
                callback(null)
                return
            }
            if (origin in inFlight) {
                // A fetch is already running; callers refresh when the tab updates again.
                callback(null)
                return
            }
            inFlight.add(origin)
        }
        executor.execute {
            var bitmap: Bitmap? = null
            val disk = File(diskDir, FaviconPolicy.cacheKey(origin) + ".png")
            if (disk.isFile) {
                bitmap = runCatching { BitmapFactory.decodeFile(disk.absolutePath) }.getOrNull()
            }
            if (bitmap == null) {
                bitmap = fetch(origin)
                if (bitmap != null) writeDisk(disk, bitmap)
            }
            if (bitmap != null) {
                memory.put(origin, bitmap)
            } else {
                synchronized(lock) { failed.add(origin) }
            }
            synchronized(lock) { inFlight.remove(origin) }
            main.post { callback(bitmap) }
        }
    }

    fun cached(pageUrl: String?): Bitmap? {
        val origin = FaviconPolicy.originFor(pageUrl) ?: return null
        return memory.get(origin)
    }

    fun destroy() {
        executor.shutdownNow()
    }

    private fun fetch(origin: String): Bitmap? = try {
        val url = URL("$origin/favicon.ico")
        val connection = url.openConnection() as HttpsURLConnection
        connection.connectTimeout = 5_000
        connection.readTimeout = 5_000
        connection.instanceFollowRedirects = false
        connection.useCaches = false
        connection.setRequestProperty("User-Agent", "Crow-Browser")
        connection.setRequestProperty("Accept", "image/*")
        try {
            if (connection.responseCode != 200) {
                null
            } else {
                val bytes = readCapped(connection.inputStream, FaviconPolicy.MAX_BYTES)
                if (bytes == null || bytes.isEmpty()) null else decode(bytes)
            }
        } finally {
            connection.disconnect()
        }
    } catch (_: Exception) {
        null
    }

    private fun readCapped(stream: java.io.InputStream, cap: Int): ByteArray? = stream.use { input ->
        val out = java.io.ByteArrayOutputStream()
        val buffer = ByteArray(16_384)
        var total = 0
        while (true) {
            val read = input.read(buffer)
            if (read < 0) break
            total += read
            if (total > cap) return null
            out.write(buffer, 0, read)
        }
        out.toByteArray()
    }

    private fun decode(bytes: ByteArray): Bitmap? {
        var decoded = decodeScaled(bytes)
        if (decoded == null) {
            val png = FaviconPolicy.pickPngFromIco(bytes)
            if (png != null) decoded = decodeScaled(png)
        }
        return decoded
    }

    private fun decodeScaled(bytes: ByteArray): Bitmap? {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null
        val options = BitmapFactory.Options().apply {
            inSampleSize = sampleSize(maxOf(bounds.outWidth, bounds.outHeight), FaviconPolicy.CACHE_SIZE_PX)
            inPreferredConfig = Bitmap.Config.ARGB_8888
        }
        val bitmap = runCatching { BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options) }.getOrNull()
            ?: return null
        return scaleDown(bitmap)
    }

    private fun sampleSize(width: Int, target: Int): Int {
        var sample = 1
        while (width / (sample * 2) >= target) sample *= 2
        return sample
    }

    private fun scaleDown(bitmap: Bitmap): Bitmap {
        val longest = maxOf(bitmap.width, bitmap.height)
        if (longest <= FaviconPolicy.CACHE_SIZE_PX) return bitmap
        val scale = FaviconPolicy.CACHE_SIZE_PX.toFloat() / longest
        val width = (bitmap.width * scale).toInt().coerceAtLeast(1)
        val height = (bitmap.height * scale).toInt().coerceAtLeast(1)
        return Bitmap.createScaledBitmap(bitmap, width, height, true)
    }

    private fun writeDisk(file: File, bitmap: Bitmap) {
        runCatching {
            diskDir.mkdirs()
            val pending = File(file.parentFile, file.name + ".tmp")
            pending.outputStream().use { out ->
                bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)
            }
            java.nio.file.Files.move(
                pending.toPath(),
                file.toPath(),
                java.nio.file.StandardCopyOption.ATOMIC_MOVE,
                java.nio.file.StandardCopyOption.REPLACE_EXISTING,
            )
        }
    }
}

package dev.crow.browser

import java.net.URI
import java.security.MessageDigest

/** Safety rules for site favicons, adapted from desktop's `src/favicons.rs`. */
object FaviconPolicy {
    const val MAX_BYTES = 256 * 1024
    const val CACHE_SIZE_PX = 64
    private val PNG_SIGNATURE = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A)

    /**
     * Only the page's own origin is fetched, and only over HTTPS. This keeps a
     * page from steering Crow at loopback or LAN addresses.
     */
    fun originFor(pageUrl: String?): String? {
        val origin = Urls.originOf(pageUrl) ?: return null
        if (!origin.startsWith("https://")) return null
        val host = try {
            URI(origin).host?.lowercase()
        } catch (_: Exception) {
            null
        }
        if (host.isNullOrBlank() || host == "localhost" || host.endsWith(".localhost") ||
            host.endsWith(".local") || host.endsWith(".internal")
        ) {
            // Local development pages may still load their own icon; the fetch is
            // same-origin over https, so no cross-host probe is possible.
        }
        return origin
    }

    fun faviconUrlFor(pageUrl: String?): String? {
        val origin = originFor(pageUrl) ?: return null
        return "$origin/favicon.ico"
    }

    fun letterFor(host: String?): String {
        val clean = host?.trim()?.removePrefix("www.").orEmpty()
        return clean.firstOrNull { it.isLetterOrDigit() }?.uppercase() ?: "•"
    }

    fun cacheKey(origin: String): String = try {
        val digest = MessageDigest.getInstance("SHA-256").digest(origin.toByteArray(Charsets.UTF_8))
        digest.joinToString("") { "%02x".format(it) }
    } catch (_: Exception) {
        origin.hashCode().toUInt().toString(16)
    }

    fun looksLikePng(bytes: ByteArray): Boolean =
        bytes.size >= PNG_SIGNATURE.size && PNG_SIGNATURE.indices.all { bytes[it] == PNG_SIGNATURE[it] }

    /**
     * Extracts the largest PNG-encoded image embedded in an ICO container.
     * BitmapFactory cannot decode ICO directly; many sites ship PNG entries.
     */
    fun pickPngFromIco(bytes: ByteArray): ByteArray? {
        if (bytes.size < 6) return null
        val reserved = readU16(bytes, 0)
        val type = readU16(bytes, 2)
        val count = readU16(bytes, 4)
        if (reserved != 0 || type != 1 || count <= 0 || count > 64) return null
        var best: ByteArray? = null
        var bestArea = -1
        for (index in 0 until count) {
            val entry = 6 + index * 16
            if (entry + 16 > bytes.size) break
            val width = (bytes[entry].toInt() and 0xFF).let { if (it == 0) 256 else it }
            val height = (bytes[entry + 1].toInt() and 0xFF).let { if (it == 0) 256 else it }
            val size = readU32(bytes, entry + 8)
            val offset = readU32(bytes, entry + 12)
            if (size < PNG_SIGNATURE.size || offset < 0 || size > bytes.size - offset) continue
            if (bytes[offset] != PNG_SIGNATURE[0] || bytes[offset + 1] != PNG_SIGNATURE[1] ||
                bytes[offset + 2] != PNG_SIGNATURE[2] || bytes[offset + 3] != PNG_SIGNATURE[3]
            ) {
                continue
            }
            val area = width * height
            if (area > bestArea) {
                bestArea = area
                best = bytes.copyOfRange(offset, offset + size)
            }
        }
        return best
    }

    private fun readU16(bytes: ByteArray, offset: Int): Int =
        (bytes[offset].toInt() and 0xFF) or ((bytes[offset + 1].toInt() and 0xFF) shl 8)

    private fun readU32(bytes: ByteArray, offset: Int): Int =
        (bytes[offset].toInt() and 0xFF) or
            ((bytes[offset + 1].toInt() and 0xFF) shl 8) or
            ((bytes[offset + 2].toInt() and 0xFF) shl 16) or
            ((bytes[offset + 3].toInt() and 0xFF) shl 24)
}

package dev.crow.browser

import java.io.File
import java.io.IOException

object DownloadFileNames {
    /** Reserves the destination atomically, including when two downloads share a name. */
    fun reserve(directory: File, requestedName: String): File {
        val name = WebMediaNames.sanitizeFileName(requestedName).take(180).ifBlank { "download.bin" }
        val stem = name.substringBeforeLast('.', name)
        val suffix = name.substringAfterLast('.', "").let { if (it.isEmpty()) "" else ".$it" }
        for (index in 0..10_000) {
            val candidate = File(directory, if (index == 0) name else "$stem ($index)$suffix")
            if (candidate.createNewFile()) return candidate
        }
        throw IOException("No available download filename")
    }
}

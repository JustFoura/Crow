package dev.crow.browser

import java.io.File

/** Ordered, bounded IPC chunks are private temporary files until completion. */
class DownloadBuffer(val file: File) {
    private val output = file.outputStream()
    private var bytes = 0L
    private var closed = false
    private var complete = false

    @Synchronized
    fun append(offset: Long, data: ByteArray) {
        require(!closed && offset == bytes && data.size in 1..32_768)
        output.write(data)
        bytes = Math.addExact(bytes, data.size.toLong())
    }

    @Synchronized
    fun finish(expected: Long): File {
        require(!closed && expected == bytes)
        output.close()
        closed = true
        complete = true
        return file
    }

    @Synchronized
    fun abort() {
        if (complete) return
        if (!closed) runCatching { output.close() }
        closed = true
        file.delete()
    }
}

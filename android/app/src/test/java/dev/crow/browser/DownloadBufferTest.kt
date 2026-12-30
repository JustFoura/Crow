package dev.crow.browser

import java.nio.file.Files
import org.junit.Assert.*
import org.junit.Test

class DownloadBufferTest {
    @Test
    fun orderedChunksPublishOnlyAtTheVerifiedLength() {
        val dir = Files.createTempDirectory("crow-transfer-test").toFile()
        try {
            val file = dir.resolve("test.part")
            val buffer = DownloadBuffer(file)
            buffer.append(0, byteArrayOf(1, 2))
            buffer.append(2, byteArrayOf(3))
            assertEquals(file, buffer.finish(3))
            assertArrayEquals(byteArrayOf(1, 2, 3), file.readBytes())
            buffer.abort()
            assertTrue(file.exists())
        } finally { dir.deleteRecursively() }
    }

    @Test
    fun rejectedOffsetsAndIncompleteTransfersCannotBecomeSavedFiles() {
        val dir = Files.createTempDirectory("crow-transfer-test").toFile()
        try {
            val file = dir.resolve("test.part")
            val buffer = DownloadBuffer(file)
            buffer.append(0, byteArrayOf(1))
            assertThrows(IllegalArgumentException::class.java) { buffer.append(0, byteArrayOf(2)) }
            assertThrows(IllegalArgumentException::class.java) { buffer.finish(2) }
            assertThrows(IllegalArgumentException::class.java) { buffer.append(1, ByteArray(32_769)) }
            buffer.abort()
            assertFalse(file.exists())
        } finally { dir.deleteRecursively() }
    }
}

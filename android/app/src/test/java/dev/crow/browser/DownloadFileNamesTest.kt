package dev.crow.browser

import java.nio.file.Files
import java.util.concurrent.Executors
import org.junit.Assert.*
import org.junit.Test

class DownloadFileNamesTest {
    @Test
    fun concurrentSavesCannotOverwriteEachOtherOrAnExistingFile() {
        val dir = Files.createTempDirectory("crow-names-test").toFile()
        val executor = Executors.newFixedThreadPool(4)
        try {
            dir.resolve("clip.mp4").writeText("existing download")
            val futures = (1..12).map { executor.submit<java.io.File> { DownloadFileNames.reserve(dir, "clip.mp4") } }
            val files = futures.map { it.get() }
            assertEquals(12, files.toSet().size)
            assertEquals("existing download", dir.resolve("clip.mp4").readText())
            assertTrue(files.all { it.isFile && it.parentFile == dir })
        } finally { executor.shutdown(); dir.deleteRecursively() }
    }

    @Test
    fun filenamesCannotEscapeTheDownloadDirectory() {
        val dir = Files.createTempDirectory("crow-names-test").toFile()
        try {
            val file = DownloadFileNames.reserve(dir, "../../escaped\u0000.bin")
            assertEquals(dir.canonicalFile, file.parentFile.canonicalFile)
            assertFalse(file.name.contains('/'))
            assertFalse(file.name.contains('\u0000'))
        } finally { dir.deleteRecursively() }
    }
}

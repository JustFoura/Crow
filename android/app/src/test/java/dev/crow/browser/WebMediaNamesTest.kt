package dev.crow.browser

import org.junit.Assert.assertEquals
import org.junit.Test

class WebMediaNamesTest {
    @Test
    fun knownMimesMapToFriendlyExtensions() {
        assertEquals(".mp4", WebMediaNames.extensionForMime("video/mp4"))
        assertEquals(".gif", WebMediaNames.extensionForMime("image/gif"))
        assertEquals(".jpg", WebMediaNames.extensionForMime("image/jpeg"))
        assertEquals(".webm", WebMediaNames.extensionForMime("video/webm"))
        assertEquals(".ogg", WebMediaNames.extensionForMime("audio/ogg"))
    }

    @Test
    fun mimeParametersAreIgnored() {
        assertEquals(".mp4", WebMediaNames.extensionForMime("video/mp4; codecs=avc1"))
    }

    @Test
    fun unknownMimesFallBackToSubtypeOrBin() {
        assertEquals(".xyz", WebMediaNames.extensionForMime("application/xyz"))
        assertEquals(".bin", WebMediaNames.extensionForMime(""))
        assertEquals(".bin", WebMediaNames.extensionForMime("weird"))
    }

    @Test
    fun sanitizeStripsPathAndControlCharacters() {
        assertEquals("a_b_c", WebMediaNames.sanitizeFileName("a/b\\c"))
        assertEquals("coloned_name", WebMediaNames.sanitizeFileName("coloned:name"))
        assertEquals("tidy", WebMediaNames.sanitizeFileName("  .tidy. "))
        assertEquals("_", WebMediaNames.sanitizeFileName("///"))
    }

    @Test
    fun deriveFileNameBuildsStemSuffixExtension() {
        val name = WebMediaNames.deriveFileName("My Video", "video/mp4", "download", "1760000000")
        assertEquals("My Video-1760000000.mp4", name)
    }

    @Test
    fun deriveFileNameFallsBackWhenBaseIsEmpty() {
        val name = WebMediaNames.deriveFileName("", "image/gif", "download", "1")
        assertEquals("download-1.gif", name)
    }

    @Test
    fun deriveFileNameTruncatesLongBases() {
        val name = WebMediaNames.deriveFileName("x".repeat(200), "video/webm", "download", "2")
        assertEquals("x".repeat(60) + "-2.webm", name)
    }
}

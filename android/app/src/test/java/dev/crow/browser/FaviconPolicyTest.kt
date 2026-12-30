package dev.crow.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class FaviconPolicyTest {
    private val png = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3, 4)

    @Test
    fun iconsAreOnlyFetchedFromTheSameHttpsOrigin() {
        assertEquals("https://news.example", FaviconPolicy.originFor("https://news.example/story?id=1"))
        assertNull(FaviconPolicy.originFor("http://news.example/"))
        assertNull(FaviconPolicy.originFor("file:///tmp/a.html"))
        assertNull(FaviconPolicy.originFor(null))
        assertEquals("https://news.example/favicon.ico", FaviconPolicy.faviconUrlFor("https://news.example/a"))
    }

    @Test
    fun letterAndCacheKeyAreStable() {
        assertEquals("N", FaviconPolicy.letterFor("www.news.example"))
        assertEquals("•", FaviconPolicy.letterFor(""))
        val first = FaviconPolicy.cacheKey("https://a.example")
        val second = FaviconPolicy.cacheKey("https://a.example")
        assertEquals(first, second)
        assertEquals(64, first.length)
        assertTrue(first != FaviconPolicy.cacheKey("https://b.example"))
    }

    @Test
    fun icoContainerPicksLargestEmbeddedPng() {
        assertTrue(FaviconPolicy.looksLikePng(png))
        val small = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 9)
        val ico = buildIco(listOf(16 to small, 32 to png))
        assertEquals(png.toList(), FaviconPolicy.pickPngFromIco(ico)?.toList())
        assertNull(FaviconPolicy.pickPngFromIco(byteArrayOf(0, 1, 2)))
        assertNotNull(FaviconPolicy.pickPngFromIco(ico))
    }

    private fun buildIco(entries: List<Pair<Int, ByteArray>>): ByteArray {
        val header = 6 + entries.size * 16
        val out = ArrayList<Byte>()
        fun u16(value: Int) {
            out.add((value and 0xFF).toByte())
            out.add(((value shr 8) and 0xFF).toByte())
        }
        fun u32(value: Int) {
            u16(value and 0xFFFF)
            u16((value shr 16) and 0xFFFF)
        }
        u16(0)
        u16(1)
        u16(entries.size)
        var offset = header
        entries.forEach { (size, data) ->
            out.add(size.toByte())
            out.add(size.toByte())
            out.add(0)
            out.add(0)
            u16(1)
            u16(32)
            u32(data.size)
            u32(offset)
            offset += data.size
        }
        entries.forEach { (_, data) -> data.forEach { out.add(it) } }
        return out.toByteArray()
    }
}

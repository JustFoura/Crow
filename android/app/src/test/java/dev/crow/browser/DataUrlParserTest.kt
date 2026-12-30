package dev.crow.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertArrayEquals
import org.junit.Test

class DataUrlParserTest {
    @Test
    fun decodesBase64Payloads() {
        val parsed = DataUrlParser.parse("data:text/plain;charset=utf-8;base64,aGVsbG8=")
        assertEquals("text/plain", parsed?.first)
        assertEquals("hello", String(parsed?.second ?: ByteArray(0)))
    }

    @Test
    fun decodesUrlEncodedPayloads() {
        val parsed = DataUrlParser.parse("data:text/plain,hello%20world")
        assertEquals("text/plain", parsed?.first)
        assertEquals("hello world", String(parsed?.second ?: ByteArray(0)))
    }

    @Test
    fun missingMimeDefaultsToOctetStream() {
        val parsed = DataUrlParser.parse("data:;base64,aGVsbG8=")
        assertEquals("application/octet-stream", parsed?.first)
    }

    @Test
    fun rejectsNonDataUrlsAndMalformedPayloads() {
        assertNull(DataUrlParser.parse("https://example.com/file.gif"))
        assertNull(DataUrlParser.parse("data:image/gif"))
        assertNull(DataUrlParser.parse("data:image/gif;base64,"))
        assertNull(DataUrlParser.parse("data:image/gif;base64,!!!not-base64!!!"))
    }

    @Test
    fun preservesLiteralPlusAndBinaryPercentEncodedBytes() {
        assertEquals("a+b", String(DataUrlParser.parse("data:text/plain,a+b")!!.second))
        assertArrayEquals(byteArrayOf(0, -1, 43), DataUrlParser.parse("data:application/octet-stream,%00%FF+")!!.second)
        assertEquals("hello", String(DataUrlParser.parse("data:text/plain;base64,aGVsbG8%3D#fragment")!!.second))
    }

    @Test
    fun streamedDecodingDoesNotNeedAWholeDecodedFileInMemory() {
        var count = 0
        val output = object : java.io.OutputStream() {
            override fun write(value: Int) { count++ }
            override fun write(bytes: ByteArray, offset: Int, length: Int) {
                check(length <= 32_768)
                count += length
            }
        }
        assertEquals("text/plain", DataUrlParser.writeTo("data:text/plain;base64," + java.util.Base64.getEncoder().encodeToString(ByteArray(100_000) { 97 }), output))
        assertEquals(100_000, count)
    }
}

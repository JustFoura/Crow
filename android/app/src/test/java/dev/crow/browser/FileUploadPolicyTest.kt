package dev.crow.browser

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class FileUploadPolicyTest {
    @Test
    fun onlyGrantedContentProviderUrisMayBeUploaded() {
        assertTrue(FileUploadPolicy.acceptsScheme("content"))
        assertTrue(FileUploadPolicy.acceptsScheme("CONTENT"))
        assertFalse(FileUploadPolicy.acceptsScheme("file"))
        assertFalse(FileUploadPolicy.acceptsScheme("https"))
        assertFalse(FileUploadPolicy.acceptsScheme("data"))
        assertFalse(FileUploadPolicy.acceptsScheme(null))
    }
}

package dev.crow.browser

object FileUploadPolicy {
    fun acceptsScheme(scheme: String?): Boolean = scheme.equals("content", ignoreCase = true)
}

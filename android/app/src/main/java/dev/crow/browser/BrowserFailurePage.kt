package dev.crow.browser

import org.mozilla.geckoview.WebRequestError

object BrowserFailurePage {
    enum class Kind { HARMFUL, SECURITY, NETWORK }

    fun kind(category: Int): Kind = when (category) {
        WebRequestError.ERROR_CATEGORY_SAFEBROWSING -> Kind.HARMFUL
        WebRequestError.ERROR_CATEGORY_SECURITY -> Kind.SECURITY
        else -> Kind.NETWORK
    }

    fun html(title: String, message: String, address: String): String =
        "<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width,initial-scale=1'>" +
            "<title>${escape(title)}</title><style>body{color-scheme:dark;background:#101c16;color:#e9f3e4;" +
            "font:16px system-ui;padding:32px;overflow-wrap:anywhere}p{line-height:1.6}</style>" +
            "<h1>${escape(title)}</h1><p>${escape(message)}</p><p>${escape(address.take(2048))}</p>"

    private fun escape(value: String): String = value.replace("&", "&amp;").replace("<", "&lt;")
        .replace(">", "&gt;").replace("\"", "&quot;").replace("'", "&#39;")
}

package dev.crow.browser

/** Counts live tabs in each independently created private browsing group. */
class PrivateContextRegistry {
    private val references = mutableMapOf<String, Int>()

    @Synchronized
    fun retain(id: String) { references[id] = (references[id] ?: 0) + 1 }

    @Synchronized
    fun release(id: String): Boolean {
        val count = references[id] ?: return false
        if (count > 1) { references[id] = count - 1; return false }
        references.remove(id)
        return true
    }
}

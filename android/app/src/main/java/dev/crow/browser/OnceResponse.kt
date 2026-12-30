package dev.crow.browser

/**
 * Delivers one prompt outcome at most once. A late dismissal or a duplicate
 * completion can never settle the same response twice.
 */
class OnceResponse<T>(
    private val onValue: (T) -> Unit,
    private val onError: (Throwable) -> Unit,
) {
    private var settled = false

    @Synchronized
    fun resolve(value: () -> T) {
        if (settled) return
        settled = true
        try {
            onValue(value())
        } catch (error: Throwable) {
            onError(error)
        }
    }
}

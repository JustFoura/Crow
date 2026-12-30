package dev.crow.browser

/** One system picker at a time; an abandoned result keeps its slot until it returns. */
class PendingPicker<T> {
    private class Request<T>(
        val owner: Long,
        val dismiss: () -> T,
        val complete: (T) -> Unit,
        val fail: (Throwable) -> Unit,
        var settled: Boolean = false,
    )

    private var request: Request<T>? = null
    val busy: Boolean get() = request != null

    fun begin(owner: Long, dismiss: () -> T, complete: (T) -> Unit, fail: (Throwable) -> Unit): Boolean {
        if (busy) return false
        request = Request(owner, dismiss, complete, fail)
        return true
    }

    fun finish(response: () -> T) {
        val current = request ?: return
        request = null
        settle(current, response)
    }

    fun finishCancelled() {
        val current = request ?: return
        request = null
        settle(current, current.dismiss)
    }

    fun cancelOwner(owner: Long) {
        val current = request?.takeIf { it.owner == owner } ?: return
        settle(current, current.dismiss)
    }

    private fun settle(current: Request<T>, response: () -> T) {
        if (current.settled) return
        current.settled = true
        try {
            current.complete(response())
        } catch (error: Exception) {
            current.fail(error)
        }
    }
}

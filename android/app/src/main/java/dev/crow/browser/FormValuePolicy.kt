package dev.crow.browser

/**
 * Checks HTML form control values against the format and range rules a
 * picker dialog must honor before it hands a value back to the engine.
 * Bounds the control itself cannot parse are ignored, as the platform does.
 */
object FormValuePolicy {
    enum class Kind { DATE, WEEK, MONTH, TIME, DATETIME }

    fun allowed(kind: Kind, value: String, min: String? = null, max: String? = null): Boolean {
        val current = parse(kind, value) ?: return false
        val lower = min?.let { parse(kind, it) }
        val upper = max?.let { parse(kind, it) }
        if (kind == Kind.TIME && lower != null && upper != null && lower > upper) {
            return current >= lower || current <= upper // the window wraps midnight
        }
        return (lower == null || current >= lower) && (upper == null || current <= upper)
    }

    private val datePattern = Regex("(\\d{4})-(\\d{2})-(\\d{2})")
    private val weekPattern = Regex("(\\d{4})-W(\\d{2})")
    private val monthPattern = Regex("(\\d{4})-(\\d{2})")
    private val timePattern = Regex("(\\d{2}):(\\d{2})(?::(\\d{2})(\\.\\d+)?)?")
    private val datetimePattern = Regex("(\\d{4}-\\d{2}-\\d{2})[Tt ](\\d{2}:\\d{2}(?::\\d{2}(?:\\.\\d+)?)?)")

    /** A sortable number: dates as day ordinals, times as milliseconds of day. */
    private fun parse(kind: Kind, value: String): Long? = when (kind) {
        Kind.DATE -> parseDate(value)
        Kind.WEEK -> parseWeek(value)
        Kind.MONTH -> parseMonth(value)
        Kind.TIME -> parseTime(value)
        Kind.DATETIME -> parseDateTime(value)
    }

    private fun parseDate(value: String): Long? {
        val match = datePattern.matchEntire(value) ?: return null
        return dateOrdinal(match.groupValues[1].toInt(), match.groupValues[2].toInt(), match.groupValues[3].toInt())
    }

    private fun dateOrdinal(year: Int, month: Int, day: Int): Long? {
        if (year < 1 || month !in 1..12 || day !in 1..daysInMonth(year, month)) return null
        return year * 10_000L + month * 100L + day
    }

    private fun daysInMonth(year: Int, month: Int): Int = when (month) {
        1, 3, 5, 7, 8, 10, 12 -> 31
        4, 6, 9, 11 -> 30
        else -> if (isLeapYear(year)) 29 else 28
    }

    private fun isLeapYear(year: Int): Boolean = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)

    private fun parseWeek(value: String): Long? {
        val match = weekPattern.matchEntire(value) ?: return null
        val year = match.groupValues[1].toInt()
        val week = match.groupValues[2].toInt()
        if (year < 1 || week !in 1..weeksIn(year)) return null
        return year * 100L + week
    }

    /** ISO 8601 week-numbering years reach week 53 only in the long-year cases. */
    fun weeksIn(year: Int): Int {
        fun p(y: Int) = (y + y / 4 - y / 100 + y / 400).mod(7)
        return if (p(year) == 4 || p(year - 1) == 3) 53 else 52
    }

    private fun parseMonth(value: String): Long? {
        val match = monthPattern.matchEntire(value) ?: return null
        val year = match.groupValues[1].toInt()
        val month = match.groupValues[2].toInt()
        if (year < 1 || month !in 1..12) return null
        return year * 100L + month
    }

    private fun parseTime(value: String): Long? {
        val match = timePattern.matchEntire(value) ?: return null
        val hour = match.groupValues[1].toInt()
        val minute = match.groupValues[2].toInt()
        val second = match.groupValues[3].ifEmpty { "0" }.toInt()
        val millis = match.groupValues[4].ifEmpty { ".0" }.substring(1).padEnd(3, '0').take(3).toLong()
        if (hour > 23 || minute > 59 || second > 59) return null
        return ((hour * 60 + minute) * 60 + second) * 1_000L + millis
    }

    private fun parseDateTime(value: String): Long? {
        val match = datetimePattern.matchEntire(value) ?: return null
        val date = parseDate(match.groupValues[1]) ?: return null
        val time = parseTime(match.groupValues[2]) ?: return null
        return date * 86_400_000L + time
    }
}

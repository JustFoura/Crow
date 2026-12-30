package dev.crow.browser

import java.util.Calendar
import java.util.Locale

/**
 * Pure helpers for page prompt values: formats picker results into the exact
 * strings Gecko expects and checks the values pages hand us before use.
 */
object PromptValues {
    fun formatDate(year: Int, month: Int, day: Int): String =
        String.format(Locale.US, "%04d-%02d-%02d", year, month, day)

    fun formatMonth(year: Int, month: Int): String =
        String.format(Locale.US, "%04d-%02d", year, month)

    fun formatWeek(year: Int, week: Int): String =
        String.format(Locale.US, "%04d-W%02d", year, week)

    fun formatTime(hour: Int, minute: Int): String =
        String.format(Locale.US, "%02d:%02d", hour, minute)

    fun formatDateTime(date: String, time: String): String = "${date}T${time}"

    /** The prompt's initial value when the page sent one the policy allows; null otherwise. */
    fun usableInitial(kind: FormValuePolicy.Kind, value: String?, min: String?, max: String?): String? =
        value?.takeIf { FormValuePolicy.allowed(kind, it, min, max) }

    /** The date components of a value, whether it is a date or the date part of a datetime. */
    fun datePart(value: String?): Triple<Int, Int, Int>? {
        val date = value?.take(10)?.takeIf { FormValuePolicy.allowed(FormValuePolicy.Kind.DATE, it) } ?: return null
        val pieces = date.split("-")
        return Triple(pieces[0].toInt(), pieces[1].toInt(), pieces[2].toInt())
    }

    /** The time components of a value, whether it is a time or the time part of a datetime. */
    fun timePart(value: String?): Pair<Int, Int>? {
        val time = value?.substringAfter('T')?.substringAfter(' ')?.take(8)
            ?.takeIf { FormValuePolicy.allowed(FormValuePolicy.Kind.TIME, it) } ?: return null
        val pieces = time.split(":")
        return pieces[0].toInt() to pieces[1].toInt()
    }

    /** The year and month of a value the policy accepts as a month. */
    fun monthPart(value: String?): Pair<Int, Int>? {
        val month = value?.takeIf { FormValuePolicy.allowed(FormValuePolicy.Kind.MONTH, it) } ?: return null
        val pieces = month.split("-")
        return pieces[0].toInt() to pieces[1].toInt()
    }

    /** The year and week of a value the policy accepts as a week. */
    fun weekPart(value: String?): Pair<Int, Int>? {
        val week = value?.takeIf { FormValuePolicy.allowed(FormValuePolicy.Kind.WEEK, it) } ?: return null
        val pieces = week.split("-W")
        return pieces[0].toInt() to pieces[1].toInt()
    }

    /** Today as a Gecko date string, for pickers with no usable initial value. */
    fun today(): String {
        val now = Calendar.getInstance()
        return formatDate(now.get(Calendar.YEAR), now.get(Calendar.MONTH) + 1, now.get(Calendar.DAY_OF_MONTH))
    }

    /** The current wall-clock time as a Gecko time string. */
    fun nowTime(): String {
        val now = Calendar.getInstance()
        return formatTime(now.get(Calendar.HOUR_OF_DAY), now.get(Calendar.MINUTE))
    }

    /** The current wall-clock time as picker components. */
    fun nowTimeParts(): Pair<Int, Int> {
        val now = Calendar.getInstance()
        return now.get(Calendar.HOUR_OF_DAY) to now.get(Calendar.MINUTE)
    }

    /** The ISO-8601 week containing [year], [month], [day], as week-based year and week. */
    fun isoWeek(year: Int, month: Int, day: Int): Pair<Int, Int> {
        val date = java.time.LocalDate.of(year, month, day)
        return date.get(java.time.temporal.IsoFields.WEEK_BASED_YEAR) to
            date.get(java.time.temporal.IsoFields.WEEK_OF_WEEK_BASED_YEAR)
    }

    /** The ISO-8601 week containing today, as week-based year and week. */
    fun nowIsoWeek(): Pair<Int, Int> {
        val now = java.time.LocalDate.now()
        return isoWeek(now.year, now.monthValue, now.dayOfMonth)
    }
}

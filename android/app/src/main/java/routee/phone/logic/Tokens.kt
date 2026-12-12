package routee.phone.logic

import java.time.LocalDate
import java.time.format.TextStyle
import java.util.Locale

enum class TokenRange(val label: String) { WEEK("Week"), MONTH("Month"), ALL("All time") }

/** One bar of the token graph: the first day it covers (`YYYY-MM-DD`), its label and its output tokens. */
data class TokenBar(val key: String, val label: String, val tokens: Long)

/** Per-day totals for one source, or every source when [source] is null. Same rules as `src/tokens.ts`. */
fun dailyTokens(log: Map<String, Map<String, Long>>, source: String?): Map<String, Long> {
    val out = HashMap<String, Long>()
    for ((name, days) in log) {
        if (source != null && name != source) continue
        for ((k, n) in days) out[k] = (out[k] ?: 0L) + n
    }
    return out
}

/** Week: the last 7 days. Month: the last 30. All time: a bar for each month from the first with tokens to this one. */
fun tokenBars(log: Map<String, Map<String, Long>>, source: String?, range: TokenRange, today: LocalDate): List<TokenBar> {
    val d = dailyTokens(log, source)
    if (range != TokenRange.ALL) {
        val n = if (range == TokenRange.WEEK) 7 else 30
        return (n - 1 downTo 0).map { i ->
            val day = today.minusDays(i.toLong())
            val label = if (range == TokenRange.WEEK) day.dayOfWeek.getDisplayName(TextStyle.SHORT, Locale.UK) else day.dayOfMonth.toString()
            TokenBar(day.toString(), label, d[day.toString()] ?: 0L)
        }
    }
    val months = HashMap<String, Long>()
    for ((k, n) in d) months[k.take(7)] = (months[k.take(7)] ?: 0L) + n
    val here = today.withDayOfMonth(1)
    val first = months.keys.minOrNull()?.let { LocalDate.parse("$it-01") } ?: here
    val out = ArrayList<TokenBar>()
    var m = first
    while (!m.isAfter(here)) {
        val label = m.month.getDisplayName(TextStyle.SHORT, Locale.UK) + " " + (m.year % 100).toString().padStart(2, '0')
        out.add(TokenBar(m.toString(), label, months[m.toString().take(7)] ?: 0L))
        m = m.plusMonths(1)
    }
    return out
}

/** Sources by output tokens, biggest first. */
fun tokenSources(log: Map<String, Map<String, Long>>): List<String> =
    log.keys.sortedWith(compareByDescending<String> { log[it]!!.values.sum() }.thenBy { it })

/** "999", "12k", "1.0M". Same as `kfmt` on the desktop. */
fun kfmt(n: Long): String = when {
    n >= 999_500 -> "%.1fM".format(Locale.UK, n / 1_000_000.0)
    n >= 1000 -> "${Math.round(n / 1000.0)}k"
    else -> n.toString()
}

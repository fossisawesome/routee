package routee.phone.logic

/**
 * Which entries of a chat arrived while you were looking, so only they animate in: not what was
 * there when it opened, and not an older page.
 */
class Arrivals {
    private var newest: ULong? = null
    private val waiting = HashSet<ULong>()

    fun update(ns: List<ULong>) {
        val top = ns.maxOrNull() ?: return
        val before = newest
        if (before != null) ns.filterTo(waiting) { it > before }
        if (before == null || top > before) newest = top
    }

    /** True once for an entry that just arrived. */
    fun take(n: ULong): Boolean = waiting.remove(n)
}

package routee.phone.logic

/**
 * The PCs this phone is paired with, and which one it talks to. Pure, so it can be tested; the
 * store keeps one of these. [key] tells two entries for the same PC apart (its server key).
 */
data class Pairings<T>(val items: List<T> = emptyList(), val active: Int = 0) {
    val current: T? get() = items.getOrNull(active)

    /** Adds [item] and makes it the active one. Pairing the same PC again replaces its entry. */
    fun add(item: T, key: (T) -> String): Pairings<T> {
        val k = key(item)
        val at = items.indexOfFirst { key(it) == k }
        return if (at >= 0) {
            Pairings(items.toMutableList().also { it[at] = item }, at)
        } else {
            Pairings(items + item, items.size)
        }
    }

    /** Switches to entry [index]; out of range changes nothing. */
    fun select(index: Int): Pairings<T> = if (index in items.indices) copy(active = index) else this

    /** Drops the active entry; the one before it (or the first) becomes active. */
    fun removeActive(): Pairings<T> {
        if (current == null) return this
        val rest = items.filterIndexed { i, _ -> i != active }
        return Pairings(rest, (active - 1).coerceAtLeast(0).coerceAtMost((rest.size - 1).coerceAtLeast(0)))
    }
}

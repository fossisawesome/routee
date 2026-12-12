package routee.phone.logic

/** "in 2h 05m" or "in 7m", for when a usage window resets. Empty when the time is unknown or past. */
fun resetIn(reset: Long, now: Long): String {
    if (reset <= now) return ""
    val s = reset - now
    val h = s / 3600
    val m = (s % 3600) / 60
    return if (h > 0) "in ${h}h ${m.toString().padStart(2, '0')}m" else "in ${m}m"
}

/** What sits beside a usage ring: "5h 40% · resets in 2h 05m". The spend ring has no label prefix. */
fun ringLabel(label: String, text: String, reset: Long, now: Long): String {
    val head = if (label == "Spend today") text else "$label $text"
    val r = resetIn(reset, now)
    return if (r.isEmpty()) head else "$head · resets $r"
}

/** The arc of a ring for a percentage, in degrees. None, or below zero, is empty; above 100 is full. */
fun sweepDegrees(pct: Int?): Float = ((pct ?: 0).coerceIn(0, 100) * 360f) / 100f

/** Which tab shows: the one tapped if it is still there, else the active account's, else the first. */
fun pickTab(names: List<String>, active: String?, picked: String?): Int =
    names.indexOf(picked).takeIf { it >= 0 } ?: names.indexOf(active).takeIf { it >= 0 } ?: 0

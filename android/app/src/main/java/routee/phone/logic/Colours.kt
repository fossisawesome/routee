package routee.phone.logic

/** Black or white, whichever reads better on [fill]. */
fun inkOn(fill: Int): Int = if (luminance(fill) > 0.179) 0xFF000000.toInt() else 0xFFFFFFFF.toInt()

/** The text colour on each kind of filled button. */
data class Inks(val accent: Int, val ok: Int, val err: Int)

fun inks(accent: Int, ok: Int, err: Int) = Inks(inkOn(accent), inkOn(ok), inkOn(err))

/** WCAG relative luminance. */
fun luminance(c: Int): Double {
    fun ch(shift: Int): Double {
        val s = ((c shr shift) and 0xFF) / 255.0
        return if (s <= 0.03928) s / 12.92 else Math.pow((s + 0.055) / 1.055, 2.4)
    }
    return 0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
}

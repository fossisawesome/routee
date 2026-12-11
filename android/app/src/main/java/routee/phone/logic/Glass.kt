package routee.phone.logic

import kotlin.math.asin
import kotlin.math.atan
import kotlin.math.min
import kotlin.math.sin
import kotlin.math.sqrt
import kotlin.math.tan

/** The phone's interface style, chosen on the phone (the desktop's choice is its own). */
enum class Look {
    ROUTEE, GLASS;

    val saved: String get() = name.lowercase()

    companion object {
        /** Unknown or missing names give the default. */
        fun of(name: String?): Look = if (name == "glass") GLASS else ROUTEE
    }
}

/** The lens maths the glass shader runs (ui/Glass.kt), kept here so it can be tested. Same as src/glass.ts on the desktop. */
object Lens {
    const val IOR = 1.5f
    private const val EDGE = 0.0005

    private fun raw(x: Double, ior: Double): Double {
        val u = maxOf(EDGE, x)
        val slope = (1 - u) / sqrt(1 - (1 - u) * (1 - u))
        val a1 = atan(slope)
        return tan(a1 - asin(sin(a1) / ior))
    }

    /** How far a ray bends at [t] across the bezel (0 = outer edge, 1 = flat), 0..1 of the strongest bend. */
    fun bend(t: Float, ior: Float = IOR): Float {
        if (t >= 1f) return 0f
        val x = t.coerceAtLeast(0f).toDouble()
        val peak = raw(0.0, ior.toDouble())
        return if (peak == 0.0) 0f else min(1.0, raw(x, ior.toDouble()) / peak).toFloat()
    }

    /** Width of the curved edge, in pixels: about a third of the short side, between 4 and 28 dp. */
    fun bezelPx(widthPx: Float, heightPx: Float, density: Float): Float =
        (min(widthPx, heightPx) * 0.35f).coerceIn(4f * density, 28f * density)

    /** The largest shift the edge applies, in pixels. */
    fun scalePx(bezel: Float): Float = bezel * 1.6f
}

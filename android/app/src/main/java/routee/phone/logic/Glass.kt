package routee.phone.logic

import kotlin.math.abs
import kotlin.math.asin
import kotlin.math.atan
import kotlin.math.exp
import kotlin.math.max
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

/** What a glass surface does behind it: nothing but the tint, a blur, or the full lens. */
enum class GlassMode { TINT, BLUR, LENS }

/** Below Android 12 there is no render effect, so glass is the tint alone; 12 blurs; 13 and later add the lens. */
fun glassMode(sdk: Int): GlassMode = when {
    sdk < 31 -> GlassMode.TINT
    sdk < 33 -> GlassMode.BLUR
    else -> GlassMode.LENS
}

/**
 * Corner radii in pixels, in the order top-left, top-right, bottom-right, bottom-left, clamped to half the
 * short side. A top-only shape (the bottom sheet) keeps its bottom corners square. Called directly by ui/Glass.kt.
 * The shader picks its corner with the same order (LENS); that pick is not unit-tested.
 */
fun cornerRadii(radius: Float, w: Float, h: Float, topOnly: Boolean): FloatArray {
    val r = radius.coerceIn(0f, min(w, h) / 2f)
    return if (topOnly) floatArrayOf(r, r, 0f, 0f) else floatArrayOf(r, r, r, r)
}

/**
 * Rim light at [depth] px inside the edge, for the lens shader's `spec` term (ui/Glass.kt). Outside the shape
 * (depth < 0) there is no rim, so a square-cornered shape does not light the pixels past its edge.
 */
fun rimLight(depth: Float, rim: Float, lit: Float): Float {
    if (depth < 0f) return 0f
    val side = if (lit > 0f) 1f else 0.55f
    return abs(lit).let { it * it * it } * side * exp(-max(depth, 0f) / rim) * 0.85f
}

/**
 * A lens sample is clamped to pixel centres inside the recorded layer (0.5 px in from each edge), so it never reads the
 * pixel past the layer and its edge does not depend on the tiling mode. Mirrors the clamp in LENS (ui/Glass.kt).
 * Test-only mirror: the shader itself is not unit-tested.
 */
fun sampleClamp(p: Float, size: Float): Float = p.coerceIn(0.5f, size - 0.5f)

/** A pill keeps its glass only while enabled; a disabled glass pill takes the flat disabled fill, so it reads as off. */
fun pillUsesGlass(glassLook: Boolean, glassKind: Boolean, enabled: Boolean): Boolean = glassLook && glassKind && enabled

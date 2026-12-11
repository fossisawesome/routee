package routee.phone.logic

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class GlassTest {
    @Test fun routeeIsTheDefaultLook() {
        assertEquals(Look.ROUTEE, Look.of(null))
        assertEquals(Look.ROUTEE, Look.of(""))
        assertEquals(Look.ROUTEE, Look.of("nonsense"))
        assertEquals(Look.GLASS, Look.of("glass"))
        assertEquals(Look.GLASS, Look.of(Look.GLASS.saved))
    }

    @Test fun bendIsStrongestAtTheEdgeAndNoneWhereFlat() {
        assertEquals(1f, Lens.bend(0f), 1e-6f)
        assertEquals(0f, Lens.bend(1f), 0f)
        assertEquals(0f, Lens.bend(3f), 0f)
        var prev = 1f
        var t = 0.05f
        while (t < 1f) {
            val b = Lens.bend(t)
            assertTrue("bend($t) = $b", b in 0f..prev + 1e-6f)
            prev = b
            t += 0.05f
        }
    }

    @Test fun bezelStaysWithinItsLimits() {
        assertEquals(28f * 3, Lens.bezelPx(2000f, 2000f, 3f), 0f)
        assertEquals(4f * 3, Lens.bezelPx(10f, 10f, 3f), 0f)
        assertEquals(17.5f, Lens.bezelPx(50f, 400f, 1f), 1e-4f)
        assertTrue(Lens.scalePx(20f) > 20f)
    }

    @Test fun topOnlyKeepsTheBottomCornersSquare() {
        assertArrayEquals(floatArrayOf(28f, 28f, 0f, 0f), cornerRadii(28f, 300f, 200f, topOnly = true), 0f)
        assertArrayEquals(floatArrayOf(28f, 28f, 28f, 28f), cornerRadii(28f, 300f, 200f, topOnly = false), 0f)
    }

    @Test fun cornerRadiiAreClampedToHalfTheShortSide() {
        assertArrayEquals(floatArrayOf(20f, 20f, 20f, 20f), cornerRadii(100f, 300f, 40f, topOnly = false), 0f)
    }

    @Test fun rimLightIsZeroOutsideTheShape() {
        assertEquals(0f, rimLight(depth = -1f, rim = 3f, lit = -0.7f), 0f)
        assertEquals(0f, rimLight(depth = -0.01f, rim = 3f, lit = 0.7f), 0f)
        assertTrue(rimLight(depth = 0f, rim = 3f, lit = 0.7f) > 0f)
        assertTrue(rimLight(depth = 0f, rim = 3f, lit = 0.7f) > rimLight(depth = 6f, rim = 3f, lit = 0.7f))
    }

    @Test fun lensSamplesStayInsideTheLayer() {
        // Pixel centres only: 0.5 px in from each edge, so a sample never reads the pixel past the layer.
        assertEquals(0.5f, sampleClamp(-2f, 100f), 0f)
        assertEquals(99.5f, sampleClamp(150f, 100f), 0f)
        assertEquals(40f, sampleClamp(40f, 100f), 0f)
    }

    @Test fun disabledGlassPillsUseTheFlatDisabledFill() {
        assertTrue(pillUsesGlass(glassLook = true, glassKind = true, enabled = true))
        assertEquals(false, pillUsesGlass(glassLook = true, glassKind = true, enabled = false))
        assertEquals(false, pillUsesGlass(glassLook = true, glassKind = false, enabled = true))
        assertEquals(false, pillUsesGlass(glassLook = false, glassKind = true, enabled = true))
    }

    @Test fun backdropModeFollowsTheApiLevel() {
        assertEquals(GlassMode.TINT, glassMode(30))
        assertEquals(GlassMode.BLUR, glassMode(31))
        assertEquals(GlassMode.BLUR, glassMode(32))
        assertEquals(GlassMode.LENS, glassMode(33))
    }
}

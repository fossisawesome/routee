package routee.phone.logic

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
}

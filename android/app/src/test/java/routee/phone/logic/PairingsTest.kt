package routee.phone.logic

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PairingsTest {
    private val id = { s: String -> s }

    @Test
    fun aSecondPcIsAddedAndBecomesActive() {
        val p = Pairings<String>().add("a", id).add("b", id)
        assertEquals(listOf("a", "b"), p.items)
        assertEquals("b", p.current)
    }

    @Test
    fun pairingTheSamePcAgainReplacesIt() {
        val p = Pairings<String>().add("a1", { it.take(1) }).add("b", { it.take(1) }).add("a2", { it.take(1) })
        assertEquals(listOf("a2", "b"), p.items)
        assertEquals("a2", p.current)
    }

    @Test
    fun selectSwitchesAndIgnoresBadIndexes() {
        val p = Pairings<String>().add("a", id).add("b", id)
        assertEquals("a", p.select(0).current)
        assertEquals("b", p.select(5).current)
        assertEquals("b", p.select(-1).current)
    }

    @Test
    fun removingTheActiveOneFallsBackToANeighbour() {
        val p = Pairings<String>().add("a", id).add("b", id).add("c", id)
        assertEquals(listOf("a", "b"), p.removeActive().items)
        assertEquals("b", p.removeActive().current)
        assertEquals("b", p.select(0).removeActive().current)
    }

    @Test
    fun removingTheLastOneLeavesNothing() {
        val p = Pairings<String>().add("a", id).removeActive()
        assertNull(p.current)
        assertEquals(emptyList<String>(), p.items)
        assertNull(p.removeActive().current)
    }
}

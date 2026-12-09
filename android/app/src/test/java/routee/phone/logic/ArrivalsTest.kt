package routee.phone.logic

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ArrivalsTest {
    @Test
    fun whatIsThereAtFirstIsNotNew() {
        val a = Arrivals()
        a.update(emptyList())
        a.update(listOf(3uL, 4uL))
        assertFalse(a.take(3uL))
        assertFalse(a.take(4uL))
    }

    @Test
    fun aLaterEntryIsTakenOnce() {
        val a = Arrivals()
        a.update(listOf(3uL))
        a.update(listOf(3uL, 5uL))
        assertTrue(a.take(5uL))
        assertFalse(a.take(5uL))
    }

    @Test
    fun anOlderPageIsNotNew() {
        val a = Arrivals()
        a.update(listOf(80uL))
        a.update(listOf(20uL, 80uL))
        assertFalse(a.take(20uL))
    }
}

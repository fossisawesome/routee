package routee.phone.logic

import org.junit.Assert.assertEquals
import org.junit.Test

class UsageTest {
    @Test
    fun resetShowsHoursAndMinutesOrJustMinutes() {
        assertEquals("in 2h 05m", resetIn(1000 + 2 * 3600 + 5 * 60, 1000))
        assertEquals("in 7m", resetIn(1000 + 7 * 60, 1000))
    }

    @Test
    fun anUnknownOrPastResetIsEmpty() {
        assertEquals("", resetIn(0, 1000))
        assertEquals("", resetIn(1000, 1000))
    }

    @Test
    fun theLabelNamesTheWindowAndWhenItResets() {
        assertEquals("5h 40% · resets in 1h 00m", ringLabel("5h", "40%", 1000 + 3600, 1000))
        assertEquals("Week 10%", ringLabel("Week", "10%", 0, 1000))
    }

    @Test
    fun spendHasNoLabelPrefix() {
        assertEquals("\$43.44/\$1,000", ringLabel("Spend today", "\$43.44/\$1,000", 0, 1000))
    }

    @Test
    fun aTappedTabWinsThenTheActiveOneThenTheFirst() {
        assertEquals(0, pickTab(listOf("a", "b"), "b", "a"))
        assertEquals(1, pickTab(listOf("a", "b"), "b", "gone"))
        assertEquals(0, pickTab(listOf("a", "b"), null, null))
        assertEquals(0, pickTab(emptyList(), null, null))
    }

    @Test
    fun theSweepClampsAndEmptyWithoutAShare() {
        assertEquals(180f, sweepDegrees(50), 0.001f)
        assertEquals(360f, sweepDegrees(250), 0.001f)
        assertEquals(0f, sweepDegrees(null), 0.001f)
    }
}

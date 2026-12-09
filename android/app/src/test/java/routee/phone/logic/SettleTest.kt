package routee.phone.logic

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SettleTest {
    @Test
    fun aFlingWinsOverWhereItIs() {
        assertTrue(settlesOpen(0.2f, 900f))
        assertFalse(settlesOpen(0.8f, -900f))
    }

    @Test
    fun lettingGoStillGoesToTheNearerEnd() {
        assertTrue(settlesOpen(0.6f, 0f))
        assertFalse(settlesOpen(0.4f, 0f))
    }
}

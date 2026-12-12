package routee.phone.logic

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class NoticesTest {
    @Test
    fun nothingForTheChatOnScreen() {
        assertFalse(shouldPost("a", onScreen = "a"))
        assertTrue(shouldPost("a", onScreen = "b"))
        assertTrue(shouldPost("a", onScreen = null))
    }

    @Test
    fun eachReasonSaysWhatHappened() {
        assertEquals("Needs your approval", noticeLine("approval"))
        assertEquals("Finished", noticeLine("turn_finished"))
        assertEquals("Failed", noticeLine("turn_failed"))
        assertEquals("Has a question", noticeLine("clarify"))
        assertEquals("Has a question for you", noticeLine("question"))
        // A reason from a newer routee.
        assertEquals("Needs you", noticeLine("something_else"))
    }
}

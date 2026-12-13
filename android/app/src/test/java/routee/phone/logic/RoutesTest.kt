package routee.phone.logic

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.routee_phone.EntryInfo

class RoutesTest {
    private fun entry(n: Int, kind: String, id: String = "") = EntryInfo(n.toULong(), kind, "", false, id)

    @Test
    fun theVoteIsForTheRouteOfTheLatestReply() {
        val turn = listOf(entry(0, "you"), entry(1, "route", "r1"), entry(2, "reply"), entry(3, "done"))
        assertEquals(2uL to "r1", routeVote(turn))
        // A later turn votes on its own route, not the earlier one.
        val two = turn + listOf(entry(4, "you"), entry(5, "route", "r2"), entry(6, "reply"))
        assertEquals(6uL to "r2", routeVote(two))
    }

    @Test
    fun noVoteWithoutAReplyOrARouteIdOfThisTurn() {
        assertNull(routeVote(emptyList()))
        assertNull(routeVote(listOf(entry(0, "you"), entry(1, "route", "r1"))))
        // An older routee sends no id.
        assertNull(routeVote(listOf(entry(0, "you"), entry(1, "route"), entry(2, "reply"))))
        // The earlier turn's route doesn't count for a reply that wasn't routed.
        assertNull(routeVote(listOf(entry(0, "you"), entry(1, "route", "r1"), entry(2, "reply"), entry(3, "you"), entry(4, "reply"))))
    }

    @Test
    fun labelsAndVotesMatchTheDesktop() {
        assertEquals("Higher", voteLabel("higher", null))
        assertEquals("Lower", voteLabel("lower", "higher"))
        assertEquals("Voted lower", voteLabel("lower", "lower"))
        assertEquals(mapOf("r1" to "higher"), withVote(emptyMap(), "r1", "higher", true))
        assertEquals(emptyMap<String, String>(), withVote(emptyMap(), "r1", "higher", false))
        assertEquals(mapOf("r1" to "lower"), withVote(mapOf("r1" to "higher"), "r1", "lower", true))
    }

    @Test
    fun onlyADraftWithTextIsPreviewed() {
        assertFalse(estimateWanted("  \n"))
        assertTrue(estimateWanted("fix the bug"))
    }
}

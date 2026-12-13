package routee.phone.logic

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.routee_phone.EntryInfo
import uniffi.routee_phone.PendingInfo
import uniffi.routee_phone.SessionInfo

class ChatsTest {
    private fun entry(n: Int, kind: String, text: String = "", error: Boolean = false, id: String = "") =
        EntryInfo(n.toULong(), kind, text, error, id)

    /** A step as a routee too old to say how it went sends it. */
    @Test
    fun actionsOnlyApplyToLatestSupportedReply() {
        val replies = listOf(entry(0, "reply", id = "stronger"), entry(1, "reply", id = "defaults"), entry(2, "done"))
        assertEquals(1uL to "Use defaults", resultAction(replies))
        assertEquals(null, resultAction(replies + entry(3, "you")))
        assertEquals(null, resultAction(listOf(entry(0, "reply"))))
    }

    private fun plain(n: Int, text: String, state: StepState = StepState.UNKNOWN) =
        Step(n.toULong(), text, 0, 0, false, state, false)

    private fun chat(id: String, title: String, project: String, status: String = "") =
        SessionInfo(id, title, project, "C:/$project", false, true, 0L, project, status)

    private fun asks(session: String) = PendingInfo("r-$session", session, "t", "Bash", "run", "{}", emptyList())

    @Test
    fun toolStepsFoldIntoOneLine() {
        val items = chatItems(
            listOf(
                entry(0, "you", "run the tests"),
                entry(1, "tool", "Read · a.rs"),
                entry(2, "result", "contents"),
                entry(3, "tool", "Bash · cargo test"),
                entry(4, "result", "ok"),
                entry(5, "reply", "All pass."),
                entry(6, "done"),
            ),
        )
        assertEquals(
            listOf(
                ChatItem.You(0uL, "run the tests"),
                ChatItem.Steps(1uL, listOf(plain(1, "Read · a.rs"), plain(3, "Bash · cargo test"))),
                ChatItem.Reply(5uL, "All pass."),
            ),
            items,
        )
    }

    @Test
    fun errorsStayVisible() {
        val items = chatItems(
            listOf(
                entry(0, "tool", "Bash · cargo test"),
                entry(1, "result", "boom", error = true),
                entry(2, "tool", "subagent haiku · gave up", error = true),
                entry(3, "notice", "limit reached", error = true),
                entry(4, "notice", "switched account"),
                // A page can start in the middle of a step: its output alone shows nothing.
                entry(5, "result", "leftover"),
            ),
        )
        assertEquals(
            listOf(
                ChatItem.Steps(0uL, listOf(plain(0, "Bash · cargo test"))),
                ChatItem.Problem(1uL, "boom"),
                ChatItem.Problem(2uL, "subagent haiku · gave up"),
                ChatItem.Problem(3uL, "limit reached"),
                ChatItem.Note(4uL, "switched account"),
            ),
            items,
        )
    }

    @Test
    fun eachStepTakesItsOwnResult() {
        val items = chatItems(
            listOf(
                entry(0, "tool", "Read · a", id = "a"),
                entry(1, "tool", "Read · b", id = "b"),
                entry(2, "tool", "Read · c", id = "c"),
                entry(3, "result", "no such file", error = true, id = "b"),
                entry(4, "result", "contents", id = "a"),
                EntryInfo(5uL, "tool", "Edit · x", false, "e", 3u, 1u, true),
                entry(6, "tool", "Subagent · haiku", id = "sub-6"),
                entry(7, "tool", "Subagent · mini", error = true, id = "sub-7"),
            ),
        )
        val first = items[0] as ChatItem.Steps
        assertEquals(listOf(StepState.OK, StepState.FAILED, StepState.RUNNING), first.steps.map { it.state })
        assertEquals(ChatItem.Problem(3uL, "no such file"), items[1])
        val rest = items[2] as ChatItem.Steps
        assertEquals(Step(5uL, "Edit · x", 3, 1, true, StepState.RUNNING, true), rest.steps[0])
        assertEquals(listOf(StepState.OK, StepState.FAILED), rest.steps.drop(1).map { it.state })
        assertEquals(3, items.size)
    }

    @Test
    fun anOpenStepIsAskedForAgainWhenItsResultArrives() {
        assertTrue(reasks("a", listOf(entry(1, "reply"), entry(2, "result", id = "a"))))
        assertFalse(reasks("a", listOf(entry(2, "result", id = "b"))))
        assertFalse(reasks("a", listOf(entry(2, "tool", id = "a"))))
        assertFalse(reasks(null, listOf(entry(2, "result"))))
    }

    @Test
    fun thinkingTheModelAndTheCostEachGetALine() {
        val items = chatItems(
            listOf(
                entry(0, "route", "Opus · high\na race to track down"),
                entry(1, "thinking", "hmm\nmaybe"),
                entry(2, "reply", "Done."),
                entry(3, "done", "$0.04 · 12k in · 800 out"),
                entry(4, "route", "Haiku · low"),
                entry(5, "done"),
            ),
        )
        assertEquals(
            listOf(
                ChatItem.Picked(0uL, "Opus · high", "a race to track down"),
                ChatItem.Thought(1uL, "hmm\nmaybe"),
                ChatItem.Reply(2uL, "Done."),
                ChatItem.Footer(3uL, "$0.04 · 12k in · 800 out"),
                ChatItem.Picked(4uL, "Haiku · low", ""),
            ),
            items,
        )
    }

    @Test
    fun projectsKeepRouteesOrderAndSearchTitleOrProject() {
        val list = listOf(chat("1", "flaky test", "shop-api"), chat("2", "pagination", "shop-api"), chat("3", "tidy README", "routee"))
        assertEquals(listOf("shop-api", "routee"), projects(list, "").map { it.first })
        assertEquals(listOf("1", "2"), projects(list, "").first().second.map { it.id })
        assertEquals(listOf("3"), projects(list, "readme").flatMap { it.second }.map { it.id })
        assertEquals(listOf("1", "2"), projects(list, " SHOP ").flatMap { it.second }.map { it.id })
        assertEquals(emptyList<Any>(), projects(list, "nothing like it"))
    }

    @Test
    fun needsYouListsEachChatOnce() {
        val list = listOf(chat("1", "a", "p", "waiting"), chat("2", "b", "p", "question"), chat("3", "c", "p"), chat("4", "d", "p", "running"))
        assertEquals(listOf("1", "2", "3"), needsYou(list, listOf(asks("1"), asks("3"))).map { it.id })
    }

    @Test
    fun aStepLeftByAStoppedTurnIsNotStillRunning() {
        assertEquals("Still running.", unfinished(busy = true))
        assertEquals("Stopped before it finished.", unfinished(busy = false))
    }
}

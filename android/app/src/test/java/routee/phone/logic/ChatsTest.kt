package routee.phone.logic

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.routee_phone.EntryInfo
import uniffi.routee_phone.PendingInfo
import uniffi.routee_phone.SessionInfo

class ChatsTest {
    private fun entry(n: Int, kind: String, text: String = "", error: Boolean = false) =
        EntryInfo(n.toULong(), kind, text, error)

    private fun chat(id: String, title: String, project: String, status: String = "") =
        SessionInfo(id, title, project, "C:/$project", false, true, 0L, false, project, status)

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
                ChatItem.Steps(1uL, listOf("Read · a.rs", "Bash · cargo test")),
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
                ChatItem.Steps(0uL, listOf("Bash · cargo test")),
                ChatItem.Problem(1uL, "boom"),
                ChatItem.Problem(2uL, "subagent haiku · gave up"),
                ChatItem.Problem(3uL, "limit reached"),
                ChatItem.Note(4uL, "switched account"),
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
}

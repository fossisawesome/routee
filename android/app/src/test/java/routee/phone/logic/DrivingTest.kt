package routee.phone.logic

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.routee_phone.SessionInfo

class DrivingTest {
    private fun chat(id: String, title: String, project: String = "p", pinned: Boolean = false, archived: Boolean = false) =
        SessionInfo(id, title, project, "C:/$project", false, true, 0L, false, project, "", pinned, archived)

    @Test
    fun commandsShowWhileOnlyACommandIsTyped() {
        val all = listOf("/help", "/hooks", "/compact", "/Help2")
        assertEquals(listOf("/help", "/hooks", "/Help2"), commandMatches(all, "/h"))
        assertEquals(listOf("/help", "/Help2"), commandMatches(all, "/hel"))
        assertEquals(all.size, commandMatches(all, "/").size)
        // Typed in full, with an argument, or not a command: nothing to offer.
        assertEquals(emptyList<String>(), commandMatches(all, "/compact"))
        assertEquals(emptyList<String>(), commandMatches(all, "/compact now"))
        assertEquals(emptyList<String>(), commandMatches(all, "fix /h"))
        assertEquals(8, commandMatches((1..20).map { "/c$it" }, "/c").size)
    }

    @Test
    fun returnedPromptsComeBackOnce() {
        assertEquals(listOf("a"), newlyReturned(emptyList(), listOf("a")))
        assertEquals(emptyList<String>(), newlyReturned(listOf("a"), listOf("a")))
        assertEquals(listOf("b"), newlyReturned(listOf("a"), listOf("a", "b")))
        // The window took them: a later set is all new.
        assertEquals(listOf("c"), newlyReturned(listOf("a", "b"), listOf("c")))
        assertEquals(emptyList<String>(), newlyReturned(listOf("a"), emptyList()))
    }

    @Test
    fun pinnedAndArchivedChatsAreSetApartAndSearchedToo() {
        val list = listOf(
            chat("1", "flaky test"), chat("2", "tidy README", pinned = true),
            chat("3", "old idea", archived = true), chat("4", "pagination", "shop"),
        )
        val all = sections(list, "", emptyList())
        assertEquals(listOf("2"), all.pinned.map { it.id })
        assertEquals(listOf("3"), all.archived.map { it.id })
        assertEquals(listOf("1", "4"), all.projects.flatMap { it.second }.map { it.id })
        val q = sections(list, "idea", emptyList())
        assertEquals(listOf("3"), q.archived.map { it.id })
        assertEquals(emptyList<String>(), q.pinned.map { it.id })
    }

    @Test
    fun chatsFoundInsideAreAddedWhenTheirTitlesDontMatch() {
        val list = listOf(chat("1", "flaky test"), chat("2", "tidy README"), chat("3", "pagination"))
        val s = sections(list, "mock", listOf("2", "1", "gone"))
        assertEquals(listOf("2", "1"), s.inside.map { it.id })
        // One whose title matches is already listed.
        assertEquals(listOf("2"), sections(list, "flaky", listOf("1", "2")).inside.map { it.id })
        assertEquals(emptyList<String>(), sections(list, "", listOf("1")).inside.map { it.id })
    }
}

package routee.phone.logic

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.routee_phone.QuestionInfo
import uniffi.routee_phone.QuestionItemInfo
import uniffi.routee_phone.QuestionOptionInfo
import uniffi.routee_phone.ReplyInfo

class QuestionsTest {
    private val one = QuestionInfo(
        "Which database should we use?", "Database",
        listOf(QuestionOptionInfo("Postgres", "Relational"), QuestionOptionInfo("SQLite", null)), false,
    )
    private val many = QuestionInfo(
        "Which platforms matter?", "Platforms",
        listOf(QuestionOptionInfo("Windows", null), QuestionOptionInfo("macOS", null), QuestionOptionInfo("Linux", null)), true,
    )

    @Test
    fun singleSelectKeepsOnePick() {
        var d = choose(one, Draft(), "Postgres")
        assertEquals(listOf("Postgres"), d.selected)
        d = choose(one, d, "SQLite")
        assertEquals(listOf("SQLite"), d.selected)
        d = choose(one, d, "SQLite")
        assertEquals(listOf("SQLite"), d.selected)
        assertSame("an unknown label changes nothing", d, choose(one, d, "Mongo"))
    }

    @Test
    fun multiSelectTogglesInTheOptionsOrder() {
        var d = choose(many, Draft(), "Linux")
        d = choose(many, d, "Windows")
        assertEquals(listOf("Windows", "Linux"), d.selected)
        d = choose(many, d, "Linux")
        assertEquals(listOf("Windows"), d.selected)
    }

    @Test
    fun typingOverridesASinglePickAndAPickClearsTyping() {
        var d = typeIn(one, choose(one, Draft(), "Postgres"), "DuckDB")
        assertEquals(Draft(emptyList(), "DuckDB"), d)
        d = choose(one, d, "SQLite")
        assertEquals(Draft(listOf("SQLite"), ""), d)
        // Whitespace alone isn't an answer and doesn't clear the pick.
        assertEquals(Draft(listOf("SQLite"), "  "), typeIn(one, d, "  "))
    }

    @Test
    fun multiSelectKeepsPicksBesideTyping() {
        val d = typeIn(many, choose(many, Draft(), "macOS"), " FreeBSD ")
        assertEquals(Draft(listOf("macOS"), " FreeBSD "), d)
        assertEquals(listOf(ReplyInfo(listOf("macOS"), "FreeBSD")), replies(listOf(d)))
    }

    @Test
    fun sendWaitsForEveryQuestion() {
        val ds = emptyDrafts(listOf(one, many)).toMutableList()
        assertFalse(complete(ds))
        ds[0] = choose(one, ds[0], "SQLite")
        assertFalse(complete(ds))
        ds[1] = typeIn(many, ds[1], "  ")
        assertFalse(answered(ds[1]))
        ds[1] = typeIn(many, ds[1], "BSD")
        assertTrue(complete(ds))
        assertFalse(complete(emptyList()))
    }

    @Test
    fun theSheetPopsOncePerQuestion() {
        val q = { id: String -> QuestionItemInfo(id, "s", "chat", listOf(one), 0) }
        assertEquals("a", toPop(listOf(q("a"), q("b")), emptySet()))
        assertEquals("b", toPop(listOf(q("a"), q("b")), setOf("a")))
        assertNull(toPop(listOf(q("a")), setOf("a")))
        assertEquals(60L, secondsLeft(160, 100))
        assertEquals(0L, secondsLeft(100, 160))
    }
}

package routee.phone.logic

import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Test

class TokensTest {
    private val log = mapOf(
        "a" to mapOf("2026-12-12" to 100L, "2026-12-08" to 50L, "2026-11-20" to 30L, "2026-10-02" to 7L),
        "b" to mapOf("2026-12-12" to 5L),
    )
    private val today = LocalDate.of(2026, 12, 12)

    @Test
    fun weekIsSevenDailyBarsEndingToday() {
        val b = tokenBars(log, null, TokenRange.WEEK, today)
        assertEquals(7, b.size)
        assertEquals("2026-12-12", b.last().key)
        assertEquals(105L, b.last().tokens)
        assertEquals(155L, b.sumOf { it.tokens })
        assertEquals(5L, tokenBars(log, "b", TokenRange.WEEK, today).sumOf { it.tokens })
    }

    @Test
    fun monthIsThirtyDaysAndLeavesOutOlderOnes() {
        val b = tokenBars(log, "a", TokenRange.MONTH, today)
        assertEquals(30, b.size)
        assertEquals("2026-11-13", b.first().key)
        assertEquals(180L, b.sumOf { it.tokens })
    }

    @Test
    fun allTimeIsOneBarPerMonthWithGapsFilled() {
        val b = tokenBars(log, "a", TokenRange.ALL, today)
        assertEquals(listOf("2026-10-01", "2026-11-01", "2026-12-01"), b.map { it.key })
        assertEquals(listOf(7L, 30L, 150L), b.map { it.tokens })
    }

    @Test
    fun allTimeWithNothingIsOneEmptyBar() {
        val b = tokenBars(emptyMap(), null, TokenRange.ALL, today)
        assertEquals(1, b.size)
        assertEquals(0L, b[0].tokens)
    }

    @Test
    fun sourcesAreBiggestFirstAndCountsAreShort() {
        assertEquals(listOf("a", "b"), tokenSources(log))
        assertEquals("12k", kfmt(12_000))
        assertEquals("1.0M", kfmt(999_500))
        assertEquals("999", kfmt(999))
    }
}

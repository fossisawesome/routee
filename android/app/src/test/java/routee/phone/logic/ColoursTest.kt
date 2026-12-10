package routee.phone.logic

import org.junit.Assert.assertEquals
import org.junit.Test

class ColoursTest {
    private val black = 0xFF000000.toInt()
    private val white = 0xFFFFFFFF.toInt()

    @Test
    fun textOnAThemesAccentIsReadable() {
        // ember, glacier, moss and mono: white can't be read on these.
        for (accent in listOf(0xFFE5A54B, 0xFF5FB3C9, 0xFFA7C957, 0xFFFFFFFF)) assertEquals(black, inkOn(accent.toInt()))
        // paper
        assertEquals(white, inkOn(0xFF9A5200.toInt()))
    }

    @Test
    fun textOnAGreenOrRedButtonIsReadable() {
        // ember's and mono's
        for (fill in listOf(0xFF7EC27E, 0xFFE06C6C, 0xFFE6E6E6, 0xFFFFFFFF)) assertEquals(black, inkOn(fill.toInt()))
        // paper's
        for (fill in listOf(0xFF2F7A35, 0xFFB3261E)) assertEquals(white, inkOn(fill.toInt()))
    }
}

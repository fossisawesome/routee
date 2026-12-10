package routee.phone.logic

import org.junit.Assert.assertEquals
import org.junit.Test

class ColoursTest {
    private val black = 0xFF000000.toInt()
    private val white = 0xFFFFFFFF.toInt()

    private val grey = 0xFF808080.toInt()

    @Test
    fun textOnAThemesAccentIsReadable() {
        // ember, glacier, moss and mono: white can't be read on these.
        for (accent in listOf(0xFFE5A54B, 0xFF5FB3C9, 0xFFA7C957, 0xFFFFFFFF)) assertEquals(black, inks(accent.toInt(), grey, grey).accent)
        // paper
        assertEquals(white, inks(0xFF9A5200.toInt(), grey, grey).accent)
    }

    @Test
    fun textOnAGreenOrRedButtonIsReadable() {
        // ember's and mono's
        assertEquals(Inks(black, black, black), inks(grey, 0xFF7EC27E.toInt(), 0xFFE06C6C.toInt()))
        assertEquals(Inks(black, black, black), inks(grey, 0xFFE6E6E6.toInt(), 0xFFFFFFFF.toInt()))
        // paper's
        assertEquals(Inks(black, white, white), inks(grey, 0xFF2F7A35.toInt(), 0xFFB3261E.toInt()))
    }
}

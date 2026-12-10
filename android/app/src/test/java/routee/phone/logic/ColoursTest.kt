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
}

package routee.phone.logic

import org.junit.Assert.assertEquals
import org.junit.Test
import routee.phone.AppIcon

class AppIconTest {
    @Test fun aPaletteKeepsItsIcon() {
        assertEquals("caput-mortuum", AppIcon.paletteOf("caput-mortuum"))
        assertEquals("yinmn", AppIcon.paletteOf("yinmn"))
    }

    @Test fun aLightTwinSharesTheDarkIcon() {
        assertEquals("eigengrau", AppIcon.paletteOf("eigengrau-light"))
        assertEquals("wisteria", AppIcon.paletteOf("wisteria-light"))
    }

    @Test fun anythingElseGetsWisteria() {
        assertEquals("wisteria", AppIcon.paletteOf("ember"))
        assertEquals("wisteria", AppIcon.paletteOf("my-own-theme"))
        assertEquals("wisteria", AppIcon.paletteOf(""))
    }
}

package routee.phone.logic

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Base64

class ArtifactsTest {
    private fun b64(s: String) = Base64.getEncoder().encodeToString(s.toByteArray())

    @Test
    fun partsJoinBackInOrderAndKeepMultibyteText() {
        val p = ArtifactParts(2)
        assertTrue(p.add(0, b64("<p>é")))
        assertFalse(p.complete)
        assertTrue(p.add(1, b64("</p>")))
        assertTrue(p.complete)
        assertEquals("<p>é</p>", p.text())
    }

    @Test
    fun aPartOutOfPlaceRepeatedOrBrokenIsRefused() {
        val p = ArtifactParts(2)
        assertFalse(p.add(1, b64("x")))
        assertTrue(p.add(0, b64("a")))
        assertFalse(p.add(0, b64("a")))
        assertFalse(p.add(1, "not base64!"))
        assertTrue(p.add(1, b64("b")))
        assertFalse(p.add(2, b64("c")))
        assertEquals("ab", p.text())
    }

    @Test
    fun anArtifactOverTheLimitStopsBeingTaken() {
        val p = ArtifactParts(3)
        val big = "x".repeat(ARTIFACT_MAX_BYTES - 1)
        assertTrue(p.add(0, b64(big)))
        assertFalse(p.add(1, b64("yy")))
        assertFalse(p.complete)
    }

    @Test
    fun theWallsComeBeforeAnythingThePageCanRun() {
        val page = walledPage("html", "<script>alert(1)</script><p>hi</p>")
        assertTrue(page.startsWith("<meta http-equiv=\"Content-Security-Policy\""))
        assertTrue(page.indexOf("Content-Security-Policy") < page.indexOf("<script>"))
        assertTrue(ARTIFACT_CSP.contains("connect-src 'none'") && ARTIFACT_CSP.contains("default-src 'none'"))
    }

    @Test
    fun aDoctypeStaysFirstSoThePageIsNotDrawnInQuirksMode() {
        val page = walledPage("html", "<!DOCTYPE html>\n<html><script>x</script></html>")
        assertTrue(page.startsWith("<!DOCTYPE html>"))
        assertTrue(page.indexOf("Content-Security-Policy") < page.indexOf("<script>"))
    }

    @Test
    fun aDrawingIsWrappedSoItFillsTheScreenUnderTheSameWalls() {
        val page = walledPage("svg", "<svg><script>x</script></svg>")
        assertTrue(page.startsWith("<!doctype html>"))
        assertTrue(page.indexOf("Content-Security-Policy") < page.indexOf("<svg"))
    }

    @Test
    fun onlyATrustedPageOrDrawingRuns() {
        assertTrue(showsAsPage("html", true))
        assertTrue(showsAsPage("svg", true))
        assertFalse(showsAsPage("html", false))
        assertFalse(showsAsPage("md", true))
    }

    @Test
    fun troubleUsesRouteesWordsElseItsOwn() {
        assertEquals("nope", artifactTrouble("error", "nope"))
        assertEquals("That page is gone.", artifactTrouble("gone", ""))
        assertTrue(artifactTrouble("too_big", "").contains("2 MB"))
        assertEquals("routee couldn't open this.", artifactTrouble("error", ""))
    }

    @Test
    fun aSavedNameIsSafeAndEndsInItsKind() {
        assertEquals("Sales.html", artifactFileName("html", "Sales"))
        assertEquals("a.html", artifactFileName("html", "a.html"))
        assertEquals("notes.md", artifactFileName("md", "NOTES.md".lowercase()))
        assertEquals("a_b_c.svg", artifactFileName("svg", "a/b:c"))
        assertEquals("artifact.md", artifactFileName("md", "  "))
        assertEquals("image/svg+xml", artifactMime("svg"))
    }
}

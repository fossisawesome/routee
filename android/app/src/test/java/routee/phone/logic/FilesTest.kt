package routee.phone.logic

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import routee.phone.FileState

class FilesTest {
    @Test
    fun routeesLimitsAreToldBeforeUploading() {
        assertNull(refusal("a.png", 1000, emptyList()))
        assertNull(refusal("notes.md", MAX_TEXT, emptyList()))
        assertEquals("That file is empty.", refusal("a.txt", 0, emptyList()))
        assertEquals("Images can be up to 10 MB.", refusal("a.jpg", MAX_IMAGE + 1, emptyList()))
        assertTrue(refusal("big.log", MAX_TEXT + 1, emptyList())!!.startsWith("Only images"))
        assertEquals("That's as many files as one prompt takes.", refusal("a.txt", 5, List(MAX_FILES) { 1L }))
        assertEquals("That's more than one prompt takes in all.", refusal("a.png", 6, listOf(MAX_TOTAL - 5)))
        // An image by its name is judged as one, whatever the bytes are.
        assertNull(refusal("a.WEBP", MAX_IMAGE, emptyList()))
    }

    @Test
    fun smallPhotosGoAsTheyAre() {
        assertNull(photoPlan("a.jpg", 400_000, 3000, 2000))
        assertNull(photoPlan("a.png", AS_IS, 1000, 1000))
    }

    @Test
    fun bigAndUnknownPhotosAreShrunkToJpeg() {
        // Too many bytes.
        assertEquals(Shrink(2048, 1536), photoPlan("a.jpg", 6_000_000, 4000, 3000))
        // A phone's portrait photo: the long side is the height.
        assertEquals(Shrink(1536, 2048), photoPlan("a.jpg", 6_000_000, 3000, 4000))
        // HEIC isn't a kind routee takes, however small.
        assertEquals(Shrink(800, 600), photoPlan("IMG.heic", 90_000, 800, 600))
        // Few bytes but huge in pixels.
        assertEquals(Shrink(2048, 1024), photoPlan("a.png", 100_000, 8192, 4096 + 1))
        // A degenerate size never makes a zero.
        assertEquals(Shrink(1, 1), photoPlan("a.heic", 10, 0, 0))
    }

    @Test
    fun jpegsKeepTheirNameWithoutTheOldEnding() {
        assertEquals("IMG_1.jpg", jpegName("IMG_1.heic"))
        assertEquals("a.b.jpg", jpegName("a.b.png"))
        assertEquals("photo.jpg", jpegName(".heic"))
        assertEquals("noext.jpg", jpegName("noext"))
    }

    @Test
    fun partsCoverTheFileOnceEach() {
        assertEquals(emptyList<IntRange>(), parts(0))
        assertEquals(listOf(0 until 10), parts(10))
        val all = parts(CHUNK * 2 + 5)
        assertEquals(3, all.size)
        assertEquals(listOf(CHUNK, CHUNK, 5), all.map { it.last - it.first + 1 })
        assertEquals(0, all.first().first)
        assertEquals(CHUNK * 2 + 4, all.last().last)
        // The wire takes 48 KiB and base64 makes it a third bigger: still under routee's frame.
        assertTrue(CHUNK / 3 * 4 + 4 < 256 * 1024)
    }

    @Test
    fun progressStaysBetweenZeroAndOne() {
        assertEquals(0f, progress(0, 0), 0f)
        assertEquals(0.5f, progress(50, 100), 0f)
        assertEquals(1f, progress(500, 100), 0f)
    }

    @Test
    fun rewindOffersFilesOnlyWithACheckpoint() {
        val without = rewindChoices(false)
        assertEquals(listOf(true to false), without.map { it.conversation to it.code })
        val with = rewindChoices(true)
        assertEquals(listOf(true to false, true to true), with.map { it.conversation to it.code })
        // Each says what can't be undone.
        assertTrue(with.all { "can't be undone" in it.warning })
    }

    @Test
    fun rewindWaitsForAnUnlockedIdleConnectedPhone() {
        assertNull(rewindBlock(connected = true, unlocked = true, busy = false))
        assertEquals("Connect to your PC first.", rewindBlock(false, true, false))
        assertEquals("Unlock the phone to rewind.", rewindBlock(true, false, false))
        assertEquals("Wait for this turn to finish.", rewindBlock(true, true, true))
    }

    @Test
    fun aRemovedFileThatFailedIsDroppedOnThePc() {
        assertTrue(dropsWhenRemoved(FileState.FAILED))
        assertTrue(dropsWhenRemoved(FileState.READY))
        // The upload drops these when it sees they're gone.
        assertFalse(dropsWhenRemoved(FileState.SENDING))
        assertFalse(dropsWhenRemoved(FileState.READING))
    }
}

package routee.phone.logic

import routee.phone.FileState

/** What one prompt takes: routee refuses more, these only tell the person sooner. */
const val MAX_FILES = 8
const val MAX_TOTAL = 20L * 1024 * 1024
const val MAX_TEXT = 256L * 1024
const val MAX_IMAGE = 10L * 1024 * 1024

/** The size of one upload part before base64 (routee's `UPLOAD_CHUNK`). */
const val CHUNK = 48 * 1024

/** A photo this small, in a kind routee takes, goes as it is. */
const val AS_IS = 1536L * 1024

/** The longest side a shrunk photo keeps. */
const val LONG_EDGE = 2048

private val IMAGES = setOf("png", "jpg", "jpeg", "gif", "webp")

fun extension(name: String) = name.substringAfterLast('.', "").lowercase()

fun isImage(name: String) = extension(name) in IMAGES

/** Why [name] of [size] bytes can't join the files already [held] (their sizes), or null. */
fun refusal(name: String, size: Long, held: List<Long>): String? = when {
    size <= 0 -> "That file is empty."
    isImage(name) && size > MAX_IMAGE -> "Images can be up to 10 MB."
    !isImage(name) && size > MAX_TEXT -> "Only images (png, jpg, gif, webp) and text files up to 256 KB can be attached."
    held.size >= MAX_FILES -> "That's as many files as one prompt takes."
    held.sum() + size > MAX_TOTAL -> "That's more than one prompt takes in all."
    else -> null
}

/** How a photo is made smaller: scaled so its longest side is [LONG_EDGE] at most, saved as JPEG. */
data class Shrink(val width: Int, val height: Int)

/**
 * What to do with a photo before it goes: null to send it as it is, or the size to save it at.
 * Anything routee doesn't take (HEIC, say) and anything big is saved as a smaller JPEG.
 */
fun photoPlan(name: String, bytes: Long, width: Int, height: Int): Shrink? {
    val fine = isImage(name) && bytes <= AS_IS && maxOf(width, height) <= LONG_EDGE * 2
    if (fine) return null
    val longest = maxOf(width, height).coerceAtLeast(1)
    if (longest <= LONG_EDGE) return Shrink(width.coerceAtLeast(1), height.coerceAtLeast(1))
    fun scaled(side: Int) = (side.toLong() * LONG_EDGE / longest).toInt().coerceAtLeast(1)
    return Shrink(scaled(width), scaled(height))
}

/** [name] with a .jpg ending, for a photo saved as JPEG. */
fun jpegName(name: String): String {
    val stem = name.substringBeforeLast('.', name).ifBlank { "photo" }
    return "$stem.jpg"
}

/** The ranges that cut [total] bytes into parts of at most [CHUNK]. */
fun parts(total: Int): List<IntRange> {
    val out = ArrayList<IntRange>()
    var at = 0
    while (at < total) {
        val end = minOf(at + CHUNK, total)
        out.add(at until end)
        at = end
    }
    return out
}

/** What the box shows for a file that's still on its way: a share from 0 to 1. */
fun progress(sent: Long, size: Long) = if (size <= 0) 0f else (sent.toFloat() / size).coerceIn(0f, 1f)

/** One thing under "Rewind": what it does and what can't be undone. */
data class RewindChoice(val name: String, val note: String, val conversation: Boolean, val code: Boolean, val warning: String)

/** What can be rewound to before a message: the conversation always, the files with a [checkpoint]. */
fun rewindChoices(checkpoint: Boolean): List<RewindChoice> = buildList {
    add(
        RewindChoice(
            "Rewind the conversation", "Drops this message and everything after it", true, false,
            "This message and everything after it will be removed from the chat. That can't be undone.",
        ),
    )
    if (checkpoint) {
        add(
            RewindChoice(
                "Rewind the conversation and files", "Also puts the folder's files back as they were", true, true,
                "The chat goes back, and the files the chat changed go back as they were. Changes made since then are lost. That can't be undone.",
            ),
        )
    }
}

/** Why a rewind can't be asked for now, or null. */
fun rewindBlock(connected: Boolean, unlocked: Boolean, busy: Boolean): String? = when {
    !connected -> "Connect to your PC first."
    !unlocked -> "Unlock the phone to rewind."
    busy -> "Wait for this turn to finish."
    else -> null
}

/**
 * Whether taking a file out of the box in [state] tells routee to drop it. One still on its way is
 * dropped by the upload itself when it sees it's gone. A failed one may still hold a place on the
 * PC, which ignores a drop for what it already dropped.
 */
fun dropsWhenRemoved(state: FileState) = state != FileState.SENDING && state != FileState.READING

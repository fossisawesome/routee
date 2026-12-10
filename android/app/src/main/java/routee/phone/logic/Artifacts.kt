package routee.phone.logic

import java.util.Base64

/** Most bytes of an artifact the app keeps; routee refuses bigger ones too. */
const val ARTIFACT_MAX_BYTES = 2 * 1024 * 1024

/** Most parts routee may split an artifact into: 2 MB in parts of 48 KiB, with room over. */
const val ARTIFACT_MAX_PARTS = 64

/**
 * An artifact arriving in parts, in order, under one request. [add] says whether a part was taken:
 * not when it is out of place, repeated, over the size limit, or not base64.
 */
class ArtifactParts(val parts: Int) {
    private val bytes = ArrayList<ByteArray>()
    private var size = 0

    fun add(part: Int, data: String): Boolean {
        if (part != bytes.size || part >= parts) return false
        val chunk = try {
            Base64.getDecoder().decode(data)
        } catch (_: IllegalArgumentException) {
            return false
        }
        if (size + chunk.size > ARTIFACT_MAX_BYTES) return false
        size += chunk.size
        bytes.add(chunk)
        return true
    }

    val complete get() = bytes.size == parts

    /** The whole text, once [complete]. */
    fun text(): String {
        val all = ByteArray(size)
        var at = 0
        for (b in bytes) {
            b.copyInto(all, at)
            at += b.size
        }
        return String(all, Charsets.UTF_8)
    }
}

/**
 * What a page may do in the app: run its own script and style, show images and fonts that came inside it,
 * and nothing else. The same walls as the desktop's frame (which also sets `sandbox`; the app's WebView
 * gets that from having no origin, no storage and no network).
 */
const val ARTIFACT_CSP = "default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval'; style-src 'unsafe-inline'; " +
    "img-src data: blob:; font-src data:; media-src data: blob:; connect-src 'none'; form-action 'none'; base-uri 'none'"

private const val WALL = "<meta http-equiv=\"Content-Security-Policy\" content=\"$ARTIFACT_CSP\">" +
    "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">"

private val DOCTYPE = Regex("""^\s*<!doctype[^>]*>""", RegexOption.IGNORE_CASE)

/** The page to hand the WebView: [body] with the walls in front of everything that could run. */
fun walledPage(kind: String, body: String): String = when (kind) {
    "svg" -> "<!doctype html>$WALL<body style=\"margin:0\">$body</body>"
    else -> {
        val doctype = DOCTYPE.find(body)
        if (doctype == null) WALL + body else body.substring(0, doctype.range.last + 1) + WALL + body.substring(doctype.range.last + 1)
    }
}

/** Whether to draw the artifact as a page: not for a folder routee doesn't trust, nor for a document. */
fun showsAsPage(kind: String, trusted: Boolean): Boolean = trusted && (kind == "html" || kind == "svg")

/** Why routee couldn't open an artifact, when it gives no words of its own. */
fun artifactTrouble(state: String, message: String): String = message.ifBlank {
    when (state) {
        "gone" -> "That page is gone."
        "too_big" -> "Too big to open here (over 2 MB)."
        else -> "routee couldn't open this."
    }
}

/** A name to save the artifact under: it keeps its own extension, else takes the kind's. */
fun artifactFileName(kind: String, name: String): String {
    val clean = name.replace(Regex("""[\\/:*?"<>|\p{Cntrl}]"""), "_").trim().ifEmpty { "artifact" }
    return if (clean.lowercase().endsWith(".$kind")) clean else "$clean.$kind"
}

fun artifactMime(kind: String): String = when (kind) {
    "html" -> "text/html"
    "svg" -> "image/svg+xml"
    else -> "text/markdown"
}

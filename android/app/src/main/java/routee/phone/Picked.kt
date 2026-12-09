package routee.phone

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.OpenableColumns
import routee.phone.logic.MAX_IMAGE
import routee.phone.logic.MAX_TEXT
import routee.phone.logic.isImage
import routee.phone.logic.jpegName
import routee.phone.logic.photoPlan
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.InputStream
import java.util.concurrent.Executors

/**
 * Photos and files the person picked (or took) for a prompt. Android's own pickers hand over
 * a Uri; this reads it off the main thread, shrinks a big or HEIC photo to a smaller JPEG, and
 * gives the bytes to [Phone.sendFile]. The phone never names a path on the PC: routee names the
 * file once it arrives.
 */
object Picked {
    private val worker = Executors.newSingleThreadExecutor()
    private val main = Handler(Looper.getMainLooper())

    /** Reads [uri] for [chat]'s box; its chip shows while it does. Main thread. [temp] is deleted after. */
    fun add(context: Context, chat: String, uri: Uri, photo: Boolean, temp: File? = null) {
        val app = context.applicationContext
        val name = displayName(app, uri) ?: if (photo) "photo.jpg" else "file"
        val key = Phone.beginFile(chat, name)
        worker.execute {
            val made = try {
                load(app, uri, name)
            } catch (e: OutOfMemoryError) {
                Failed("That file is too big to prepare on this phone.")
            } catch (e: Exception) {
                Failed("Couldn't read that file.")
            } finally {
                temp?.delete()
            }
            main.post {
                when (made) {
                    is Made -> Phone.sendFile(key, made.name, made.bytes)
                    is Failed -> Phone.failFile(key, made.why)
                }
            }
        }
    }

    /** Something went wrong before a file could be picked, such as a refused permission. Main thread. */
    fun refused(chat: String, what: String, why: String) {
        Phone.failFile(Phone.beginFile(chat, what), why)
    }

    private sealed interface Result
    private class Made(val name: String, val bytes: ByteArray) : Result
    private class Failed(val why: String) : Result

    private fun load(context: Context, uri: Uri, name: String): Result {
        val size = querySize(context, uri)
        val heif = name.endsWith(".heic", true) || name.endsWith(".heif", true)
        if (!isImage(name) && !heif) {
            // A text file: routee checks that it is one.
            if (size != null && size > MAX_TEXT) return Failed("Only images (png, jpg, gif, webp) and text files up to 256 KB can be attached.")
            val bytes = open(context, uri).use { readUpTo(it, MAX_TEXT + 1) }
            return Made(name, bytes)
        }
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        open(context, uri).use { BitmapFactory.decodeStream(it, null, bounds) }
        if (size != null && size > 0 && photoPlan(name, size, bounds.outWidth, bounds.outHeight) == null) {
            return Made(name, open(context, uri).use { readUpTo(it, MAX_IMAGE + 1) })
        }
        return shrunk(context, uri, name)
    }

    /** The photo as a JPEG whose longest side is at most 2048, turned the way it was taken. */
    private fun shrunk(context: Context, uri: Uri, name: String): Result {
        val source = ImageDecoder.createSource(context.contentResolver, uri)
        val bitmap = ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
            // Forced: whatever this photo is, it's being made smaller.
            val plan = photoPlan(name, Long.MAX_VALUE, info.size.width, info.size.height)
            if (plan != null) decoder.setTargetSize(plan.width, plan.height)
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        }
        val out = ByteArrayOutputStream()
        bitmap.compress(Bitmap.CompressFormat.JPEG, 85, out)
        bitmap.recycle()
        return Made(jpegName(name), out.toByteArray())
    }

    private fun open(context: Context, uri: Uri): InputStream =
        context.contentResolver.openInputStream(uri) ?: throw IllegalStateException("no stream")

    private fun readUpTo(stream: InputStream, limit: Long): ByteArray {
        val out = ByteArrayOutputStream()
        val buffer = ByteArray(16 * 1024)
        var left = limit
        while (left > 0) {
            val n = stream.read(buffer, 0, minOf(buffer.size.toLong(), left).toInt())
            if (n < 0) break
            out.write(buffer, 0, n)
            left -= n
        }
        return out.toByteArray()
    }

    private fun displayName(context: Context, uri: Uri): String? = column(context, uri, OpenableColumns.DISPLAY_NAME) { it.getString(0) }

    private fun querySize(context: Context, uri: Uri): Long? = column(context, uri, OpenableColumns.SIZE) { if (it.isNull(0)) null else it.getLong(0) }

    private fun <T> column(context: Context, uri: Uri, name: String, read: (android.database.Cursor) -> T?): T? =
        try {
            context.contentResolver.query(uri, arrayOf(name), null, null, null)?.use { if (it.moveToFirst()) read(it) else null }
        } catch (_: Exception) {
            null
        }
}

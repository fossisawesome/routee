package routee.phone

import android.content.Context
import android.graphics.Typeface
import android.os.Handler
import android.os.Looper
import androidx.core.content.res.ResourcesCompat
import java.util.concurrent.CopyOnWriteArraySet
import kotlin.math.roundToInt
import uniffi.routee_phone.Message

/**
 * The app's colours and type. routee sends its desktop theme when the phone connects and
 * whenever it changes ([Message.Theme]); the last one is kept, so the app opens in it. Until a
 * PC has sent one (or when unpaired) it's the "nothing" theme: black, white and one red.
 */
object Palette {
    var name = "nothing"
        private set
    var bg = 0xFF000000.toInt()
        private set
    var surface = 0xFF111111.toInt()
        private set
    var border = 0xFF222222.toInt()
        private set
    var fg = 0xFFF2F2F2.toInt()
        private set
    var dim = 0xFF8C8C8C.toInt()
        private set
    var accent = 0xFFD71921.toInt()
        private set
    var accent2 = 0xFFFFFFFF.toInt()
        private set
    var ok = 0xFF4CAF50.toInt()
        private set
    var warn = 0xFFE0A100.toInt()
        private set
    var err = 0xFFD71921.toInt()
        private set

    /** A pressed or selected row: the foreground at 6% over the background. */
    val hl: Int get() = blend(bg, fg, 0.06f)
    /** Quiet fills (secondary buttons, fields): the foreground at 10% over the background. */
    val fill: Int get() = blend(bg, fg, 0.10f)
    /** Text on an accent-coloured surface: black or white, whichever has more contrast (as on the desktop). */
    val onAccent: Int get() = on(accent)
    /** Black or white, whichever reads better on [fill]. */
    fun on(fill: Int): Int = if (lum(fill) > 0.179) 0xFF000000.toInt() else 0xFFFFFFFF.toInt()
    /** True for light themes such as paper, where off switches get an outline to stay visible. */
    val light: Boolean get() = lum(bg) > 0.4

    val sans: Typeface = Typeface.DEFAULT
    val sansBold: Typeface = Typeface.create(Typeface.DEFAULT, Typeface.BOLD)
    val mono: Typeface = Typeface.MONOSPACE
    private var displayFace: Typeface? = null

    /** The dot-matrix face for numbers (timers, counts). Falls back to monospace. */
    fun display(ctx: Context): Typeface =
        displayFace ?: (runCatching { ResourcesCompat.getFont(ctx, R.font.doto) }.getOrNull() ?: mono).also { displayFace = it }

    /** Called on the main thread after the colours change. */
    val listeners = CopyOnWriteArraySet<() -> Unit>()

    private const val PREFS = "routee_theme"
    private val main = Handler(Looper.getMainLooper())

    /** The theme routee sent last time, if any. Call once at app start. */
    fun load(ctx: Context) {
        val p = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val saved = p.getString("name", null) ?: return
        set(saved, p.getString("bg", null), p.getString("surface", null), p.getString("border", null), p.getString("fg", null),
            p.getString("dim", null), p.getString("accent", null), p.getString("accent2", null), p.getString("ok", null),
            p.getString("warn", null), p.getString("err", null))
    }

    /** Takes a theme from routee: keeps it, and tells the open screens. Bad colours are ignored. */
    fun apply(t: Message.Theme, ctx: Context) {
        val changed = set(t.name, t.bg, t.surface, t.border, t.fg, t.dim, t.accent, t.accent2, t.ok, t.warn, t.err)
        if (!changed) return
        ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
            .putString("name", name).putString("bg", hex(bg)).putString("surface", hex(surface)).putString("border", hex(border))
            .putString("fg", hex(fg)).putString("dim", hex(dim)).putString("accent", hex(accent)).putString("accent2", hex(accent2))
            .putString("ok", hex(ok)).putString("warn", hex(warn)).putString("err", hex(err))
            .apply()
        val tell = Runnable { listeners.forEach { it() } }
        if (Looper.myLooper() == Looper.getMainLooper()) tell.run() else main.post(tell)
    }

    /** Back to "nothing" (the phone was unpaired): forgets the saved theme and tells the screens. */
    fun reset(ctx: Context) {
        apply(Message.Theme("nothing", "#000000", "#111111", "#222222", "#f2f2f2", "#8c8c8c", "#d71921", "#ffffff", "#4caf50", "#e0a100", "#d71921"), ctx)
        // apply() saved it; an empty store means "nothing" too, and reads as unpaired.
        ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().clear().apply()
    }

    /** Sets every colour that parses; returns whether anything changed. */
    private fun set(
        n: String, b: String?, s: String?, bo: String?, f: String?, d: String?,
        a: String?, a2: String?, o: String?, w: String?, e: String?,
    ): Boolean {
        val before = listOf(name, bg, surface, border, fg, dim, accent, accent2, ok, warn, err)
        name = n
        parse(b)?.let { bg = it }
        parse(s)?.let { surface = it }
        parse(bo)?.let { border = it }
        parse(f)?.let { fg = it }
        parse(d)?.let { dim = it }
        parse(a)?.let { accent = it }
        parse(a2)?.let { accent2 = it }
        parse(o)?.let { ok = it }
        parse(w)?.let { warn = it }
        parse(e)?.let { err = it }
        return before != listOf(name, bg, surface, border, fg, dim, accent, accent2, ok, warn, err)
    }

    /** `#rrggbb` as an opaque colour, or null. */
    internal fun parse(s: String?): Int? {
        if (s == null || s.length != 7 || s[0] != '#') return null
        val v = s.substring(1).toIntOrNull(16) ?: return null
        return (0xFF shl 24) or v
    }

    private fun hex(c: Int) = String.format("#%06x", c and 0xFFFFFF)

    /** WCAG relative luminance. */
    private fun lum(c: Int): Double {
        fun ch(shift: Int): Double {
            val s = ((c shr shift) and 0xFF) / 255.0
            return if (s <= 0.03928) s / 12.92 else Math.pow((s + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
    }
}

/** [a] moved [t] of the way towards [b], opaque. */
internal fun blend(a: Int, b: Int, t: Float): Int {
    fun ch(shift: Int) = (((a shr shift) and 0xFF) * (1 - t) + ((b shr shift) and 0xFF) * t).roundToInt()
    return (0xFF shl 24) or (ch(16) shl 16) or (ch(8) shl 8) or ch(0)
}

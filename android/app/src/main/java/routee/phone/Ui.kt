package routee.phone

import android.animation.ValueAnimator
import android.app.Activity
import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.StateListDrawable
import android.os.Build
import android.os.SystemClock
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.style.ForegroundColorSpan
import android.view.Gravity
import android.view.HapticFeedbackConstants
import android.view.View
import android.view.ViewGroup
import android.view.animation.PathInterpolator
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TableLayout
import android.widget.TableRow
import android.widget.TextView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import kotlin.math.max
import kotlin.math.roundToInt

/**
 * routee's desktop look, on the phone (src/styles.css): one monospace font, box-drawn panels
 * with the label set into the top border, square bordered buttons, no rounded corners, shadows
 * or gradients. The screens are built in code from these pieces; there are no layout files.
 */
object Tui {
    const val BG = 0xFF0D0F12.toInt()
    const val PANEL = 0xFF12151A.toInt()
    const val BORDER = 0xFF2A2F38.toInt()
    const val FG = 0xFFD6DAE0.toInt()
    const val DIM = 0xFF8B93A1.toInt()
    const val ACCENT = 0xFFE5A54B.toInt()
    const val ACCENT2 = 0xFFC49BFF.toInt()
    const val OK = 0xFF7EC27E.toInt()
    const val WARN = ACCENT
    const val ERR = 0xFFE06C6C.toInt()
    /** A pressed or selected row: the foreground at 6% over the background (--hl). */
    const val HL = 0xFF191B1E.toInt()

    val mono: Typeface = Typeface.MONOSPACE
    val monoBold: Typeface = Typeface.create(Typeface.MONOSPACE, Typeface.BOLD)

    /** A strong ease-out: movement starts at once, so a press feels answered. */
    val easeOut = PathInterpolator(0.23f, 1f, 0.32f, 1f)

    /** Off when the user turned animations off (Developer options or Remove animations). */
    fun motion(): Boolean = ValueAnimator.areAnimatorsEnabled()
}

internal fun Context.dp(v: Number): Int = (v.toFloat() * resources.displayMetrics.density).roundToInt()

/** Coloured runs of text, for lines like "● connected" or "> you: …". */
internal class Spans {
    private val b = SpannableStringBuilder()
    fun add(text: CharSequence, color: Int = Tui.FG): Spans {
        b.append(text, ForegroundColorSpan(color), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        return this
    }
    fun build(): CharSequence = b
}

internal fun spans(block: Spans.() -> Unit): CharSequence = Spans().apply(block).build()

// ---------- the screen ----------

/**
 * A full screen: title bar, scrolling body, an optional fixed action area, and the status bar,
 * like routee's desktop window. Draws edge to edge and keeps its content out of the system bars
 * (Android 15 forces edge to edge for apps targeting it).
 */
internal class Screen(private val activity: Activity, section: String) {
    private val ctx: Context = activity
    val root = LinearLayout(ctx).apply {
        orientation = LinearLayout.VERTICAL
        setBackgroundColor(Tui.BG)
    }
    private val titlebar = LinearLayout(ctx).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        setPadding(ctx.dp(20), ctx.dp(10), ctx.dp(20), ctx.dp(10))
    }
    /** Right-hand side of the title bar (a call timer, a step counter). */
    val titleRight: TextView
    val scroll = ScrollView(ctx).apply { isFillViewport = true; isVerticalScrollBarEnabled = false }
    /** Where the boxes go. */
    val body = LinearLayout(ctx).apply {
        orientation = LinearLayout.VERTICAL
        setPadding(ctx.dp(20), ctx.dp(24), ctx.dp(20), ctx.dp(24))
    }
    /** Fixed actions above the status bar, in thumb reach (answer, hang up). */
    val actions = LinearLayout(ctx).apply {
        orientation = LinearLayout.VERTICAL
        setPadding(ctx.dp(20), 0, ctx.dp(20), ctx.dp(16))
        visibility = View.GONE
    }
    private val statusbar = LinearLayout(ctx).apply {
        orientation = LinearLayout.VERTICAL
        setBackgroundColor(Tui.PANEL)
    }
    val status: TextView

    init {
        titlebar.addView(TextView(ctx).apply {
            text = spans { add("routee", Tui.ACCENT); add("  $section", Tui.DIM) }
            typeface = Tui.monoBold
            textSize = 15f
        })
        titlebar.addView(View(ctx), LinearLayout.LayoutParams(0, 1, 1f))
        titleRight = TextView(ctx).apply { typeface = Tui.mono; textSize = 13f; setTextColor(Tui.DIM) }
        titlebar.addView(titleRight)
        root.addView(titlebar)
        root.addView(rule(ctx))
        scroll.addView(body)
        root.addView(scroll, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))
        root.addView(actions)
        statusbar.addView(rule(ctx))
        status = TextView(ctx).apply {
            typeface = Tui.mono
            textSize = 12f
            setTextColor(Tui.DIM)
            setPadding(ctx.dp(20), ctx.dp(6), ctx.dp(20), ctx.dp(6))
            isSingleLine = true
            ellipsize = android.text.TextUtils.TruncateAt.END
        }
        statusbar.addView(status)
        root.addView(statusbar)

        activity.window.statusBarColor = android.graphics.Color.TRANSPARENT
        activity.window.navigationBarColor = android.graphics.Color.TRANSPARENT
        WindowCompat.setDecorFitsSystemWindows(activity.window, false)
        ViewCompat.setOnApplyWindowInsetsListener(root) { _, insets ->
            val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
            // Edge to edge, adjustResize does nothing: lift the bottom over the keyboard here.
            val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
            root.setPadding(bars.left, 0, bars.right, 0)
            titlebar.setPadding(ctx.dp(20), bars.top + ctx.dp(10), ctx.dp(20), ctx.dp(10))
            status.setPadding(ctx.dp(20), ctx.dp(6), ctx.dp(20), ctx.dp(6) + max(bars.bottom, ime.bottom))
            insets
        }
        activity.setContentView(root)
    }

    fun box(label: String): Box = Box(ctx, label).also { body.addBlock(it) }
}

/** A 1dp horizontal line in the border colour. */
internal fun rule(ctx: Context): View = View(ctx).apply {
    setBackgroundColor(Tui.BORDER)
    layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, max(1, ctx.dp(1)))
}

/** Adds a block with the desktop's spacing between boxes. */
internal fun LinearLayout.addBlock(v: View, gapDp: Int = 22) {
    val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
    if (childCount > 0) lp.topMargin = context.dp(gapDp)
    addView(v, lp)
}

// ---------- boxes ----------

/**
 * A panel with a 1dp border and its label set into the top edge, like `.box` on the desktop.
 * [tone] colours the border and label: the accent marks the box that needs you now.
 */
internal class Box(ctx: Context, label: String) : LinearLayout(ctx) {
    private val stroke = max(1, ctx.dp(1)).toFloat()
    private val paint = Paint().apply { style = Paint.Style.STROKE; strokeWidth = stroke }
    val label: TextView = TextView(ctx).apply {
        text = label
        typeface = Tui.mono
        textSize = 12f
        setBackgroundColor(Tui.BG)
        setPadding(ctx.dp(6), 0, ctx.dp(6), 0)
        ViewCompat.setAccessibilityHeading(this, true)
    }

    var tone: Int = Tui.BORDER
        set(v) {
            field = v
            label.setTextColor(if (v == Tui.BORDER) Tui.DIM else v)
            invalidate()
        }

    init {
        orientation = VERTICAL
        setWillNotDraw(false)
        setPadding(ctx.dp(14), 0, ctx.dp(14), ctx.dp(14))
        addView(this.label, LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
            leftMargin = -ctx.dp(4)
            bottomMargin = ctx.dp(8)
        })
        tone = Tui.BORDER
    }

    fun setLabel(text: String) {
        label.text = text
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        paint.color = tone
        val top = label.height / 2f
        val h = stroke / 2
        canvas.drawRect(h, top + h, width - h, height - h, paint)
    }

    /** Removes everything but the label. */
    fun clear() {
        while (childCount > 1) removeViewAt(1)
    }
}

// ---------- text ----------

internal fun ViewGroup.line(
    text: CharSequence = "",
    color: Int = Tui.FG,
    size: Float = 14f,
    bold: Boolean = false,
    topDp: Int = 0,
): TextView = TextView(context).apply {
    this.text = text
    setTextColor(color)
    textSize = size
    typeface = if (bold) Tui.monoBold else Tui.mono
    setLineSpacing(0f, 1.3f)
    setTextIsSelectable(false)
}.also {
    val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
    lp.topMargin = context.dp(topDp)
    addView(it, lp)
}

/** Text in a panel: exact input (commands, diffs), shown in full, wrapped, selectable. */
internal fun ViewGroup.code(text: CharSequence, topDp: Int = 8): TextView = TextView(context).apply {
    this.text = text
    setTextColor(Tui.FG)
    textSize = 12.5f
    typeface = Tui.mono
    setLineSpacing(0f, 1.25f)
    setBackgroundColor(Tui.PANEL)
    setPadding(context.dp(10), context.dp(8), context.dp(10), context.dp(8))
    setTextIsSelectable(true)
}.also {
    val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
    lp.topMargin = context.dp(topDp)
    addView(it, lp)
}

/** Label / value rows, the label column sized to its longest label (`.kv`). */
internal class Kv(ctx: Context) : TableLayout(ctx) {
    init {
        isShrinkAllColumns = false
        setColumnShrinkable(1, true)
        setColumnStretchable(1, true)
    }

    fun row(label: String, value: CharSequence, color: Int = Tui.FG): TextView {
        val r = TableRow(context)
        r.addView(TextView(context).apply {
            text = label
            setTextColor(Tui.DIM)
            textSize = 13f
            typeface = Tui.mono
            setPadding(0, context.dp(2), context.dp(14), context.dp(2))
        })
        val v = TextView(context).apply {
            text = value
            setTextColor(color)
            textSize = 13f
            typeface = Tui.mono
            setPadding(0, context.dp(2), 0, context.dp(2))
        }
        r.addView(v)
        addView(r)
        return v
    }
}

internal fun ViewGroup.kv(topDp: Int = 0): Kv = Kv(context).also {
    val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
    lp.topMargin = context.dp(topDp)
    addView(it, lp)
}

/**
 * Text that redraws itself on a timer while it's on screen: spinners, the blinking cursor,
 * call timers, countdowns. Stops when detached, and when animations are off it draws once per
 * second at most (a countdown still has to count).
 */
internal class Ticking(ctx: Context, private val periodMs: Long, private val render: (tick: Long) -> CharSequence) : TextView(ctx) {
    private val started = SystemClock.elapsedRealtime()
    private val step = Runnable { tick() }

    init {
        typeface = Tui.mono
        textSize = 14f
        setTextColor(Tui.FG)
        setLineSpacing(0f, 1.3f)
    }

    private fun tick() {
        val elapsed = SystemClock.elapsedRealtime() - started
        text = render(elapsed / periodMs)
        val next = if (Tui.motion()) periodMs else max(periodMs, 1000L)
        postDelayed(step, next)
    }

    fun refresh() {
        removeCallbacks(step)
        if (isAttachedToWindow) tick()
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        tick()
    }

    override fun onDetachedFromWindow() {
        removeCallbacks(step)
        super.onDetachedFromWindow()
    }
}

internal fun ViewGroup.ticking(periodMs: Long, topDp: Int = 0, render: (Long) -> CharSequence): Ticking =
    Ticking(context, periodMs, render).also {
        val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        lp.topMargin = context.dp(topDp)
        addView(it, lp)
    }

/** The terminal spinner: | / - \ (a slower "…" when animations are off). */
internal fun spinner(tick: Long): String = if (Tui.motion()) "|/-\\"[(tick % 4).toInt()].toString() else "…"

// ---------- buttons ----------

internal enum class Look { PLAIN, PRIMARY, SOLID, DANGER, OK_SOLID, ERR_SOLID }

/**
 * A square bordered button, as on the desktop (`.btn`). No ripple: a press darkens the face and
 * scales to 0.97 in 120 ms with a strong ease-out, and lets go in 160 ms, so it answers the
 * finger at once.
 */
internal class TuiButton(ctx: Context, label: String, look: Look) : TextView(ctx) {
    private var wasPressed = false

    init {
        text = label
        typeface = Tui.mono
        textSize = 15f
        gravity = Gravity.CENTER
        minHeight = ctx.dp(52)
        setPadding(ctx.dp(16), ctx.dp(10), ctx.dp(16), ctx.dp(10))
        isClickable = true
        isFocusable = true
        setLook(look)
    }

    fun setLook(look: Look) {
        val (line, fill, ink) = when (look) {
            Look.PLAIN -> Triple(Tui.BORDER, Tui.BG, Tui.FG)
            Look.PRIMARY -> Triple(Tui.ACCENT, Tui.BG, Tui.ACCENT)
            Look.SOLID -> Triple(Tui.ACCENT, Tui.ACCENT, Tui.BG)
            Look.DANGER -> Triple(Tui.ERR, Tui.BG, Tui.ERR)
            Look.OK_SOLID -> Triple(Tui.OK, Tui.OK, Tui.BG)
            Look.ERR_SOLID -> Triple(Tui.ERR, Tui.ERR, Tui.BG)
        }
        val solid = fill != Tui.BG
        val pressedFill = if (solid) blend(fill, Tui.BG, 0.18f) else Tui.HL
        background = StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_pressed), face(line, pressedFill))
            addState(intArrayOf(), face(line, fill))
        }
        setTextColor(ink)
        typeface = if (solid) Tui.monoBold else Tui.mono
    }

    private fun face(line: Int, fill: Int) = GradientDrawable().apply {
        shape = GradientDrawable.RECTANGLE
        cornerRadius = 0f
        setColor(fill)
        setStroke(max(1, context.dp(1)), line)
    }

    override fun setEnabled(enabled: Boolean) {
        super.setEnabled(enabled)
        alpha = if (enabled) 1f else 0.45f
    }

    override fun drawableStateChanged() {
        super.drawableStateChanged()
        val p = isPressed
        if (p == wasPressed) return
        wasPressed = p
        if (!Tui.motion()) return
        animate().cancel()
        animate()
            .scaleX(if (p) 0.97f else 1f)
            .scaleY(if (p) 0.97f else 1f)
            .setDuration(if (p) 120 else 160)
            .setInterpolator(Tui.easeOut)
            .start()
    }

    override fun getAccessibilityClassName(): CharSequence = Button::class.java.name
}

internal fun ViewGroup.button(label: String, look: Look = Look.PLAIN, topDp: Int = 10, onClick: () -> Unit): TuiButton =
    TuiButton(context, label, look).apply { setOnClickListener { onClick() } }.also {
        val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        lp.topMargin = context.dp(topDp)
        addView(it, lp)
    }

/** Two buttons side by side, e.g. [cancel] [it matches]. */
internal fun ViewGroup.buttonRow(topDp: Int = 12): LinearLayout = LinearLayout(context).apply {
    orientation = LinearLayout.HORIZONTAL
}.also {
    val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
    lp.topMargin = context.dp(topDp)
    addView(it, lp)
}

internal fun LinearLayout.half(label: String, look: Look, onClick: () -> Unit): TuiButton =
    TuiButton(context, label, look).apply { setOnClickListener { onClick() } }.also {
        val lp = LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f)
        if (childCount > 0) lp.leftMargin = context.dp(10)
        addView(it, lp)
    }

/** A firm tick for call actions (answer, hang up), like the system dialer. */
internal fun View.confirmTap() {
    performHapticFeedback(
        if (Build.VERSION.SDK_INT >= 30) HapticFeedbackConstants.CONFIRM else HapticFeedbackConstants.VIRTUAL_KEY
    )
}

private fun blend(a: Int, b: Int, t: Float): Int {
    fun ch(shift: Int) = (((a shr shift) and 0xFF) * (1 - t) + ((b shr shift) and 0xFF) * t).roundToInt()
    return (0xFF shl 24) or (ch(16) shl 16) or (ch(8) shl 8) or ch(0)
}

/** Fades and lifts a block in once (state changes on the scan screen); not for repeated updates. */
internal fun View.enter() {
    if (!Tui.motion()) return
    alpha = 0f
    translationY = context.dp(8).toFloat()
    animate().alpha(1f).translationY(0f).setDuration(220).setInterpolator(Tui.easeOut).start()
}

// ---------- input ----------

/**
 * A text field in the panel colour with a 1dp border, like the desktop's prompt box. Square,
 * monospace, no underline. [minLines] grows it for prompts.
 */
internal fun ViewGroup.input(hint: String, minLines: Int = 1, topDp: Int = 10): android.widget.EditText =
    android.widget.EditText(context).apply {
        this.hint = hint
        setHintTextColor(Tui.DIM)
        setTextColor(Tui.FG)
        textSize = 14f
        typeface = Tui.mono
        setMinLines(minLines)
        maxLines = 8
        gravity = Gravity.TOP or Gravity.START
        inputType = android.text.InputType.TYPE_CLASS_TEXT or
            android.text.InputType.TYPE_TEXT_FLAG_MULTI_LINE or
            android.text.InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
        setPadding(context.dp(10), context.dp(8), context.dp(10), context.dp(8))
        background = GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            cornerRadius = 0f
            setColor(Tui.PANEL)
            setStroke(max(1, context.dp(1)), Tui.BORDER)
        }
    }.also {
        val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        lp.topMargin = context.dp(topDp)
        addView(it, lp)
    }

/** A row you tap: the whole width, the pressed colour on touch, like a list row on the desktop. */
internal fun ViewGroup.row(topDp: Int = 0, onClick: () -> Unit): LinearLayout = LinearLayout(context).apply {
    orientation = LinearLayout.VERTICAL
    setPadding(context.dp(4), context.dp(8), context.dp(4), context.dp(8))
    isClickable = true
    isFocusable = true
    background = StateListDrawable().apply {
        addState(intArrayOf(android.R.attr.state_pressed), GradientDrawable().apply { setColor(Tui.HL) })
        addState(intArrayOf(), GradientDrawable().apply { setColor(android.graphics.Color.TRANSPARENT) })
    }
    setOnClickListener { onClick() }
}.also {
    val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
    lp.topMargin = context.dp(topDp)
    addView(it, lp)
}

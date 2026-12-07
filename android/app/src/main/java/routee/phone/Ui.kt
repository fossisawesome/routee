package routee.phone

import android.animation.ValueAnimator
import android.app.Activity
import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.StateListDrawable
import android.os.Build
import android.os.SystemClock
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.TextUtils
import android.text.style.ForegroundColorSpan
import android.view.Gravity
import android.view.HapticFeedbackConstants
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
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
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * routee's desktop look on the phone (src/styles.css): quiet surfaces with 12dp corners and
 * hairline borders, one accent colour, sans-serif text with monospace only for exact input,
 * and the dot-matrix face for numbers. Colours come from [Palette], which follows the desktop's
 * theme. The screens are built in code from these pieces; there are no layout files.
 */
object Motion {
    /** A strong ease-out: movement starts at once, so a press feels answered. */
    val easeOut = PathInterpolator(0.23f, 1f, 0.32f, 1f)

    /** Off when the user turned animations off (Developer options or Remove animations). */
    fun on(): Boolean = ValueAnimator.areAnimatorsEnabled()
}

internal fun Context.dp(v: Number): Int = (v.toFloat() * resources.displayMetrics.density).roundToInt()

private fun Context.hairline(): Int = max(1, (resources.displayMetrics.density * 0.75f).roundToInt())

/** Coloured runs of text, for lines like "Connected · unlocked". */
internal class Spans {
    private val b = SpannableStringBuilder()
    fun add(text: CharSequence, color: Int = Palette.fg): Spans {
        b.append(text, ForegroundColorSpan(color), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        return this
    }
    fun build(): CharSequence = b
}

internal fun spans(block: Spans.() -> Unit): CharSequence = Spans().apply(block).build()

private fun rounded(fill: Int, radius: Float, stroke: Int = 0, strokeColor: Int = 0) = GradientDrawable().apply {
    shape = GradientDrawable.RECTANGLE
    cornerRadius = radius
    setColor(fill)
    if (stroke > 0) setStroke(stroke, strokeColor)
}

// ---------- the screen ----------

/**
 * A full screen: a large title, a scrolling body, an optional fixed action area in thumb reach,
 * and a quiet status line. Draws edge to edge and keeps its content out of the system bars
 * (Android 15 forces edge to edge for apps targeting it).
 *
 * With [live] the screen rebuilds itself when routee sends a new theme; a screen in the middle
 * of a flow that can't be rebuilt (pairing) passes false and picks the theme up next time.
 */
internal class Screen(private val activity: Activity, section: String, live: Boolean = true) {
    private val ctx: Context = activity
    val root = LinearLayout(ctx).apply {
        orientation = LinearLayout.VERTICAL
        setBackgroundColor(Palette.bg)
    }
    private val titlebar = LinearLayout(ctx).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.BOTTOM
        setPadding(ctx.dp(20), ctx.dp(12), ctx.dp(20), ctx.dp(4))
    }
    /** Right-hand side of the title bar (a call timer, a step counter). */
    val titleRight: TextView
    val scroll = ScrollView(ctx).apply { isFillViewport = true; isVerticalScrollBarEnabled = false }
    /** Where the cards go. */
    val body = LinearLayout(ctx).apply {
        orientation = LinearLayout.VERTICAL
        setPadding(ctx.dp(16), ctx.dp(12), ctx.dp(16), ctx.dp(24))
    }
    /** Fixed actions above the status line, in thumb reach (answer, hang up). */
    val actions = LinearLayout(ctx).apply {
        orientation = LinearLayout.VERTICAL
        setPadding(ctx.dp(16), 0, ctx.dp(16), ctx.dp(8))
        visibility = View.GONE
    }
    val status: TextView

    init {
        val titles = LinearLayout(ctx).apply { orientation = LinearLayout.VERTICAL }
        titles.addView(TextView(ctx).apply {
            text = "routee"
            typeface = Palette.display(ctx)
            textSize = 13f
            setTextColor(Palette.dim)
        })
        titles.addView(TextView(ctx).apply {
            text = section.replaceFirstChar { it.uppercase() }
            typeface = Palette.sansBold
            textSize = 30f
            setTextColor(Palette.fg)
            ViewCompat.setAccessibilityHeading(this, true)
        })
        titlebar.addView(titles, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        titleRight = TextView(ctx).apply {
            typeface = Palette.display(ctx)
            textSize = 16f
            setTextColor(Palette.dim)
            setPadding(0, 0, 0, ctx.dp(6))
        }
        titlebar.addView(titleRight)
        root.addView(titlebar)
        scroll.addView(body)
        root.addView(scroll, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))
        root.addView(actions)
        status = TextView(ctx).apply {
            typeface = Palette.sans
            textSize = 12f
            setTextColor(Palette.dim)
            gravity = Gravity.CENTER_HORIZONTAL
            setPadding(ctx.dp(20), ctx.dp(6), ctx.dp(20), ctx.dp(6))
            isSingleLine = true
            ellipsize = TextUtils.TruncateAt.END
        }
        root.addView(status)
        // Before the window calls below: this creates the decor view, and on Android 15+
        // getInsetsController throws without one.
        activity.setContentView(root)

        activity.window.statusBarColor = android.graphics.Color.TRANSPARENT
        activity.window.navigationBarColor = android.graphics.Color.TRANSPARENT
        WindowCompat.setDecorFitsSystemWindows(activity.window, false)
        // Light themes (paper) need dark system bar icons.
        val light = Palette.bg.let { (0.2126 * ((it shr 16) and 0xFF) + 0.7152 * ((it shr 8) and 0xFF) + 0.0722 * (it and 0xFF)) / 255.0 } > 0.6
        WindowCompat.getInsetsController(activity.window, root).apply {
            isAppearanceLightStatusBars = light
            isAppearanceLightNavigationBars = light
        }
        ViewCompat.setOnApplyWindowInsetsListener(root) { _, insets ->
            val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
            // Edge to edge, adjustResize does nothing: lift the bottom over the keyboard here.
            val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
            root.setPadding(bars.left, 0, bars.right, 0)
            titlebar.setPadding(ctx.dp(20), bars.top + ctx.dp(12), ctx.dp(20), ctx.dp(4))
            status.setPadding(ctx.dp(20), ctx.dp(6), ctx.dp(20), ctx.dp(6) + max(bars.bottom, ime.bottom))
            insets
        }
        if (live) {
            val rebuild: () -> Unit = { if (!activity.isFinishing && !activity.isDestroyed) activity.recreate() }
            root.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
                override fun onViewAttachedToWindow(v: View) { Palette.listeners.add(rebuild) }
                override fun onViewDetachedFromWindow(v: View) { Palette.listeners.remove(rebuild) }
            })
        }
    }

    fun box(label: String): Card = Card(ctx, label).also { body.addBlock(it) }
}

/** A hairline across the full width, in the border colour. */
internal fun rule(ctx: Context): View = View(ctx).apply {
    setBackgroundColor(Palette.border)
    layoutParams = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ctx.hairline())
}

/** Adds a block with the desktop's spacing between cards. */
internal fun LinearLayout.addBlock(v: View, gapDp: Int = 24) {
    val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
    if (childCount > 0) lp.topMargin = context.dp(gapDp)
    addView(v, lp)
}

// ---------- cards ----------

/** A small uppercase label above a group, like `.label` on the desktop. */
internal class SectionLabel(ctx: Context, text: String) : TextView(ctx) {
    init {
        this.text = text.uppercase()
        typeface = Palette.sansBold
        textSize = 11f
        letterSpacing = 0.06f
        setTextColor(Palette.dim)
        ViewCompat.setAccessibilityHeading(this, true)
    }
}

/**
 * A section: a [SectionLabel] above a rounded surface (12dp corners, hairline border) holding
 * its content, like `.card` on the desktop. Children are added to the card itself and sit on
 * the surface. [tone] outlines the surface and colours the label: the accent marks the card
 * that needs you now.
 */
internal class Card(ctx: Context, label: String) : LinearLayout(ctx) {
    private val stroke = ctx.hairline().toFloat()
    private val radius = ctx.dp(12).toFloat()
    private val gap = ctx.dp(8)
    private val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }
    private val linePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    private val rect = RectF()
    val label: SectionLabel = SectionLabel(ctx, label)

    var tone: Int = Palette.border
        set(v) {
            field = v
            label.setTextColor(if (v == Palette.border) Palette.dim else v)
            invalidate()
        }

    init {
        orientation = VERTICAL
        setWillNotDraw(false)
        setPadding(ctx.dp(16), 0, ctx.dp(16), ctx.dp(16))
        addView(this.label, LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
            leftMargin = -ctx.dp(12)
            bottomMargin = gap + ctx.dp(14)
        })
        tone = Palette.border
    }

    fun setLabel(text: String) {
        label.text = text.uppercase()
    }

    override fun onDraw(canvas: Canvas) {
        val top = label.bottom + gap.toFloat()
        val h = stroke / 2
        rect.set(h, top + h, width - h, height - h)
        fillPaint.color = Palette.surface
        canvas.drawRoundRect(rect, radius, radius, fillPaint)
        linePaint.color = tone
        linePaint.strokeWidth = if (tone == Palette.border) stroke else stroke * 2
        canvas.drawRoundRect(rect, radius, radius, linePaint)
        super.onDraw(canvas)
    }

    /** Removes everything but the label. */
    fun clear() {
        while (childCount > 1) removeViewAt(1)
    }
}

// ---------- text ----------

internal fun ViewGroup.line(
    text: CharSequence = "",
    color: Int = Palette.fg,
    size: Float = 15f,
    bold: Boolean = false,
    topDp: Int = 0,
): TextView = TextView(context).apply {
    this.text = text
    setTextColor(color)
    textSize = size
    typeface = if (bold) Palette.sansBold else Palette.sans
    setLineSpacing(0f, 1.25f)
    setTextIsSelectable(false)
}.also {
    val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
    lp.topMargin = context.dp(topDp)
    addView(it, lp)
}

/** Exact input (commands, diffs): monospace on a quiet fill, shown in full, wrapped, selectable. */
internal fun ViewGroup.code(text: CharSequence, topDp: Int = 8): TextView = TextView(context).apply {
    this.text = text
    setTextColor(Palette.fg)
    textSize = 12.5f
    typeface = Palette.mono
    setLineSpacing(0f, 1.25f)
    background = rounded(Palette.hl, context.dp(8).toFloat())
    setPadding(context.dp(12), context.dp(10), context.dp(12), context.dp(10))
    setTextIsSelectable(true)
}.also {
    val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
    lp.topMargin = context.dp(topDp)
    addView(it, lp)
}

/** Label / value rows, the label column sized to its longest label. */
internal class Kv(ctx: Context) : TableLayout(ctx) {
    init {
        isShrinkAllColumns = false
        setColumnShrinkable(1, true)
        setColumnStretchable(1, true)
    }

    fun row(label: String, value: CharSequence, color: Int = Palette.fg): TextView {
        val r = TableRow(context)
        r.addView(TextView(context).apply {
            text = label
            setTextColor(Palette.dim)
            textSize = 14f
            typeface = Palette.sans
            setPadding(0, context.dp(4), context.dp(16), context.dp(4))
        })
        val v = TextView(context).apply {
            text = value
            setTextColor(color)
            textSize = 14f
            typeface = Palette.sans
            setPadding(0, context.dp(4), 0, context.dp(4))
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
 * Text that redraws itself on a timer while it's on screen: progress dots, call timers,
 * countdowns. Stops when detached, and when animations are off it draws once per second at
 * most (a countdown still has to count).
 */
internal class Ticking(ctx: Context, private val periodMs: Long, private val render: (tick: Long) -> CharSequence) : TextView(ctx) {
    private val started = SystemClock.elapsedRealtime()
    private val step = Runnable { tick() }

    init {
        typeface = Palette.sans
        textSize = 15f
        setTextColor(Palette.fg)
        setLineSpacing(0f, 1.25f)
    }

    private fun tick() {
        val elapsed = SystemClock.elapsedRealtime() - started
        text = render(elapsed / periodMs)
        val next = if (Motion.on()) periodMs else max(periodMs, 1000L)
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

/** Three dots filling in turn while something works (a still "…" when animations are off). */
internal fun spinner(tick: Long): String = if (Motion.on()) arrayOf("·  ", "·· ", "···")[(tick % 3).toInt()] else "…"

// ---------- buttons ----------

internal enum class Look { PLAIN, PRIMARY, SOLID, DANGER, OK_SOLID, ERR_SOLID }

/**
 * A pill button (`.btn`). No ripple: a press darkens the face and scales to 0.97 in 120 ms
 * with a strong ease-out, and lets go in 160 ms, so it answers the finger at once.
 */
internal class PillButton(ctx: Context, label: String, look: Look) : TextView(ctx) {
    private var wasPressed = false

    init {
        text = label.replaceFirstChar { it.uppercase() }
        textSize = 16f
        gravity = Gravity.CENTER
        minHeight = ctx.dp(52)
        setPadding(ctx.dp(20), ctx.dp(10), ctx.dp(20), ctx.dp(10))
        isClickable = true
        isFocusable = true
        setLook(look)
    }

    fun setLook(look: Look) {
        val (fill, ink) = when (look) {
            Look.PLAIN -> Palette.fill to Palette.fg
            Look.PRIMARY, Look.SOLID -> Palette.accent to Palette.onAccent
            Look.DANGER -> Palette.fill to Palette.err
            Look.OK_SOLID -> Palette.ok to Palette.on(Palette.ok)
            Look.ERR_SOLID -> Palette.err to Palette.on(Palette.err)
        }
        val pill = context.dp(26).toFloat()
        val pressed = blend(fill, Palette.fg, 0.12f)
        background = StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_pressed), rounded(pressed, pill))
            addState(intArrayOf(), rounded(fill, pill))
        }
        setTextColor(ink)
        typeface = Palette.sansBold
    }

    override fun setEnabled(enabled: Boolean) {
        super.setEnabled(enabled)
        alpha = if (enabled) 1f else 0.4f
    }

    override fun drawableStateChanged() {
        super.drawableStateChanged()
        val p = isPressed
        if (p == wasPressed) return
        wasPressed = p
        if (!Motion.on()) return
        animate().cancel()
        animate()
            .scaleX(if (p) 0.97f else 1f)
            .scaleY(if (p) 0.97f else 1f)
            .setDuration(if (p) 120 else 160)
            .setInterpolator(Motion.easeOut)
            .start()
    }

    override fun getAccessibilityClassName(): CharSequence = Button::class.java.name
}

internal fun ViewGroup.button(label: String, look: Look = Look.PLAIN, topDp: Int = 10, onClick: () -> Unit): PillButton =
    PillButton(context, label, look).apply { setOnClickListener { onClick() } }.also {
        val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        lp.topMargin = context.dp(topDp)
        addView(it, lp)
    }

/** Two buttons side by side, e.g. [Cancel] [It matches]. */
internal fun ViewGroup.buttonRow(topDp: Int = 12): LinearLayout = LinearLayout(context).apply {
    orientation = LinearLayout.HORIZONTAL
}.also {
    val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
    lp.topMargin = context.dp(topDp)
    addView(it, lp)
}

internal fun LinearLayout.half(label: String, look: Look, onClick: () -> Unit): PillButton =
    PillButton(context, label, look).apply { setOnClickListener { onClick() } }.also {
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

/** Fades and lifts a block in once (state changes on the scan screen); not for repeated updates. */
internal fun View.enter() {
    if (!Motion.on()) return
    alpha = 0f
    translationY = context.dp(8).toFloat()
    animate().alpha(1f).translationY(0f).setDuration(220).setInterpolator(Motion.easeOut).start()
}

// ---------- controls ----------

/**
 * A pill switch (`.switch`): 51×31dp drawn, a 48dp touch target. The thumb slides with the
 * strong ease-out; with animations off it jumps.
 */
internal class Switch(ctx: Context, on: Boolean, private val label: String, private val onChange: (Boolean) -> Unit) : View(ctx) {
    var checked = on
        private set
    private var pos = if (on) 1f else 0f
    private var anim: ValueAnimator? = null
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val ring = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    private val trackW = ctx.dp(51).toFloat()
    private val trackH = ctx.dp(31).toFloat()
    private val r = RectF()

    init {
        isClickable = true
        isFocusable = true
        minimumWidth = ctx.dp(51)
        minimumHeight = ctx.dp(48)
        contentDescription = label
        setOnClickListener { set(!checked, fromUser = true) }
    }

    fun set(on: Boolean, fromUser: Boolean = false) {
        if (on == checked) return
        checked = on
        anim?.cancel()
        val target = if (on) 1f else 0f
        if (!Motion.on() || !isAttachedToWindow) {
            pos = target
            invalidate()
        } else {
            anim = ValueAnimator.ofFloat(pos, target).apply {
                duration = 200
                interpolator = Motion.easeOut
                addUpdateListener { pos = it.animatedValue as Float; invalidate() }
                start()
            }
        }
        sendAccessibilityEvent(android.view.accessibility.AccessibilityEvent.TYPE_VIEW_CLICKED)
        if (fromUser) onChange(on)
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        setMeasuredDimension(
            resolveSize(max(minimumWidth, trackW.roundToInt()), widthMeasureSpec),
            resolveSize(minimumHeight, heightMeasureSpec),
        )
    }

    override fun onDraw(canvas: Canvas) {
        val left = width - trackW
        val top = (height - trackH) / 2
        r.set(left, top, left + trackW, top + trackH)
        paint.color = blend(Palette.fill, Palette.accent, pos)
        canvas.drawRoundRect(r, trackH / 2, trackH / 2, paint)
        if (Palette.light && pos < 1f) {
            // On light themes the off track and white thumb nearly match the surface: outline it.
            val w = context.dp(1).toFloat()
            ring.color = Palette.dim
            ring.alpha = ((1f - pos) * 255).roundToInt()
            ring.strokeWidth = w
            r.inset(w / 2, w / 2)
            canvas.drawRoundRect(r, trackH / 2 - w / 2, trackH / 2 - w / 2, ring)
        }
        val inset = context.dp(2).toFloat()
        val d = trackH - inset * 2
        val cx = left + inset + d / 2 + (trackW - inset * 2 - d) * pos
        paint.color = blend(0xFFFFFFFF.toInt(), Palette.onAccent, pos)
        canvas.drawCircle(cx, top + trackH / 2, d / 2, paint)
    }

    override fun getAccessibilityClassName(): CharSequence = android.widget.Switch::class.java.name

    override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(info)
        info.isCheckable = true
        info.isChecked = checked
    }
}

/** A small status dot (`.dot`): "ok", "run" (pulses), "wait", "err" or "idle". */
internal class StatusDot(ctx: Context, state: String) : View(ctx) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private var pulse: ValueAnimator? = null
    var state: String = state
        set(v) {
            field = v
            updatePulse()
            invalidate()
        }

    init {
        minimumWidth = ctx.dp(8)
        minimumHeight = ctx.dp(8)
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
    }

    private fun colour() = when (state) {
        "ok" -> Palette.ok
        "run" -> Palette.accent
        "wait" -> Palette.warn
        "err" -> Palette.err
        else -> blend(Palette.bg, Palette.fg, 0.25f)
    }

    private fun updatePulse() {
        pulse?.cancel()
        pulse = null
        alpha = 1f
        if (state == "run" && Motion.on() && isAttachedToWindow) {
            pulse = ValueAnimator.ofFloat(1f, 0.35f).apply {
                duration = 600
                repeatMode = ValueAnimator.REVERSE
                repeatCount = ValueAnimator.INFINITE
                addUpdateListener { alpha = it.animatedValue as Float }
                start()
            }
        }
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        updatePulse()
    }

    override fun onDetachedFromWindow() {
        pulse?.cancel()
        super.onDetachedFromWindow()
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        setMeasuredDimension(resolveSize(minimumWidth, widthMeasureSpec), resolveSize(minimumHeight, heightMeasureSpec))
    }

    override fun onDraw(canvas: Canvas) {
        paint.color = colour()
        val d = min(width, height) / 2f
        canvas.drawCircle(width / 2f, height / 2f, d, paint)
    }
}

/** A thin bar, or ten dots with [dots] (`.meter`, `.dots`). Any value above zero shows. */
internal class Meter(ctx: Context, pct: Int, private val dots: Boolean = false, private val tone: Int? = null) : View(ctx) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    var pct: Int = pct
        set(v) {
            field = v.coerceIn(0, 100)
            invalidate()
        }

    init {
        minimumHeight = ctx.dp(if (dots) 6 else 4)
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_YES
        contentDescription = "$pct%"
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val w = if (dots) context.dp(10 * 6 + 9 * 3) else MeasureSpec.getSize(widthMeasureSpec)
        setMeasuredDimension(resolveSize(w, widthMeasureSpec), resolveSize(minimumHeight, heightMeasureSpec))
    }

    override fun onDraw(canvas: Canvas) {
        val on = tone ?: Palette.accent
        val off = Palette.fill
        if (dots) {
            val n = if (pct > 0) max(1, (pct / 10f).roundToInt()) else 0
            val d = context.dp(6).toFloat()
            val step = d + context.dp(3)
            for (i in 0 until 10) {
                paint.color = if (i < n) on else off
                canvas.drawCircle(d / 2 + i * step, height / 2f, d / 2, paint)
            }
        } else {
            val h = height.toFloat()
            paint.color = off
            canvas.drawRoundRect(0f, 0f, width.toFloat(), h, h / 2, h / 2, paint)
            if (pct > 0) {
                paint.color = on
                val w = max(h, width * pct / 100f)
                canvas.drawRoundRect(0f, 0f, w, h, h / 2, h / 2, paint)
            }
        }
    }
}

/**
 * One row of a grouped list (`.li`): an optional lead (a dot), a label with an optional dim
 * detail line, and an optional trailing control that never shrinks. Long text ellipsises.
 */
internal fun ViewGroup.listRow(
    label: CharSequence,
    detail: CharSequence? = null,
    lead: View? = null,
    trailing: View? = null,
    topDp: Int = 0,
    onClick: (() -> Unit)? = null,
): LinearLayout = LinearLayout(context).apply {
    orientation = LinearLayout.HORIZONTAL
    gravity = Gravity.CENTER_VERTICAL
    minimumHeight = context.dp(52)
    setPadding(0, context.dp(8), 0, context.dp(8))
    if (lead != null) addView(lead, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { rightMargin = context.dp(12) })
    val text = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }
    text.addView(TextView(context).apply {
        this.text = label
        textSize = 15f
        typeface = Palette.sans
        setTextColor(Palette.fg)
        maxLines = 2
        ellipsize = TextUtils.TruncateAt.END
    })
    if (!detail.isNullOrEmpty()) text.addView(TextView(context).apply {
        this.text = detail
        textSize = 13f
        typeface = Palette.sans
        setTextColor(Palette.dim)
        maxLines = 2
        ellipsize = TextUtils.TruncateAt.END
    })
    addView(text, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
    if (trailing != null) addView(trailing, LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { leftMargin = context.dp(12) })
    if (onClick != null) {
        isClickable = true
        isFocusable = true
        background = StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_pressed), rounded(Palette.hl, context.dp(8).toFloat()))
            addState(intArrayOf(), rounded(android.graphics.Color.TRANSPARENT, 0f))
        }
        setOnClickListener { onClick() }
    }
}.also {
    val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
    lp.topMargin = context.dp(topDp)
    addView(it, lp)
}

/** What you said, as a bubble on the right (`.bubble` in the desktop transcript). Selectable. */
internal fun ViewGroup.bubble(text: CharSequence, topDp: Int = 12): TextView = TextView(context).apply {
    this.text = text
    textSize = 15f
    typeface = Palette.sans
    setTextColor(Palette.fg)
    setLineSpacing(0f, 1.2f)
    background = rounded(Palette.fill, context.dp(18).toFloat())
    setPadding(context.dp(14), context.dp(9), context.dp(14), context.dp(9))
    maxWidth = (resources.displayMetrics.widthPixels * 0.78f).roundToInt()
    textDirection = View.TEXT_DIRECTION_FIRST_STRONG
    setTextIsSelectable(true)
}.also {
    val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT)
    lp.gravity = Gravity.END
    lp.topMargin = context.dp(topDp)
    addView(it, lp)
}

/** A status dot and a sentence, like "Connected" with a green dot (`.status-line`). Returns the text. */
internal fun ViewGroup.statusLine(text: CharSequence, state: String, color: Int = Palette.fg, size: Float = 15f, topDp: Int = 0): TextView {
    val wrap = LinearLayout(context).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
    }
    wrap.addView(StatusDot(context, state), LinearLayout.LayoutParams(context.dp(8), context.dp(8)).apply { rightMargin = context.dp(10) })
    val t = TextView(context).apply {
        this.text = text
        textSize = size
        typeface = Palette.sans
        setTextColor(color)
    }
    wrap.addView(t, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
    val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
    lp.topMargin = context.dp(topDp)
    addView(wrap, lp)
    return t
}

// ---------- input ----------

/** A text field on a quiet fill with 12dp corners, like the desktop's prompt. [minLines] grows it for prompts. */
internal fun ViewGroup.input(hint: String, minLines: Int = 1, topDp: Int = 10): android.widget.EditText =
    android.widget.EditText(context).apply {
        // A stable id (from the hint) lets Android keep a half-typed draft when a theme change
        // rebuilds the screen.
        id = (("input:" + hint).hashCode() and 0x00FFFFFF) or 1
        this.hint = hint
        setHintTextColor(Palette.dim)
        setTextColor(Palette.fg)
        textSize = 15f
        typeface = Palette.sans
        setMinLines(minLines)
        maxLines = 8
        gravity = Gravity.TOP or Gravity.START
        inputType = android.text.InputType.TYPE_CLASS_TEXT or
            android.text.InputType.TYPE_TEXT_FLAG_MULTI_LINE or
            android.text.InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
        setPadding(context.dp(14), context.dp(12), context.dp(14), context.dp(12))
        background = rounded(Palette.fill, context.dp(12).toFloat())
    }.also {
        val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
        lp.topMargin = context.dp(topDp)
        addView(it, lp)
    }

/** A row you tap: the whole width, a rounded highlight on touch, like a list row on the desktop. */
internal fun ViewGroup.row(topDp: Int = 0, onClick: () -> Unit): LinearLayout = LinearLayout(context).apply {
    orientation = LinearLayout.VERTICAL
    setPadding(context.dp(8), context.dp(10), context.dp(8), context.dp(10))
    isClickable = true
    isFocusable = true
    background = StateListDrawable().apply {
        addState(intArrayOf(android.R.attr.state_pressed), rounded(Palette.hl, context.dp(8).toFloat()))
        addState(intArrayOf(), rounded(android.graphics.Color.TRANSPARENT, 0f))
    }
    setOnClickListener { onClick() }
}.also {
    val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
    lp.topMargin = context.dp(topDp)
    addView(it, lp)
}

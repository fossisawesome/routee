package routee.phone

import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.view.View
import android.widget.EditText
import android.widget.LinearLayout
import androidx.activity.ComponentActivity
import uniffi.routee_phone.EntryInfo
import uniffi.routee_phone.PendingInfo

/*
 * Remote control outside calls (docs/phone.md, "Remote control"): the sessions list, one
 * session's transcript with a prompt box, approvals answered with a tap, and a text chat with
 * the assistant. routee checks every rule itself (unlocked to send or approve, known sessions,
 * folders and modes, a flagged approval only after its details were shown); these screens just
 * keep their buttons honest about it.
 */

/** routee's modes, in the order the mode button steps through them. */
internal val MODES = listOf("default", "plan", "accept-edits", "auto")

private fun modeNote(mode: String) = when (mode) {
    "default" -> "asks before every change"
    "plan" -> "reads and plans, changes nothing"
    "accept-edits" -> "edits in the project, asks for commands"
    else -> "decides itself, asks only for risky steps"
}

/** One approval: what it does, its exact input, and deny / approve once. */
internal fun approvalCard(parent: LinearLayout, p: PendingInfo) {
    val ctx = parent.context
    val box = Box(ctx, "approval · ${p.sessionTitle}")
    box.tone = Palette.accent
    parent.addBlock(box)
    box.line(spans { add(p.toolName, Palette.accent); add("  ${p.summary}", Palette.fg) }, size = 13f)
    val flagged = p.flags.isNotEmpty()
    val seen = p.requestId in Phone.pendingSeen
    if (flagged) {
        box.line(spans { add("! look first: ", Palette.warn); add(p.flags.joinToString(", "), Palette.warn) }, size = 13f, topDp = 6)
    }
    if (!flagged || seen) {
        box.code(p.detail)
    } else {
        box.button("show the details", Look.PRIMARY, topDp = 10) { Phone.lookedAt(p.requestId) }
    }
    val unlocked = Phone.isUnlocked()
    val row = box.buttonRow(topDp = 12)
    row.half("deny", Look.DANGER) { Phone.decide(p.requestId, false) }
    row.half("approve once", Look.OK_SOLID) {
        row.confirmTap()
        Phone.decide(p.requestId, true)
    }.isEnabled = unlocked && (!flagged || seen)
    if (!unlocked) box.line("Unlock the phone to approve.", Palette.dim, size = 12f, topDp = 6)
}

/** What routee said about the latest request, for the status bar. */
internal fun doneLine(): CharSequence? = Phone.lastDone?.let { d ->
    spans { add(if (d.ok) "✓ " else "✗ ", if (d.ok) Palette.ok else Palette.err); add(d.message, if (d.ok) Palette.fg else Palette.err) }
}

// ---------- sessions ----------

/** Every session, approvals waiting, and new sessions in the folders routee offers. */
class SessionsActivity : ComponentActivity() {
    private lateinit var screen: Screen
    private val refresh = { render() }
    private var shownFor: List<Any?>? = null
    private var picking = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        screen = Screen(this, "sessions")
        screen.actions.visibility = View.VISIBLE
        screen.actions.button("chat with the assistant", Look.PRIMARY, topDp = 12) {
            startActivity(Intent(this, ChatActivity::class.java))
        }
    }

    override fun onStart() {
        super.onStart()
        Phone.watch(refresh)
        Phone.subscribe(true)
        Phone.opened = { id -> SessionActivity.open(this, id) }
        render(force = true)
    }

    override fun onResume() {
        super.onResume()
        Phone.reportLock()
    }

    override fun onStop() {
        Phone.unwatch(refresh)
        Phone.subscribe(false)
        Phone.opened = null
        super.onStop()
    }

    private fun render(force: Boolean = false) {
        val key = listOf(Phone.sessions, Phone.folders, Phone.pending, Phone.pendingSeen.toList(), Phone.lastDone, Phone.link != null, picking)
        if (!force && key == shownFor) return
        shownFor = key
        screen.body.removeAllViews()
        val busy = Phone.sessions.count { it.busy }
        screen.titleRight.text = if (busy > 0) "$busy running" else ""
        screen.titleRight.setTextColor(Palette.accent)

        if (Phone.link == null) {
            screen.box("offline").line("routee isn't connected. The lists come back when it is.", Palette.dim, size = 13f)
        }
        Phone.pending.forEach { approvalCard(screen.body, it) }

        val list = screen.box("sessions")
        if (Phone.sessions.isEmpty()) list.line("No sessions yet.", Palette.dim, size = 13f)
        Phone.sessions.forEach { s ->
            list.row {
                SessionActivity.open(this, s.id)
            }.apply {
                line(spans {
                    add(if (s.busy) "● " else "  ", Palette.accent)
                    add(s.title.ifBlank { "session" }, Palette.fg)
                })
                line(spans {
                    add("  ${if (s.job) "assistant jobs" else s.folder}", Palette.dim)
                    if (!s.trusted) add(" · read-only", Palette.warn)
                    if (s.busy) add(" · running", Palette.accent)
                }, size = 12f)
            }
        }

        val fresh = screen.box("new session")
        if (!picking) {
            fresh.button("new session", Look.PLAIN, topDp = 0) {
                picking = true
                render()
            }
        } else {
            fresh.line("Pick a folder. New folders are added at the PC.", Palette.dim, size = 13f)
            Phone.folders.forEach { f ->
                fresh.row(topDp = 4) {
                    picking = false
                    Phone.newSession(f)
                    render()
                }.line(spans { add("> ", Palette.accent); add(f, Palette.fg) }, size = 13f)
            }
            fresh.button("cancel", Look.PLAIN) {
                picking = false
                render()
            }
        }
        screen.status.text = doneLine() ?: "${Phone.sessions.size} sessions · ${Phone.pending.size} approvals"
    }
}

// ---------- one session ----------

/** A session's transcript as it runs, its approvals, and a prompt box with mode and stop. */
class SessionActivity : ComponentActivity() {
    private lateinit var screen: Screen
    private lateinit var prompt: EditText
    private lateinit var modeButton: TuiButton
    private lateinit var stopButton: TuiButton
    private lateinit var sendButton: TuiButton
    private val refresh = { render() }
    private var shownFor: List<Any?>? = null
    private var sessionId = ""
    private var mode = "default"

    companion object {
        private const val EXTRA_SESSION = "session"

        fun open(ctx: Context, id: String) {
            ctx.startActivity(Intent(ctx, SessionActivity::class.java).putExtra(EXTRA_SESSION, id))
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        sessionId = intent.getStringExtra(EXTRA_SESSION) ?: ""
        mode = savedInstanceState?.getString("mode") ?: "default"
        screen = Screen(this, "session")
        // Built once, so typing survives every update of the transcript above.
        screen.actions.visibility = View.VISIBLE
        prompt = screen.actions.input("what should it do?", minLines = 2, topDp = 12)
        modeButton = screen.actions.button("", Look.PLAIN, topDp = 8) {
            mode = MODES[(MODES.indexOf(mode) + 1) % MODES.size]
            showMode()
        }
        val row = screen.actions.buttonRow(topDp = 8)
        stopButton = row.half("stop", Look.DANGER) { Phone.stopTurn(sessionId) }
        sendButton = row.half("send", Look.SOLID) {
            val text = prompt.text.toString().trim()
            if (text.isEmpty()) return@half
            row.confirmTap()
            Phone.sendPrompt(sessionId, text, mode)
            prompt.setText("")
        }
        showMode()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString("mode", mode)
    }

    private fun showMode() {
        modeButton.text = "mode: $mode · ${modeNote(mode)}"
        modeButton.textSize = 13f
    }

    override fun onStart() {
        super.onStart()
        Phone.watch(refresh)
        Phone.subscribe(true)
        Phone.watchSession(sessionId)
        render(force = true)
    }

    override fun onResume() {
        super.onResume()
        Phone.reportLock()
    }

    override fun onStop() {
        Phone.unwatch(refresh)
        Phone.watchSession(null)
        Phone.subscribe(false)
        super.onStop()
    }

    private fun render(force: Boolean = false) {
        val s = Phone.sessions.firstOrNull { it.id == sessionId }
        val mine = Phone.pending.filter { it.sessionId == sessionId }
        val key = listOf(s, mine, Phone.pendingSeen.toList(), Phone.transcript.size, Phone.transcript.lastOrNull(), Phone.lastDone, Phone.link != null)
        if (!force && key == shownFor) return
        val grew = shownFor != null && Phone.transcript.size != (shownFor?.get(3) as? Int)
        shownFor = key
        screen.body.removeAllViews()
        screen.titleRight.text = when {
            s == null -> ""
            s.busy -> "running"
            else -> "idle"
        }
        screen.titleRight.setTextColor(if (s?.busy == true) Palette.accent else Palette.dim)

        val head = screen.box(s?.title?.ifBlank { "session" } ?: "session")
        if (s != null) {
            val kv = head.kv()
            kv.row("folder", if (s.job) "assistant jobs · ${s.folder}" else s.folder)
            if (!s.trusted) kv.row("trust", "not trusted: runs read-only in plan mode", Palette.warn)
        } else {
            head.line(if (Phone.link == null) "routee isn't connected." else "Loading…", Palette.dim, size = 13f)
        }
        mine.forEach { approvalCard(screen.body, it) }

        val log = screen.box("transcript")
        if (Phone.transcript.isEmpty()) log.line("Nothing here yet.", Palette.dim, size = 13f)
        Phone.transcript.forEach { entry(log, it) }
        if (s?.busy == true) log.ticking(100, topDp = 6) { t -> spans { add(spinner(t) + " working", Palette.accent) } }

        val busy = s?.busy == true
        stopButton.isEnabled = busy
        sendButton.isEnabled = s != null && !busy && Phone.link != null
        screen.status.text = doneLine() ?: (s?.let { "${it.folder} · ${if (it.busy) "running" else "idle"}" } ?: "")
        if (force || grew) screen.scroll.post { screen.scroll.scrollTo(0, screen.body.height) }
    }

    private fun entry(box: Box, e: EntryInfo) {
        when (e.kind) {
            "you" -> box.line(spans { add("> ", Palette.accent); add(e.text, Palette.accent) }, size = 13f, topDp = 10)
            "reply" -> box.line(e.text, Palette.fg, size = 13f, topDp = 6)
            "tool" -> box.line(spans { add("· ", Palette.dim); add(e.text, Palette.dim) }, size = 12f, topDp = 4)
            "result" -> if (e.error) box.line(e.text.lines().take(6).joinToString("\n"), Palette.err, size = 12f, topDp = 2)
            "notice" -> box.line(e.text, if (e.error) Palette.err else Palette.dim, size = 12f, topDp = 4)
            "done" -> box.line("— done —", Palette.dim, size = 12f, topDp = 6)
            else -> {}
        }
    }
}

// ---------- chat ----------

/** Typing to the same assistant as on a call. A job or prompt it writes is read back first. */
class ChatActivity : ComponentActivity() {
    private lateinit var screen: Screen
    private lateinit var input: EditText
    private val refresh = { render() }
    private var shownCount = -1

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        screen = Screen(this, "assistant")
        screen.actions.visibility = View.VISIBLE
        input = screen.actions.input("message routee", minLines = 1, topDp = 12)
        screen.actions.button("send", Look.SOLID, topDp = 8) {
            val text = input.text.toString().trim()
            if (text.isEmpty()) return@button
            Phone.sendChat(text)
            input.setText("")
        }
    }

    override fun onStart() {
        super.onStart()
        Phone.watch(refresh)
        // A job or prompt sent from here may ask for approval: show those here too.
        Phone.subscribe(true)
        render(force = true)
    }

    override fun onResume() {
        super.onResume()
        Phone.reportLock()
    }

    override fun onStop() {
        Phone.unwatch(refresh)
        Phone.subscribe(false)
        super.onStop()
    }

    private var shownFor: List<Any?>? = null

    private fun render(force: Boolean = false) {
        val key = listOf(Phone.chat.size, Phone.pending, Phone.pendingSeen.toList(), Phone.link != null)
        if (!force && key == shownFor) return
        val grew = Phone.chat.size != shownCount
        shownFor = key
        shownCount = Phone.chat.size
        screen.body.removeAllViews()
        Phone.pending.forEach { approvalCard(screen.body, it) }
        val box = screen.box("chat")
        if (Phone.chat.isEmpty()) {
            box.line("Ask a question, start work in a session, or give routee a job to run on the PC.", Palette.dim, size = 13f)
        }
        Phone.chat.forEachIndexed { i, (you, text) ->
            if (you) {
                box.line(spans { add("> ", Palette.accent); add(text, Palette.accent) }, size = 13f, topDp = if (i == 0) 0 else 10)
            } else {
                box.line(text, Palette.fg, size = 13f, topDp = 4)
            }
        }
        screen.status.text = doneLine() ?: if (Phone.link != null) "● connected" else "○ routee isn't connected"
        if (force || grew) screen.scroll.post { screen.scroll.scrollTo(0, screen.body.height) }
    }
}

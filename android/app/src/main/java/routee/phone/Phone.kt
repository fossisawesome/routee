package routee.phone

import android.app.KeyguardManager
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.util.Base64
import android.util.Log
import uniffi.routee_phone.EntryInfo
import uniffi.routee_phone.Link
import uniffi.routee_phone.LinkListener
import uniffi.routee_phone.Message
import uniffi.routee_phone.ModelInfo
import uniffi.routee_phone.PendingInfo
import uniffi.routee_phone.QuestionItemInfo
import uniffi.routee_phone.ReplyInfo
import uniffi.routee_phone.TokenSourceInfo
import uniffi.routee_phone.UsageTabInfo
import uniffi.routee_phone.SessionInfo
import routee.phone.logic.dropsWhenRemoved
import routee.phone.logic.newlyReturned
import routee.phone.logic.parts
import routee.phone.logic.reasks
import routee.phone.logic.withVote
import routee.phone.logic.ARTIFACT_MAX_PARTS
import routee.phone.logic.ArtifactParts
import routee.phone.logic.artifactTrouble
import routee.phone.logic.refusal
import uniffi.routee_phone.visibleText
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArraySet
import java.util.concurrent.Executors
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

/** A tool step on screen. [id] is its call's, [title] its line in the chat. */
data class OpenStep(val n: ULong, val id: String, val title: String, val detail: Message.StepDetail?)

/** The folder's changes being looked at; [result] is null until routee answers. */
data class ChangesView(val sessionId: String, val result: Message.ChangesResult?)

/** The pages and documents of a chat being looked at: the list, and the one opened from it. */
data class ArtifactsView(val sessionId: String, val list: Message.ArtifactList?, val open: OpenArtifact?)

/** An artifact on screen. [text] is null while it arrives; [trouble] says why it can't be shown. */
data class OpenArtifact(val name: String, val kind: String, val trusted: Boolean, val trouble: String?, val text: String?)

enum class FileState { READING, SENDING, READY, FAILED }

/**
 * A file for a prompt, in the box of the chat [chat] ("" is the new chat). [id] is routee's name
 * for it once there; [sent] bytes of [size] have gone.
 */
data class Attachment(
    val key: Long,
    val chat: String,
    val name: String,
    val size: Long,
    val sent: Long,
    val state: FileState,
    val id: String?,
    val error: String?,
)

/**
 * The app's one piece of state: the link to routee.
 *
 * Messages from routee arrive on the link's threads and are handled on the main thread. This
 * class is also where the rules routee relies on are kept on the phone's side:
 * - [Message.LockState] is sent on connect and on every lock change, and says locked whenever
 *   the phone can't tell.
 * - [Message.Seen] is only sent from the "I've looked" button, and only while unlocked.
 * - Remote control (sessions, prompts, approval taps) re-sends the lock state
 *   before every request, so routee judges it on how the phone is now. routee checks every
 *   rule itself; the app's checks only keep buttons honest.
 */
object Phone : LinkListener {
    private const val TAG = "routee"
    /** What this app understands, so routee sends it. 4: agents' questions. */
    private val APP_FEATURES = 4u
    private const val TRANSCRIPT_KEPT = 2000
    private val main = Handler(Looper.getMainLooper())
    private lateinit var app: Context

    // ----- state the screens read (main thread only) -----
    @Volatile var link: Link? = null
        private set
    var status: String = "not connected"
        private set

    // ----- remote control (main thread only) -----
    var sessions: List<SessionInfo> = emptyList()
        private set
    var folders: List<String> = emptyList()
        private set
    /** routee has sent its chats since the app started. */
    var listed = false
        private set
    var pending: List<PendingInfo> = emptyList()
        private set
    /** Questions agents wait on, oldest first. routee sends them again whenever the app
     *  subscribes, so one asked while the phone was away arrives when it's back. */
    var questions: List<QuestionItemInfo> = emptyList()
        private set
    /** The question the sheet shows, and those it has popped up for by itself. */
    var questionOpen: String? = null
        private set
    val questionsShown = HashSet<String>()
    /** Flagged approvals whose details were shown while unlocked ([lookedAt]). */
    val pendingSeen = HashSet<String>()
    /** The models routee offers. [pcNew] says this routee knows model choice, rename and delete. */
    var models: List<ModelInfo> = emptyList()
        private set
    var pcNew = false
        private set
    /** The session whose transcript is shown, and its entries. */
    var watching: String? = null
        private set
    val transcript = ArrayList<EntryInfo>()
    /** What routee understands of this app's messages; 0 for a routee too old to say. */
    var pc = 0
        private set
    /** The slash commands routee offers. */
    var commands: List<String> = emptyList()
        private set
    /** The usage rings routee sends: the 5h and weekly windows, or the day's spend. */
    var usage: List<UsageTabInfo> = emptyList()
        private set
    /** Output tokens per day for each account or API, for the token graph. */
    var tokens: List<TokenSourceInfo> = emptyList()
        private set
    /** The prompts waiting behind the open chat's running turn. */
    var queue: List<String> = emptyList()
        private set
    /** Prompts that came off the queue unrun and aren't in the box yet. */
    var returned: List<String> = emptyList()
        private set
    private var returnedSeen: List<String> = emptyList()
    /** What a search found, and the words it was for. */
    var found: List<String> = emptyList()
        private set
    var foundFor = ""
        private set
    private var searchReq = 0UL
    /** The tool step being looked at; [OpenStep.detail] is null until routee sends it. */
    var step: OpenStep? = null
        private set
    /** The entries of the watched chat that a rewind can put the files back to as well. */
    var checkpoints: Set<ULong> = emptySet()
        private set
    /** What changed in the watched chat's folder, while it's on screen. */
    var changes: ChangesView? = null
        private set
    private var changesReq = 0UL
    /** What routee says the draft in the box would be routed as ("Estimate: Opus · high"); null when it hasn't said. */
    var routeEstimate: String? = null
        private set
    private var estimateReq = 0UL
    /** Route votes routee has taken: route id to "higher" or "lower". */
    var voted: Map<String, String> = emptyMap()
        private set
    private val voteReqs = ConcurrentHashMap<ULong, Pair<String, String>>()
    /** The watched chat's pages and documents, while their sheet is on screen. */
    var artifacts: ArtifactsView? = null
        private set
    private var artifactsReq = 0UL
    private var artifactReq = 0UL
    private var arriving: ArtifactParts? = null
    /** Files waiting for a prompt. Changed on the main thread only. */
    @Volatile var attachments: List<Attachment> = emptyList()
        private set
    private var nextKey = 1L
    /** The requests that were for an upload, whose answers aren't for the screens. */
    private val uploadReqs = HashSet<ULong>()
    private val replies = ConcurrentHashMap<ULong, LinkedBlockingQueue<Message>>()
    private val uploader = Executors.newSingleThreadExecutor()
    /** There's nothing before the first entry held. */
    var atStart = false
        private set
    private var loadingOlder = false
    /** The end of the reply still being written there; empty when none. */
    var live = ""
        private set
    /** Gets [Message.Notify] and [Message.Clear], for the notifications. */
    var notice: ((Message) -> Unit)? = null
    /** routee's answer to the latest request, for the screen that made it. */
    var lastDone: Message.Done? = null
        private set
    /** Screens showing remote state; routee pushes changes while there is one. */
    private var subscribers = 0
    private var nextReq = 1UL

    private val watchers = CopyOnWriteArraySet<() -> Unit>()
    fun init(context: Context) {
        app = context.applicationContext
    }

    /** Screens call this to be told when anything changes. */
    fun watch(w: () -> Unit) = watchers.add(w)
    fun unwatch(w: () -> Unit) = watchers.remove(w)
    private fun changed() = main.post { watchers.forEach { it() } }

    fun setStatus(s: String) {
        main.post {
            status = s
            changed()
        }
    }

    // ----- the link -----

    /** A new link is up (from [LinkService]). */
    fun attached(l: Link) {
        link = l
        setStatus("connected")
        reportLock()
        send(Message.Hello(APP_FEATURES))
        // A reconnect: ask for the lists and the open transcript again.
        main.post {
            if (subscribers > 0) send(Message.Subscribe(true))
            watching?.let { send(Message.Watch(it)) }
        }
    }

    /**
     * Ends the link from this side (forgetting the PC, or the service stopping). Main thread.
     * With no [reason] the status already says why (set where the service stopped itself).
     */
    fun disconnect(reason: String? = null) {
        val was = link
        was?.disconnect()
        link = null
        if (reason != null) status = reason else if (was != null) status = "not connected"
        changed()
    }

    private fun send(m: Message) {
        try {
            link?.send(m)
        } catch (e: Exception) {
            Log.w(TAG, "send failed: $e")
        }
    }

    /** Sends whether the phone is unlocked. Locked unless the keyguard says otherwise. */
    fun reportLock() {
        val km = app.getSystemService(KeyguardManager::class.java)
        val unlocked = km != null && !km.isDeviceLocked
        send(Message.LockState(unlocked))
        changed()
    }

    fun isUnlocked(): Boolean {
        val km = app.getSystemService(KeyguardManager::class.java)
        return km != null && !km.isDeviceLocked
    }

    override fun onMessage(message: Message) {
        main.post { handle(message) }
    }

    override fun onClosed(reason: String) {
        main.post {
            link = null
            status = "routee is offline ($reason)"
            // routee forgets what was looked at when the link ends: look again after reconnecting.
            pendingSeen.clear()
            pcNew = false
            live = ""
            loadingOlder = false
            // routee forgets what was uploaded when the link ends.
            attachments = emptyList()
            changed()
            LinkService.linkEnded()
        }
    }

    private fun handle(m: Message) {
        when (m) {
            is Message.Notify, is Message.Clear -> notice?.invoke(m)
            is Message.Catalog -> {
                models = m.models
                commands = m.commands
                pc = m.pc.toInt()
                pcNew = true
            }
            is Message.Sessions -> {
                sessions = m.items
                folders = m.folders
                listed = true
            }
            is Message.Pending -> {
                pending = m.items.map { it.copy(detail = visibleText(it.detail, "lookalike" in it.flags)) }
                pendingSeen.retainAll(pending.map { it.requestId }.toSet())
            }
            is Message.Questions -> {
                questions = m.items
                val ids = questions.map { it.requestId }.toSet()
                questionsShown.retainAll(ids)
                if (questionOpen?.let { it !in ids } == true) questionOpen = null
            }
            is Message.QuestionResolved -> {
                questions = questions.filter { it.requestId != m.requestId }
                if (questionOpen == m.requestId) questionOpen = null
            }
            is Message.Transcript -> if (m.sessionId == watching) {
                if (m.reset) {
                    // Entry numbers may mean other things now.
                    step = null
                    transcript.clear()
                    live = ""
                    atStart = false
                    loadingOlder = false
                }
                val last = transcript.lastOrNull()?.n
                transcript.addAll(m.entries.filter { last == null || it.n > last })
                // The open step got its result: ask again.
                step?.let { if (reasks(it.id, m.entries)) send(Message.Step(m.sessionId, it.n)) }
                while (transcript.size > TRANSCRIPT_KEPT) {
                    transcript.removeAt(0)
                    atStart = false
                }
            }
            is Message.Earlier -> if (m.sessionId == watching) {
                loadingOlder = false
                if (m.entries.isEmpty()) atStart = true
                val first = transcript.firstOrNull()?.n
                transcript.addAll(0, m.entries.filter { first == null || it.n < first })
            }
            is Message.Usage -> usage = m.tabs
            is Message.Tokens -> tokens = m.sources
            is Message.Queue -> if (m.sessionId == watching) {
                queue = m.items
                val back = newlyReturned(returnedSeen, m.returned)
                returnedSeen = m.returned
                if (back.isNotEmpty()) returned = returned + back
            }
            is Message.Found -> if (m.req == searchReq) found = m.ids
            is Message.Checkpoints -> if (m.sessionId == watching) checkpoints = m.entries.toSet()
            is Message.ChangesResult -> if (m.req == changesReq) changes = changes?.copy(result = m)
            is Message.ArtifactList -> if (m.req == artifactsReq) artifacts = artifacts?.copy(list = m)
            is Message.ArtifactHead -> if (m.req == artifactReq) onArtifactHead(m)
            is Message.ArtifactPart -> if (m.req == artifactReq) onArtifactPart(m)
            is Message.UploadReady -> replies[m.req]?.offer(m)
            is Message.StepDetail -> step?.takeIf { m.sessionId == watching && m.n == it.n }?.let {
                val detail = m.copy(input = visibleText(m.input, false), diff = visibleText(m.diff, false), output = visibleText(m.output, false))
                step = it.copy(detail = detail)
            }
            // Only for the chat on screen: a switch can pass one still on the way.
            is Message.Live -> if (m.sessionId == watching) live = m.text
            // The desktop's theme: the open screens rebuild in it.
            is Message.Theme -> Palette.apply(m, app)
            is Message.RouteEstimated -> if (m.req == estimateReq) routeEstimate = m.label
            // An upload's answer is for its chip; the screens' own request must not see it.
            is Message.Done -> if (m.req in uploadReqs) {
                replies[m.req]?.offer(m)
            } else if (m.req == estimateReq) {
                // A refused preview isn't a warning about the prompt: it just shows nothing.
                routeEstimate = null
            } else {
                voteReqs.remove(m.req)?.let { (id, direction) -> voted = withVote(voted, id, direction, m.ok) }
                lastDone = m
            }
            // Sent by the phone, never received.
            is Message.ApprovalResolved, is Message.LockState, is Message.Seen,
            is Message.Ping, is Message.Pong, is Message.Subscribe, is Message.Watch, is Message.SendPrompt,
            is Message.StopTurn, is Message.NewSession, is Message.Decide, is Message.Answer, is Message.Hello,
            is Message.Older, is Message.Rename, is Message.Delete, is Message.Step, is Message.Mark, is Message.Search,
            is Message.Unqueue, is Message.Side, is Message.Changes, is Message.Artifacts, is Message.ArtifactGet, is Message.Rewind, is Message.RouteVote, is Message.RouteEstimate, is Message.UploadStart,
            is Message.UploadChunk, is Message.UploadEnd, is Message.UploadDrop -> {}
        }
        changed()
    }

    // ----- remote control -----

    /** A remote screen opened (true) or closed (false). */
    fun subscribe(on: Boolean) {
        val before = subscribers
        subscribers = maxOf(0, subscribers + if (on) 1 else -1)
        if ((before == 0) != (subscribers == 0)) send(Message.Subscribe(subscribers > 0))
    }

    /** Shows a session's transcript (null closes it). */
    fun watchSession(id: String?) {
        if (id == watching) return
        watching = id
        step = null
        routeEstimate = null
        estimateReq = 0UL
        checkpoints = emptySet()
        changes = null
        dropArtifacts()
        resetQueue()
        transcript.clear()
        live = ""
        atStart = false
        loadingOlder = false
        send(Message.Watch(id))
        changed()
    }

    private fun resetQueue() {
        queue = emptyList()
        returned = emptyList()
        returnedSeen = emptyList()
    }

    /** The returned prompts are in the box now. */
    fun takeReturned(): List<String> {
        val back = returned
        returned = emptyList()
        return back
    }

    /** Whether routee takes the messages added with the second half of the revamp. */
    val drives get() = pc >= 3

    fun mark(sessionId: String, pinned: Boolean, archived: Boolean): ULong = request { Message.Mark(it, sessionId, pinned, archived) }

    /** Asks routee which chats hold [query]; [found] answers. */
    fun search(query: String) {
        if (!drives || link == null) return
        searchReq = nextReq++
        foundFor = query
        send(Message.Search(searchReq, query))
    }

    fun unqueue(index: Int) {
        val id = watching ?: return
        send(Message.Unqueue(nextReq++, id, index.toUInt()))
    }

    fun side(sessionId: String, open: Boolean): ULong = request { Message.Side(it, sessionId, open) }

    /** Opens a tool step of the watched chat. Only entries with an id can be asked for. */
    fun openStep(n: ULong) {
        val id = watching ?: return
        val entry = transcript.firstOrNull { it.n == n && it.id.isNotEmpty() } ?: return
        if (link == null) return
        step = OpenStep(n, entry.id, entry.text, null)
        send(Message.Step(id, n))
        changed()
    }

    fun closeStep() {
        step = null
        changed()
    }

    /** Asks for the page before the first entry held. Nothing happens while one is on the way. */
    fun older() {
        val id = watching ?: return
        val first = transcript.firstOrNull() ?: return
        if (!pcNew || atStart || loadingOlder || link == null || transcript.size >= TRANSCRIPT_KEPT) return
        if (first.n == 0UL) {
            atStart = true
            changed()
            return
        }
        loadingOlder = true
        send(Message.Older(id, first.n))
    }

    /** Drops everything the forgotten PC sent. */
    fun forgetLists() {
        sessions = emptyList()
        folders = emptyList()
        listed = false
        pending = emptyList()
        pendingSeen.clear()
        questions = emptyList()
        questionOpen = null
        questionsShown.clear()
        models = emptyList()
        usage = emptyList()
        tokens = emptyList()
        pcNew = false
        watching = null
        step = null
        routeEstimate = null
        estimateReq = 0UL
        checkpoints = emptySet()
        changes = null
        dropArtifacts()
        attachments = emptyList()
        resetQueue()
        pc = 0
        commands = emptyList()
        found = emptyList()
        transcript.clear()
        live = ""
        lastDone = null
        changed()
    }

    private fun request(make: (ULong) -> Message): ULong {
        val req = nextReq++
        reportLock()
        lastDone = null
        send(make(req))
        return req
    }

    /** [model] and [effort] from [models]; null lets routee route. */
    fun sendPrompt(
        sessionId: String,
        text: String,
        mode: String,
        model: String? = null,
        effort: String? = null,
        files: List<String> = emptyList(),
    ): ULong = request { Message.SendPrompt(it, sessionId, text, mode, model, effort, files) }

    // ---------- rewind, changes and files (routee level 4) ----------

    // ---------- route votes and previews (routee level 6) ----------

    /** Whether routee takes route votes and previews of a draft's route. */
    val routes get() = pc >= 6

    /** Says the route of the turn that [routeId] names should have been [direction] ("higher" or "lower"). */
    fun voteRoute(sessionId: String, routeId: String, direction: String) {
        // Noted before it's sent, so its answer can't come first.
        request { req ->
            voteReqs[req] = routeId to direction
            Message.RouteVote(req, sessionId, routeId, direction)
        }
    }

    /** Asks what route the draft would get. The answer lands in [routeEstimate]; nothing is sent as a prompt. */
    fun estimateRoute(sessionId: String?, text: String, mode: String, model: String?, effort: String?) {
        if (!routes || link == null) return
        estimateReq = nextReq++
        send(Message.RouteEstimate(estimateReq, sessionId, text, mode, model, effort))
    }

    /** The draft is empty or gone: forgets the last answer, and any still on its way. */
    fun clearEstimate() {
        if (routeEstimate == null && estimateReq == 0UL) return
        estimateReq = 0UL
        routeEstimate = null
        changed()
    }

    /** Whether routee takes rewinds, folder changes and files with a prompt. */
    val files get() = pc >= 4

    /** Takes the open chat back to before its message [entry], made at [ts]. */
    fun rewind(sessionId: String, entry: ULong, ts: Long, conversation: Boolean, code: Boolean): ULong =
        request { Message.Rewind(it, sessionId, entry, ts, conversation, code) }

    fun openChanges(sessionId: String) {
        if (link == null) return
        changesReq = nextReq++
        changes = ChangesView(sessionId, null)
        send(Message.Changes(changesReq, sessionId))
        changed()
    }

    // ---------- artifacts (routee level 5) ----------

    /** Whether routee shows a chat's pages and documents. */
    val artifactsOk get() = pc >= 5

    fun openArtifacts(sessionId: String) {
        if (link == null || !artifactsOk) return
        artifactsReq = nextReq++
        artifactReq = 0UL
        arriving = null
        artifacts = ArtifactsView(sessionId, null, null)
        send(Message.Artifacts(artifactsReq, sessionId))
        changed()
    }

    fun closeArtifacts() {
        dropArtifacts()
        changed()
    }

    /** Asks for the artifact [id] of the list on screen. */
    fun openArtifact(id: String, name: String, kind: String) {
        val view = artifacts ?: return
        artifactReq = nextReq++
        arriving = null
        artifacts = view.copy(open = OpenArtifact(name, kind, false, null, null))
        send(Message.ArtifactGet(artifactReq, view.sessionId, id))
        changed()
    }

    /** Back from one artifact to the list. */
    fun closeArtifact() {
        artifactReq = 0UL
        arriving = null
        artifacts = artifacts?.copy(open = null)
        changed()
    }

    private fun dropArtifacts() {
        artifacts = null
        artifactsReq = 0UL
        artifactReq = 0UL
        arriving = null
    }

    private fun onArtifactHead(m: Message.ArtifactHead) {
        val open = artifacts?.open ?: return
        arriving = null
        val trouble = when {
            m.state != "ok" -> artifactTrouble(m.state, m.message)
            m.parts.toInt() > ARTIFACT_MAX_PARTS -> artifactTrouble("too_big", "")
            else -> null
        }
        val shown = open.copy(name = m.name.ifBlank { open.name }, kind = m.kind.ifBlank { open.kind }, trusted = m.trusted, trouble = trouble)
        if (trouble == null && m.parts > 0u) arriving = ArtifactParts(m.parts.toInt())
        artifacts = artifacts?.copy(open = if (trouble == null && m.parts == 0u) shown.copy(text = "") else shown)
    }

    private fun onArtifactPart(m: Message.ArtifactPart) {
        val parts = arriving ?: return
        val open = artifacts?.open ?: return
        if (!parts.add(m.part.toInt(), m.data)) {
            arriving = null
            artifacts = artifacts?.copy(open = open.copy(trouble = "routee sent this in a way the app couldn't read."))
        } else if (parts.complete) {
            arriving = null
            artifacts = artifacts?.copy(open = open.copy(text = parts.text()))
        }
    }

    fun closeChanges() {
        changes = null
        changesReq = 0UL
        changed()
    }

    /** A file in [chat]'s box is being read or made smaller; [sendFile] follows. Main thread. */
    fun beginFile(chat: String, name: String): Long {
        val key = nextKey++
        attachments = attachments + Attachment(key, chat, name, 0, 0, FileState.READING, null, null)
        changed()
        return key
    }

    private fun mutateFile(key: Long, f: (Attachment) -> Attachment) {
        attachments = attachments.map { if (it.key == key) f(it) else it }
        changed()
    }

    fun failFile(key: Long, why: String) = mutateFile(key) { it.copy(state = FileState.FAILED, error = why) }

    /** Sends [bytes] as [name] for the file [key]; its chip shows how far it got. Main thread. */
    fun sendFile(key: Long, name: String, bytes: ByteArray) {
        if (attachments.none { it.key == key }) return
        val held = attachments.filter { it.key != key && it.state != FileState.FAILED }.map { it.size }
        val why = when {
            link == null -> "Connect to your PC first."
            !isUnlocked() -> "Unlock your phone first."
            else -> refusal(name, bytes.size.toLong(), held)
        }
        if (why != null) {
            failFile(key, why)
            return
        }
        val req = nextReq++
        uploadReqs.add(req)
        replies[req] = LinkedBlockingQueue()
        mutateFile(key) { it.copy(name = name, size = bytes.size.toLong(), state = FileState.SENDING) }
        uploader.execute { transfer(key, req, name, bytes) }
    }

    /** The parts of one file, one after the other. Off the main thread. */
    private fun transfer(key: Long, req: ULong, name: String, bytes: ByteArray) {
        val q = replies[req] ?: return
        var held: String? = null
        fun gone() = attachments.none { it.key == key }
        fun fail(why: String) {
            // routee drops a file it refused, and ignores a drop for one it doesn't have.
            held?.let { send(Message.UploadDrop(it)) }
            main.post { failFile(key, why) }
        }
        try {
            if (gone() || link == null) {
                if (!gone()) fail("routee went offline.")
                return
            }
            reportLock()
            send(Message.UploadStart(req, name, bytes.size.toULong()))
            val first = q.poll(20, TimeUnit.SECONDS)
            val id = when (first) {
                is Message.UploadReady -> first.id
                is Message.Done -> return fail(first.message)
                else -> return fail("routee didn't answer.")
            }
            held = id
            main.post { mutateFile(key) { it.copy(id = id) } }
            var sent = 0L
            for (r in parts(bytes.size)) {
                if (gone()) {
                    send(Message.UploadDrop(id))
                    return
                }
                if (link == null || gone()) {
                    if (link != null) send(Message.UploadDrop(id)) else fail("routee went offline.")
                    return
                }
                // A part routee refused ends the file; one it took gets no answer.
                (q.poll() as? Message.Done)?.let { return fail(it.message) }
                val length = r.last - r.first + 1
                send(Message.UploadChunk(req, id, Base64.encodeToString(bytes, r.first, length, Base64.NO_WRAP)))
                sent += length
                val now = sent
                main.post { mutateFile(key) { it.copy(sent = now) } }
            }
            send(Message.UploadEnd(req, id))
            val end = q.poll(60, TimeUnit.SECONDS)
            when {
                end !is Message.Done -> fail("routee didn't answer.")
                !end.ok -> fail(end.message)
                gone() -> send(Message.UploadDrop(id))
                else -> main.post { mutateFile(key) { it.copy(state = FileState.READY, sent = it.size) } }
            }
        } finally {
            replies.remove(req)
        }
    }

    /** Takes a file out of the box; routee drops what it holds. */
    fun removeFile(key: Long) {
        val f = attachments.firstOrNull { it.key == key } ?: return
        attachments = attachments - f
        if (dropsWhenRemoved(f.state)) f.id?.let { send(Message.UploadDrop(it)) }
        changed()
    }

    /** routee's names for the files ready in [chat]'s box. */
    fun readyFiles(chat: String) = attachments.filter { it.chat == chat && it.state == FileState.READY }.mapNotNull { it.id }

    /** The files of [chat] went with a prompt: routee has them, so the chips go. */
    fun sentFiles(chat: String) {
        attachments = attachments.filter { it.chat != chat }
        changed()
    }

    /** A new chat was made: the files picked for it are its files. */
    fun moveFiles(from: String, to: String) {
        attachments = attachments.map { if (it.chat == from) it.copy(chat = to) else it }
        changed()
    }

    fun stopTurn(sessionId: String): ULong = request { Message.StopTurn(it, sessionId) }

    fun newSession(folder: String): ULong = request { Message.NewSession(it, folder) }

    fun rename(sessionId: String, title: String): ULong = request { Message.Rename(it, sessionId, title) }

    fun delete(sessionId: String): ULong = request { Message.Delete(it, sessionId) }

    fun decide(requestId: String, allow: Boolean): ULong = request { Message.Decide(it, requestId, allow) }

    /** Opens the question sheet on [requestId], or closes it (null). Closing doesn't answer. */
    fun openQuestion(requestId: String?) {
        questionOpen = requestId
        requestId?.let { questionsShown.add(it) }
        changed()
    }

    /** Answers a question: one reply per question, in order. null tells the agent it was dismissed. */
    fun answer(requestId: String, replies: List<ReplyInfo>?): ULong = request { Message.Answer(it, requestId, replies) }

    /** The full detail of a flagged approval was on screen while unlocked. */
    fun lookedAt(requestId: String) {
        if (!isUnlocked() || requestId in pendingSeen) return
        pendingSeen.add(requestId)
        reportLock()
        send(Message.Seen(requestId))
        changed()
    }
}

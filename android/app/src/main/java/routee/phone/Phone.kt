package routee.phone

import android.app.KeyguardManager
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.util.Log
import uniffi.routee_phone.Link
import uniffi.routee_phone.LinkListener
import uniffi.routee_phone.Message
import uniffi.routee_phone.RingInfo
import uniffi.routee_phone.visibleText
import java.util.UUID
import java.util.concurrent.CopyOnWriteArraySet

/**
 * The app's one piece of state: the link to routee and the call on it.
 *
 * Messages from routee arrive on the link's threads and are handled on the main thread.
 * routee's voice goes straight to [CallAudio]. This class is also where the rules routee relies
 * on are kept on the phone's side:
 * - [Message.LockState] is sent on connect and on every lock change, and says locked whenever
 *   the phone can't tell.
 * - [Message.Seen] is only sent from the "I've looked" button, and only while unlocked.
 * - [Message.Spoken] is sent when playback has really ended or was cut off, not when audio was
 *   queued: an answer only counts if it starts after its prompt finished.
 */
object Phone : LinkListener {
    private const val TAG = "routee"
    private val main = Handler(Looper.getMainLooper())
    private lateinit var app: Context

    enum class CallState { NONE, RINGING, DIALING, ACTIVE }

    data class Approval(
        val requestId: String,
        val toolName: String,
        val spoken: String,
        /** The exact input, with hidden characters written out. */
        val detail: String,
        val flags: List<String>,
        var seen: Boolean = false,
    )

    data class Shown(val kind: String, val title: String, val body: String)

    // ----- state the screens read (main thread only) -----
    @Volatile var link: Link? = null
        private set
    var status: String = "not connected"
        private set
    var callState = CallState.NONE
        private set
    var callId: String? = null
        private set
    /** elapsedRealtime when the call was answered or placed, for the call timer; 0 when none. */
    var activeSince = 0L
        private set
    var ringItems: List<RingInfo> = emptyList()
        private set
    val captions = ArrayDeque<String>()
    val approvals = LinkedHashMap<String, Approval>()
    var shown: Shown? = null
        private set

    private val watchers = CopyOnWriteArraySet<() -> Unit>()
    private var audio: CallAudio? = null
    private var tts: TextToSpeech? = null
    /** null while the engine starts, then whether it works. */
    @Volatile private var ttsReady: Boolean? = null
    private var connection: CallService.RouteeConnection? = null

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
    }

    /**
     * Ends the link from this side (forgetting the PC, or the service stopping). Main thread.
     * With no [reason] the status already says why (set where the service stopped itself).
     */
    fun disconnect(reason: String? = null) {
        if (callState != CallState.NONE) endCall("the phone disconnected", tellRoutee = true)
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

    fun sendMic(pcm: ByteArray) {
        try {
            link?.sendMic(pcm)
        } catch (_: Exception) {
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

    override fun onAudio(pcm: ByteArray) {
        audio?.play(pcm)
    }

    override fun onClosed(reason: String) {
        main.post {
            link = null
            status = "routee is offline ($reason)"
            if (callState != CallState.NONE) endCall("routee went offline", tellRoutee = false)
            changed()
            LinkService.linkEnded()
        }
    }

    private fun handle(m: Message) {
        when (m) {
            is Message.Ring -> ring(m.callId, m.items)
            is Message.Hangup -> if (m.callId == callId) endCall(m.reason, tellRoutee = false)
            is Message.Speak -> {
                caption("routee: ${m.text}")
                if (m.audio) {
                    audio?.beginSpeak(m.id.toLong())
                } else {
                    say(m.text, m.id.toLong())
                }
            }
            is Message.SpeakEnd -> audio?.endSpeak(m.id.toLong())
            is Message.StopSpeaking -> {
                audio?.stopSpeaking()
                tts?.stop() // onStop reports Spoken for what was cut off
            }
            is Message.Heard -> caption("you: ${m.text}")
            is Message.Approval -> {
                // The keyguard can lock well after the screen went off, with no broadcast.
                reportLock()
                val lookalike = "lookalike" in m.flags
                approvals[m.requestId] = Approval(m.requestId, m.toolName, m.spoken, visibleText(m.detail, lookalike), m.flags)
            }
            is Message.ApprovalResolved -> approvals.remove(m.requestId)
            is Message.Show -> shown = Shown(m.kind, m.title, m.body)
            // Sent by the phone, never received.
            is Message.Dial, is Message.Answer, is Message.LockState, is Message.Seen, is Message.Spoken,
            is Message.Ping, is Message.Pong -> {}
        }
        changed()
    }

    private fun caption(line: String) {
        captions.addLast(line)
        while (captions.size > 40) captions.removeFirst()
    }

    // ----- calls -----

    private fun ring(id: String, items: List<RingInfo>) {
        if (callState != CallState.NONE) return // already on a call
        callId = id
        ringItems = items
        callState = CallState.RINGING
        CallService.incoming(app, id, items)
    }

    /** Called routee from the app. */
    fun dial() {
        if (callState != CallState.NONE || link == null) return
        val id = UUID.randomUUID().toString()
        callId = id
        callState = CallState.DIALING
        changed()
        CallService.outgoing(app, id)
    }

    /** Telecom created the connection for our call. */
    fun connected(c: CallService.RouteeConnection, outgoing: Boolean) {
        connection = c
        if (outgoing) {
            send(Message.Dial(c.callId))
            startAudio()
            callState = CallState.ACTIVE
            activeSince = android.os.SystemClock.elapsedRealtime()
            c.setActive()
        }
        changed()
    }

    /** Answer pressed (call screen, notification or headset). */
    fun answer() {
        val id = callId ?: return
        if (callState != CallState.RINGING) return
        send(Message.Answer(id))
        // Answered (here, on the notification or a headset): the ringing notification goes.
        app.getSystemService(android.app.NotificationManager::class.java)?.cancel(CallService.RING_NOTIFICATION)
        reportLock()
        startAudio()
        callState = CallState.ACTIVE
        activeSince = android.os.SystemClock.elapsedRealtime()
        connection?.setActive()
        changed()
    }

    /** Hang up from the phone. */
    fun hangUp() {
        endCall("hung up", tellRoutee = true)
    }

    fun endCall(reason: String, tellRoutee: Boolean) {
        val id = callId
        if (tellRoutee && id != null) send(Message.Hangup(id, reason))
        audio?.stop()
        audio = null
        tts?.stop()
        connection?.ended()
        connection = null
        callState = CallState.NONE
        activeSince = 0L
        callId = null
        ringItems = emptyList()
        approvals.clear()
        shown = null
        LinkService.callEnded(app)
        changed()
    }

    private fun startAudio() {
        LinkService.callStarted(app)
        audio = CallAudio(app, onSpoken = { id -> main.post { spoken(id) } }).also { it.start() }
    }

    private fun spoken(id: Long) {
        val c = callId ?: return
        send(Message.Spoken(c, id.toULong()))
    }

    /** "I've looked" on an approval. Only counts while the phone is unlocked. */
    fun looked(requestId: String) {
        if (!isUnlocked()) return
        val a = approvals[requestId] ?: return
        a.seen = true
        send(Message.Seen(requestId))
        changed()
    }

    // ----- the phone's own voice (routee's "phone" voice setting) -----

    private fun say(text: String, id: Long) {
        val t = tts ?: TextToSpeech(app) { status ->
            ttsReady = status == TextToSpeech.SUCCESS
        }.also { engine ->
            tts = engine
            engine.setOnUtteranceProgressListener(object : UtteranceProgressListener() {
                override fun onStart(utteranceId: String) {}
                override fun onDone(utteranceId: String) {
                    utteranceId.toLongOrNull()?.let { main.post { spoken(it) } }
                }
                override fun onStop(utteranceId: String, interrupted: Boolean) {
                    utteranceId.toLongOrNull()?.let { main.post { spoken(it) } }
                }
                @Deprecated("Deprecated in Java")
                override fun onError(utteranceId: String) {
                    utteranceId.toLongOrNull()?.let { main.post { spoken(it) } }
                }
            })
        }
        when (ttsReady) {
            // Starting (first use): try again shortly; ids still go out in order.
            null -> {
                main.postDelayed({ say(text, id) }, 300)
                return
            }
            // No text-to-speech on this phone: the caption is all there is, so it's "spoken".
            false -> {
                spoken(id)
                return
            }
            true -> {}
        }
        t.speak(text, TextToSpeech.QUEUE_ADD, null, id.toString())
    }
}

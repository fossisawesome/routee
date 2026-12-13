package routee.phone.logic

import uniffi.routee_phone.EntryInfo
import uniffi.routee_phone.PendingInfo
import uniffi.routee_phone.SessionInfo

/** What a chat shows, in order. [n] is the entry it starts at. */
sealed class ChatItem {
    abstract val n: ULong

    /** [ts] is when it was sent (0 from a routee that doesn't say); a rewind names it. */
    data class You(override val n: ULong, val text: String, val ts: Long = 0) : ChatItem()
    data class Reply(override val n: ULong, val text: String) : ChatItem()
    /** Tool calls that came one after another. */
    data class Steps(override val n: ULong, val steps: List<Step>) : ChatItem()
    data class Thought(override val n: ULong, val text: String) : ChatItem()
    /** The model and effort picked for a turn; [why] may be empty. */
    data class Picked(override val n: ULong, val line: String, val why: String) : ChatItem()
    /** What a turn cost. */
    data class Footer(override val n: ULong, val text: String) : ChatItem()
    data class Problem(override val n: ULong, val text: String) : ChatItem()
    data class Note(override val n: ULong, val text: String) : ChatItem()
}

/** How a tool call went. UNKNOWN: routee is too old to say which result is whose. */
enum class StepState { UNKNOWN, RUNNING, OK, FAILED }

/** One tool call. [opens]: its input and output can be asked for. */
data class Step(
    val n: ULong,
    val text: String,
    val added: Int,
    val removed: Int,
    val sub: Boolean,
    val state: StepState,
    val opens: Boolean,
)

/** What an open step with no result yet says. A stopped turn leaves calls that never get one. */
fun unfinished(busy: Boolean) = if (busy) "Still running." else "Stopped before it finished."

/** Whether new [entries] hold the result of the step on screen, whose call is [open]. */
fun reasks(open: String?, entries: List<EntryInfo>) = open != null && entries.any { it.kind == "result" && it.id == open }

/** A subagent's entry arrives when it's over, with no result to follow. */
fun finished(e: EntryInfo) = e.id.startsWith("sub-")

fun resultAction(entries: List<EntryInfo>): Pair<ULong, String>? {
    val e = entries.lastOrNull { it.kind == "you" || it.kind == "reply" } ?: return null
    if (e.kind != "reply") return null
    return when (e.id) {
        "stronger" -> e.n to "Retry with a stronger model"
        "defaults" -> e.n to "Use defaults"
        else -> null
    }
}

fun chatItems(entries: List<EntryInfo>): List<ChatItem> {
    // Whether each call with a result failed.
    val results = HashMap<String, Boolean>()
    for (e in entries) if (e.kind == "result" && e.id.isNotEmpty()) results[e.id] = e.error || results[e.id] == true
    val out = ArrayList<ChatItem>()
    var steps = ArrayList<Step>()
    fun fold() {
        if (steps.isEmpty()) return
        out.add(ChatItem.Steps(steps.first().n, steps))
        steps = ArrayList()
    }
    for (e in entries) {
        // A failed call routee can't open shows in full instead of as a row.
        if (e.kind == "tool" && (e.id.isNotEmpty() || !e.error)) {
            val state = when {
                e.id.isEmpty() -> StepState.UNKNOWN
                e.error || results[e.id] == true -> StepState.FAILED
                finished(e) || e.id in results -> StepState.OK
                else -> StepState.RUNNING
            }
            steps.add(Step(e.n, e.text, e.added.toInt(), e.removed.toInt(), e.sub, state, e.id.isNotEmpty()))
            continue
        }
        // A step that worked says nothing more; an empty "done" only marks the turn's end.
        if ((e.kind == "result" && !e.error) || (e.kind == "done" && e.text.isEmpty())) continue
        fold()
        out.add(
            when {
                e.error -> ChatItem.Problem(e.n, e.text)
                e.kind == "you" -> ChatItem.You(e.n, e.text, e.ts)
                e.kind == "reply" -> ChatItem.Reply(e.n, e.text)
                e.kind == "thinking" -> ChatItem.Thought(e.n, e.text)
                e.kind == "route" -> ChatItem.Picked(e.n, e.text.substringBefore('\n'), e.text.substringAfter('\n', ""))
                e.kind == "done" -> ChatItem.Footer(e.n, e.text)
                else -> ChatItem.Note(e.n, e.text)
            },
        )
    }
    fold()
    return out
}

/** The drawer's headings with their chats, in the order routee sent them. */
fun projects(sessions: List<SessionInfo>, query: String): List<Pair<String, List<SessionInfo>>> {
    val q = query.trim()
    return sessions
        .filter { q.isEmpty() || it.title.contains(q, ignoreCase = true) || it.project.contains(q, ignoreCase = true) }
        // A routee too old to name projects: its folder's name does.
        .groupBy { it.project.ifEmpty { it.folder } }
        .toList()
}

fun needsYou(sessions: List<SessionInfo>, pending: List<PendingInfo>): List<SessionInfo> {
    val asking = pending.mapTo(HashSet()) { it.sessionId }
    return sessions.filter { it.status == "waiting" || it.status == "question" || it.id in asking }
}

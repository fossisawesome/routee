package routee.phone.logic

import uniffi.routee_phone.EntryInfo
import uniffi.routee_phone.PendingInfo
import uniffi.routee_phone.SessionInfo

/** What a chat shows, in order. [n] is the entry it starts at. */
sealed class ChatItem {
    abstract val n: ULong

    data class You(override val n: ULong, val text: String) : ChatItem()
    data class Reply(override val n: ULong, val text: String) : ChatItem()
    /** Tool calls that went fine, folded into one line. */
    data class Steps(override val n: ULong, val lines: List<String>) : ChatItem()
    data class Problem(override val n: ULong, val text: String) : ChatItem()
    data class Note(override val n: ULong, val text: String) : ChatItem()
}

fun chatItems(entries: List<EntryInfo>): List<ChatItem> {
    val out = ArrayList<ChatItem>()
    var first = 0uL
    var steps = ArrayList<String>()
    fun fold() {
        if (steps.isEmpty()) return
        out.add(ChatItem.Steps(first, steps))
        steps = ArrayList()
    }
    for (e in entries) {
        if (e.kind == "tool" && !e.error) {
            if (steps.isEmpty()) first = e.n
            steps.add(e.text)
            continue
        }
        // A step that worked says nothing more; "done" only marks the turn's end.
        if (e.kind == "done" || (e.kind == "result" && !e.error)) continue
        fold()
        out.add(
            when {
                e.error -> ChatItem.Problem(e.n, e.text)
                e.kind == "you" -> ChatItem.You(e.n, e.text)
                e.kind == "reply" -> ChatItem.Reply(e.n, e.text)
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

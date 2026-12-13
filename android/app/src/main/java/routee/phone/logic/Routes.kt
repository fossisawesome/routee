package routee.phone.logic

import uniffi.routee_phone.EntryInfo

/** How long typing must pause before the phone asks routee for a route preview. */
const val ESTIMATE_DELAY_MS = 600L

/** A draft is worth a preview once it has text. */
fun estimateWanted(text: String) = text.isNotBlank()

/**
 * The latest reply and the id of the route that answered it: what the Higher and Lower buttons
 * are about. Null when there is no reply yet, or routee sent the route without an id (an older
 * routee, or a turn that wasn't routed).
 */
fun routeVote(entries: List<EntryInfo>): Pair<ULong, String>? {
    val reply = entries.indexOfLast { it.kind == "reply" }
    if (reply < 0) return null
    val you = entries.subList(0, reply).indexOfLast { it.kind == "you" }
    val route = entries.subList(you + 1, reply).lastOrNull { it.kind == "route" && it.id.isNotEmpty() } ?: return null
    return entries[reply].n to route.id
}

/** "Higher" or "Lower", or "Voted higher" once it's been taken. */
fun voteLabel(direction: String, voted: String?) =
    if (voted == direction) "Voted $direction" else direction.replaceFirstChar { it.uppercase() }

/** The votes routee has taken, with [id] voted [direction] when [ok]. */
fun withVote(voted: Map<String, String>, id: String, direction: String, ok: Boolean) =
    if (ok) voted + (id to direction) else voted

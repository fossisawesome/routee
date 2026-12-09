package routee.phone.logic

import uniffi.routee_phone.SessionInfo

/** The slash commands that start with what's typed, while it is only a command so far. */
fun commandMatches(commands: List<String>, typed: String): List<String> {
    if (!typed.startsWith("/") || typed.any { it.isWhitespace() }) return emptyList()
    return commands.filter { it.startsWith(typed, ignoreCase = true) && !it.equals(typed, ignoreCase = true) }.take(8)
}

/** Prompts routee took off the queue unrun that [now] holds beyond what was [seen]. */
fun newlyReturned(seen: List<String>, now: List<String>): List<String> = when {
    now == seen -> emptyList()
    now.size > seen.size && now.take(seen.size) == seen -> now.drop(seen.size)
    else -> now
}

/** What the drawer lists besides "Needs you". */
data class Sections(
    val pinned: List<SessionInfo>,
    val projects: List<Pair<String, List<SessionInfo>>>,
    val archived: List<SessionInfo>,
    /** Chats routee found [query] inside, that their titles don't show. */
    val inside: List<SessionInfo>,
)

/** [found]: the ids routee answered the search with. */
fun sections(sessions: List<SessionInfo>, query: String, found: List<String>): Sections {
    fun hits(list: List<SessionInfo>) = projects(list, query).flatMap { it.second }
    val shown = sessions.filter { !it.archived }
    val pinned = hits(shown.filter { it.pinned })
    val rest = shown.filter { !it.pinned }
    val archived = hits(sessions.filter { it.archived })
    val listed = (pinned + hits(rest) + archived).mapTo(HashSet()) { it.id }
    val inside = if (query.isBlank()) emptyList() else found.mapNotNull { id -> sessions.firstOrNull { it.id == id } }.filter { it.id !in listed }
    return Sections(pinned, projects(rest, query), archived, inside)
}

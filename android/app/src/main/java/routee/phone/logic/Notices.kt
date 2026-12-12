package routee.phone.logic

/** Nothing to tell about a chat that's in front of you. */
fun shouldPost(sessionId: String, onScreen: String?): Boolean = sessionId != onScreen

/** The notification's headline, from the reason routee gives. */
fun noticeLine(reason: String): String = when (reason) {
    "approval" -> "Needs your approval"
    "turn_finished" -> "Finished"
    "turn_failed" -> "Failed"
    "clarify" -> "Has a question"
    "question" -> "Has a question for you"
    else -> "Needs you"
}

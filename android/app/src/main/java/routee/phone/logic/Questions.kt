package routee.phone.logic

import uniffi.routee_phone.QuestionInfo
import uniffi.routee_phone.QuestionItemInfo
import uniffi.routee_phone.ReplyInfo

/**
 * The answer being put together on the question sheet: options picked (by label) and anything
 * typed. The same rules as the desktop popup (src/question.ts); routee checks the replies with
 * phone-core's question rules before the agent gets them.
 */
data class Draft(val selected: List<String> = emptyList(), val text: String = "")

fun emptyDrafts(qs: List<QuestionInfo>): List<Draft> = qs.map { Draft() }

/** Picks an option. One choice: it replaces the pick and clears typed text. Several: it toggles. */
fun choose(q: QuestionInfo, d: Draft, label: String): Draft {
    if (q.options.none { it.label == label }) return d
    if (!q.multiSelect) return Draft(listOf(label), "")
    val on = label in d.selected
    // In the question's own order, so the answer reads the way the options do.
    return d.copy(selected = q.options.map { it.label }.filter { if (it == label) !on else it in d.selected })
}

/** Types a free answer. For one choice, typing clears the pick; for several, picks stay. */
fun typeIn(q: QuestionInfo, d: Draft, text: String): Draft =
    if (!q.multiSelect && text.isNotBlank()) Draft(emptyList(), text) else d.copy(text = text)

fun answered(d: Draft): Boolean = d.selected.isNotEmpty() || d.text.isNotBlank()

/** Send is allowed once every question has an answer. */
fun complete(ds: List<Draft>): Boolean = ds.isNotEmpty() && ds.all(::answered)

/** What routee is sent: one reply per question. */
fun replies(ds: List<Draft>): List<ReplyInfo> = ds.map { ReplyInfo(it.selected, it.text.trim()) }

/** The question the sheet should pop up for by itself: the oldest not shown yet. */
fun toPop(questions: List<QuestionItemInfo>, shown: Set<String>): String? =
    questions.firstOrNull { it.requestId !in shown }?.requestId

/** Seconds left before it times out, never below zero. */
fun secondsLeft(expires: Long, nowSecs: Long): Long = (expires - nowSecs).coerceAtLeast(0)

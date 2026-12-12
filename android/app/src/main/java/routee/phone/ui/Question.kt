// Questions an agent asks the user (`ask_user_question`): a sheet with the choices and a box to
// type an answer, and a card in the chat to open it again. The same rules as the desktop popup.
package routee.phone.ui

import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.background
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import routee.phone.Phone
import routee.phone.logic.Draft
import routee.phone.logic.choose
import routee.phone.logic.complete
import routee.phone.logic.emptyDrafts
import routee.phone.logic.replies
import routee.phone.logic.secondsLeft
import routee.phone.logic.toPop
import routee.phone.logic.typeIn
import uniffi.routee_phone.QuestionInfo
import uniffi.routee_phone.QuestionItemInfo

/** Pops the sheet up once for each new question, and shows the one that's open. */
@Composable
internal fun QuestionSheet(state: UiState) {
    val haptic = LocalHapticFeedback.current
    val next = toPop(state.questions, state.questionsShown)
    LaunchedEffect(next, state.questionOpen) {
        if (next != null && state.questionOpen == null) {
            haptic.performHapticFeedback(HapticFeedbackType.LongPress)
            Phone.openQuestion(next)
        }
    }
    val open = state.questions.firstOrNull { it.requestId == state.questionOpen }
    // Kept while it slides away.
    var shown by remember { mutableStateOf<QuestionItemInfo?>(null) }
    if (open != null) shown = open
    // Swiping it away only puts it aside: the card in the chat opens it again.
    Sheet(open != null, { Phone.openQuestion(null) }, "Question · ${shown?.sessionTitle ?: ""}") {
        shown?.let { QuestionForm(it, state) }
    }
}

@Composable
private fun QuestionForm(item: QuestionItemInfo, state: UiState) {
    val c = LocalColors.current
    var drafts by remember(item.requestId) { mutableStateOf(emptyDrafts(item.questions)) }
    var sent by remember(item.requestId) { mutableStateOf<ULong?>(null) }
    val failed = state.done?.takeIf { it.req == sent && !it.ok }?.message
    Column(Modifier.fillMaxWidth().padding(horizontal = 22.dp), verticalArrangement = Arrangement.spacedBy(18.dp)) {
        item.questions.forEachIndexed { i, q ->
            QuestionBlock(q, drafts[i]) { d -> drafts = drafts.toMutableList().also { it[i] = d } }
        }
        failed?.let { Text(it, color = c.err, fontSize = TypeScale.fsMd) }
        Row(horizontalArrangement = Arrangement.spacedBy(Space.s2)) {
            Pill("Dismiss", Modifier.weight(1f), Kind.DANGER, enabled = state.connected) { sent = Phone.answer(item.requestId, null) }
            Pill("Send", Modifier.weight(1f), Kind.OK, enabled = state.connected && state.unlocked && complete(drafts)) {
                sent = Phone.answer(item.requestId, replies(drafts))
            }
        }
        val left = secondsLeft(item.expires, System.currentTimeMillis() / 1000)
        val note = if (!state.unlocked) "Unlock the phone to answer." else "Times out in ${(left + 59) / 60} min."
        Text(note, color = c.dim, fontSize = TypeScale.fsMd)
    }
}

@Composable
private fun QuestionBlock(q: QuestionInfo, d: Draft, onDraft: (Draft) -> Unit) {
    val c = LocalColors.current
    Column(verticalArrangement = Arrangement.spacedBy(Space.s2)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.s2)) {
            Text(
                q.header,
                Modifier.clip(CircleShape).background(c.accent.copy(alpha = 0.14f)).padding(horizontal = Space.s2, vertical = 2.dp),
                color = c.accent, fontSize = TypeScale.fsSm, fontWeight = FontWeight.SemiBold, maxLines = 1,
            )
            if (q.multiSelect) Text("Pick any", color = c.dim, fontSize = TypeScale.fsSm)
        }
        Text(q.question, Modifier.semantics { heading() }, fontWeight = FontWeight.SemiBold)
        q.options.forEach { o ->
            val on = o.label in d.selected
            val pick = { onDraft(choose(q, d, o.label)) }
            val shape = RoundedCornerShape(Radius.rMd)
            val select = if (q.multiSelect) {
                Modifier.toggleable(on, role = Role.Checkbox) { pick() }
            } else {
                Modifier.selectable(on, role = Role.RadioButton) { pick() }
            }
            Row(
                Modifier.fillMaxWidth().clip(shape)
                    .background(if (on) c.accent.copy(alpha = 0.10f) else c.surface)
                    .border(1.dp, if (on) c.accent else c.border, shape)
                    .then(select)
                    .heightIn(min = 48.dp)
                    .padding(horizontal = 14.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.s3),
            ) {
                val mark = if (q.multiSelect) RoundedCornerShape(Space.s1) else CircleShape
                Box(
                    Modifier.size(18.dp).clip(mark)
                        .background(if (on) c.accent else c.surface)
                        .border(1.5.dp, if (on) c.accent else c.dim, mark),
                )
                Column(Modifier.weight(1f)) {
                    Text(o.label)
                    o.description?.let { Text(it, color = c.dim, fontSize = 14.sp) }
                }
            }
        }
        Field(d.text, { onDraft(typeIn(q, d, it)) }, if (q.multiSelect) "Add your own answer" else "Or type your own answer", Modifier.fillMaxWidth())
    }
}

/** In the chat that asked: what it's waiting on, and a way back to the sheet. */
@Composable
internal fun QuestionCard(item: QuestionItemInfo) {
    val c = LocalColors.current
    Panel(Modifier.popIn(), edge = c.accent) {
        Text(if (item.questions.size == 1) "A question for you" else "${item.questions.size} questions for you", fontWeight = FontWeight.SemiBold, fontSize = TypeScale.fsLg)
        item.questions.forEach { Text(it.question, color = c.dim, fontSize = 14.sp) }
        Pill("Answer", Modifier.fillMaxWidth(), Kind.SOLID) { Phone.openQuestion(item.requestId) }
    }
}

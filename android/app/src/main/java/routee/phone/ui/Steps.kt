// What routee did in a turn: its tool steps, its thinking and the model it picked, and the
// sheet with one step's input, change and output.
package routee.phone.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import routee.phone.OpenStep
import routee.phone.Phone
import routee.phone.logic.ChatItem
import routee.phone.logic.Step
import routee.phone.logic.StepState

/** More steps than this fold behind a count. */
private const val SHOWN = 4

/** A line that unfolds what's under it. */
@Composable
private fun Fold(label: String, open: Boolean, toggle: () -> Unit, trail: @Composable () -> Unit = {}, content: @Composable () -> Unit) {
    val c = LocalColors.current
    val turn by animateFloatAsState(if (open) 90f else 0f, label = "chevron")
    Column(Modifier.fillMaxWidth()) {
        Row(
            Modifier
                .clip(RoundedCornerShape(10.dp))
                .clickable(role = Role.Button, onClick = toggle)
                .semantics { stateDescription = if (open) "Expanded" else "Collapsed" }
                .heightIn(min = 48.dp)
                .padding(end = Space.s3),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s2),
        ) {
            Icon(Icons.chevron, null, Modifier.size(16.dp).rotate(turn), tint = c.dim)
            Text(label, color = c.dim, fontSize = TypeScale.fsMd)
            trail()
        }
        AnimatedVisibility(open, enter = expandVertically() + fadeIn(), exit = shrinkVertically() + fadeOut()) { content() }
    }
}

@Composable
internal fun Steps(item: ChatItem.Steps, busy: Boolean, open: Boolean, toggle: () -> Unit) {
    val rows = @Composable {
        Column(Modifier.fillMaxWidth().animateContentSize()) {
            for (step in item.steps) StepRow(step, busy)
        }
    }
    if (item.steps.size <= SHOWN) return rows()
    val failed = item.steps.count { it.state == StepState.FAILED }
    val running = busy && item.steps.any { it.state == StepState.RUNNING }
    Fold("${item.steps.size} steps", open, toggle, trail = {
        if (failed > 0) Text("$failed failed", color = LocalColors.current.err, fontSize = TypeScale.fsSm)
        if (running) Dots(12.dp)
    }) { rows() }
}

@Composable
private fun StepRow(step: Step, busy: Boolean) {
    val c = LocalColors.current
    Row(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .then(
                if (step.opens) Modifier.clickable(role = Role.Button) { Phone.openStep(step.n) }.heightIn(min = 48.dp)
                else Modifier.heightIn(min = 28.dp),
            )
            .padding(start = if (step.sub) 18.dp else 2.dp, end = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s2),
    ) {
        Box(Modifier.width(2.dp).height(18.dp).background(if (step.state == StepState.FAILED) c.err else c.border))
        Text(
            step.text, Modifier.weight(1f), color = c.dim, fontSize = TypeScale.fsSm, fontFamily = FontFamily.Monospace,
            maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
        if (step.added > 0) Text("+${step.added}", color = c.ok, fontSize = TypeScale.fsSm, fontFamily = FontFamily.Monospace)
        if (step.removed > 0) Text("-${step.removed}", color = c.err, fontSize = TypeScale.fsSm, fontFamily = FontFamily.Monospace)
        when (step.state) {
            StepState.OK -> Text("ok", color = c.dim, fontSize = TypeScale.fsSm)
            StepState.FAILED -> Text("failed", color = c.err, fontSize = TypeScale.fsSm)
            // Without a turn running, a missing result never comes.
            StepState.RUNNING -> if (busy) Dots(12.dp)
            StepState.UNKNOWN -> {}
        }
    }
}

@Composable
internal fun Thought(text: String, open: Boolean, toggle: () -> Unit) {
    val lines = text.trim().lines().size
    Fold(if (lines == 1) "Thought · 1 line" else "Thought · $lines lines", open, toggle) {
        Text(text.trim(), Modifier.padding(start = Space.s6), color = LocalColors.current.dim, fontSize = TypeScale.fsMd)
    }
}

@Composable
internal fun Picked(item: ChatItem.Picked, open: Boolean, toggle: () -> Unit) {
    val c = LocalColors.current
    if (item.why.isEmpty()) return Text(item.line, color = c.dim, fontSize = TypeScale.fsSm)
    Fold(item.line, open, toggle) {
        Text(item.why, Modifier.padding(start = Space.s6), color = c.dim, fontSize = TypeScale.fsMd)
    }
}

/** The change lines in the theme's colours. */
@Composable
internal fun changed(diff: String): AnnotatedString {
    val c = LocalColors.current
    return buildAnnotatedString {
        diff.lines().forEachIndexed { i, line ->
            if (i > 0) append('\n')
            val colour = when {
                line.startsWith("+") -> c.ok
                line.startsWith("-") -> c.err
                else -> c.dim
            }
            withStyle(SpanStyle(color = colour)) { append(line) }
        }
    }
}

@Composable
internal fun Part(label: String, content: @Composable () -> Unit) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(label, color = LocalColors.current.dim, fontSize = TypeScale.fsSm)
        content()
    }
}

/** One step's input, change and output. Stays composed so it can slide away. */
@Composable
internal fun StepSheet(step: OpenStep?, busy: Boolean) {
    var last by remember { mutableStateOf(step) }
    if (step != null) last = step
    val shown = last
    Sheet(step != null, { Phone.closeStep() }, shown?.title?.substringBefore(" · ")) {
        val c = LocalColors.current
        val detail = shown?.detail
        if (detail == null) {
            Box(Modifier.padding(22.dp)) { Working("Loading") }
            return@Sheet
        }
        if (detail.input.isNotEmpty()) Part("Input") { Code(detail.input, c.fg) }
        if (detail.diff.isNotEmpty()) Part("Change") { Code(changed(detail.diff), c.fg) }
        // An edit that worked already shows what it did.
        if (detail.output.isNotEmpty() && (detail.diff.isEmpty() || detail.error)) {
            Part("Output") { Code(detail.output, if (detail.error) c.err else c.fg) }
        }
        Row(Modifier.padding(horizontal = 22.dp), horizontalArrangement = Arrangement.spacedBy(Space.s2)) {
            if (detail.running) {
                // A stopped turn leaves calls that never get a result.
                Text(if (busy) "Still running." else "Stopped before it finished.", color = c.dim, fontSize = TypeScale.fsMd)
            } else if (detail.output.isEmpty() && detail.diff.isEmpty()) {
                Text("No output.", color = c.dim, fontSize = TypeScale.fsMd)
            }
        }
        Spacer(Modifier.height(4.dp))
    }
}

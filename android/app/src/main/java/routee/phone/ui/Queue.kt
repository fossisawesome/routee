// What waits behind a running turn, and the slash commands offered while typing one.
package routee.phone.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import routee.phone.Phone

/** The prompts queued behind the running turn, each with a way to take it off. */
@Composable
internal fun QueueStrip(items: List<String>) {
    val c = LocalColors.current
    Column(Modifier.fillMaxWidth().padding(horizontal = Space.s3).animateContentSize()) {
        items.forEachIndexed { i, text ->
            Row(
                Modifier
                    .fillMaxWidth()
                    .padding(bottom = 6.dp)
                    .clip(RoundedCornerShape(14.dp))
                    .background(c.surface)
                    .border(1.dp, c.border, RoundedCornerShape(14.dp))
                    .padding(start = 14.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text("Queued", color = c.accent, fontSize = TypeScale.fsSm)
                Text(
                    text.lines().first(), Modifier.weight(1f).padding(horizontal = 10.dp), color = c.dim, fontSize = TypeScale.fsMd,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                IconTap(Icons.close, "Take it off the queue") { Phone.unqueue(i) }
            }
        }
    }
}

/** Slash commands that match what's typed; tapping one fills it in. */
@Composable
internal fun CommandList(commands: List<String>, pick: (String) -> Unit) {
    val c = LocalColors.current
    // Keep what was shown while it fades out.
    var last by remember { mutableStateOf(commands) }
    if (commands.isNotEmpty()) last = commands
    AnimatedVisibility(commands.isNotEmpty(), enter = expandVertically() + fadeIn(), exit = shrinkVertically() + fadeOut()) {
        Column(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = Space.s3)
                .padding(bottom = 6.dp)
                .clip(RoundedCornerShape(14.dp))
                .background(c.surface)
                .border(1.dp, c.border, RoundedCornerShape(14.dp)),
        ) {
            for (cmd in last) {
                Text(
                    cmd,
                    Modifier.fillMaxWidth().clickable(role = Role.Button) { pick(cmd) }.heightIn(min = 44.dp).padding(horizontal = 14.dp, vertical = Space.s3),
                    fontSize = 14.sp, fontFamily = FontFamily.Monospace,
                )
            }
        }
    }
}

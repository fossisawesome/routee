// What the chat changed in its folder, and taking a chat back to before a message.
package routee.phone.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import routee.phone.ChangesView
import routee.phone.Phone
import routee.phone.logic.RewindChoice
import routee.phone.logic.rewindChoices
import uniffi.routee_phone.ChangeInfo

/** What routee says when it can't show a folder's changes and gives no words of its own. */
private fun nothingToShow(state: String) = when (state) {
    "untrusted", "untrusted_repo" -> "This folder isn't trusted, so routee doesn't look into its git."
    "no_folder" -> "This chat has no folder."
    "no_git" -> "Git isn't installed on the PC."
    "not_repo" -> "This folder isn't a git repository."
    else -> "routee couldn't read this folder's changes."
}

/** The files changed in the open chat's folder, each opening to its changed lines. */
@Composable
internal fun ChangesSheet(view: ChangesView?) {
    var last by remember { mutableStateOf(view) }
    if (view != null) last = view
    val shown = last
    var open by remember(shown?.sessionId) { mutableStateOf<String?>(null) }
    Sheet(view != null, { Phone.closeChanges() }, "Changes") {
        val c = LocalColors.current
        val result = shown?.result
        if (result == null) {
            Box(Modifier.padding(22.dp)) { Working("Loading") }
            return@Sheet
        }
        if (result.state != "ok") {
            Text(result.message.ifBlank { nothingToShow(result.state) }, Modifier.padding(22.dp), color = c.dim, fontSize = 14.sp)
            return@Sheet
        }
        if (result.base.isNotBlank()) Text("Against ${result.base}", Modifier.padding(horizontal = 22.dp, vertical = Space.s1), color = c.dim, fontSize = TypeScale.fsMd)
        if (result.files.isEmpty()) Text("Nothing has changed.", Modifier.padding(22.dp), color = c.dim, fontSize = 14.sp)
        result.files.forEachIndexed { i, f -> ChangedFile(f, open == f.path, i) { open = if (open == f.path) null else f.path } }
        if (result.more > 0u) {
            Text("and ${result.more} more files", Modifier.padding(horizontal = 22.dp, vertical = Space.s2), color = c.dim, fontSize = TypeScale.fsMd)
        }
        Spacer(Modifier.size(4.dp))
    }
}

@Composable
private fun ChangedFile(f: ChangeInfo, open: Boolean, index: Int, toggle: () -> Unit) {
    val c = LocalColors.current
    Column(Modifier.fillMaxWidth().riseIn(wait = minOf(index, 8) * 25L)) {
        Row(
            Modifier
                .fillMaxWidth()
                .clickable(role = Role.Button, onClick = toggle)
                .heightIn(min = 52.dp)
                .padding(horizontal = 22.dp, vertical = Space.s2),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Column(Modifier.weight(1f)) {
                Text(f.path, fontSize = 14.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
                val say = listOf(f.kind, f.note).filter { it.isNotBlank() }.joinToString(" · ")
                if (say.isNotEmpty()) Text(say, color = c.dim, fontSize = TypeScale.fsSm)
            }
            if (f.add > 0u) Text("+${f.add}", color = c.ok, fontSize = TypeScale.fsMd)
            if (f.del > 0u) Text("−${f.del}", color = c.err, fontSize = TypeScale.fsMd)
        }
        if (open && f.diff.isNotEmpty()) {
            Box(Modifier.padding(horizontal = 18.dp, vertical = Space.s1)) { Code(changed(f.diff), c.fg) }
        }
    }
}

/**
 * What a long press on your message offers: copy it, or take the chat back to before it.
 * [block] says why rewinding can't be asked for now (null when it can). [checkpoint]: the files
 * can go back too. [go] is called once the person has read what can't be undone and agreed.
 */
@Composable
internal fun RewindSheet(held: Boolean, text: String, checkpoint: Boolean, block: String?, copy: () -> Unit, close: () -> Unit, go: (RewindChoice) -> Unit) {
    var picked by remember(held) { mutableStateOf<RewindChoice?>(null) }
    Sheet(held && picked == null, close, "Your message") {
        val c = LocalColors.current
        Row(
            Modifier
                .fillMaxWidth()
                .clickable(role = Role.Button) {
                    copy()
                    close()
                }
                .heightIn(min = 52.dp)
                .padding(horizontal = 22.dp, vertical = Space.s2),
            verticalAlignment = Alignment.CenterVertically,
        ) { Text("Copy the message", fontSize = 16.sp) }
        rewindChoices(checkpoint).forEachIndexed { i, choice ->
            Row(
                Modifier
                    .fillMaxWidth()
                    .riseIn(wait = (i + 1) * 25L)
                    .clickable(enabled = block == null, role = Role.Button) { picked = choice }
                    .heightIn(min = 52.dp)
                    .padding(horizontal = 22.dp, vertical = Space.s2),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(Icons.undo, null, Modifier.size(20.dp), tint = if (block == null) c.fg else c.dim)
                Column(Modifier.padding(start = 14.dp)) {
                    Text(choice.name, fontSize = 16.sp, color = if (block == null) c.fg else c.dim)
                    Text(choice.note, color = c.dim, fontSize = TypeScale.fsMd)
                }
            }
        }
        if (block != null) Text(block, Modifier.padding(horizontal = 22.dp, vertical = Space.s2), color = c.warn, fontSize = TypeScale.fsMd)
    }
    Sheet(held && picked != null, { picked = null }, "Rewind?") {
        val choice = picked
        val c = LocalColors.current
        Text(
            "To before: ${text.lines().first().take(80)}",
            Modifier.padding(horizontal = 22.dp, vertical = Space.s1), color = c.dim, fontSize = TypeScale.fsMd, maxLines = 2, overflow = TextOverflow.Ellipsis,
        )
        Text(choice?.warning ?: "", Modifier.padding(horizontal = 22.dp, vertical = Space.s2), fontSize = TypeScale.fsLg)
        Row(Modifier.padding(horizontal = 18.dp, vertical = Space.s2), horizontalArrangement = Arrangement.spacedBy(Space.s2)) {
            Pill("Cancel", Modifier.weight(1f)) { picked = null }
            Pill("Rewind", Modifier.weight(1f), Kind.END, enabled = block == null) {
                picked = null
                if (choice != null) go(choice)
            }
        }
    }
}

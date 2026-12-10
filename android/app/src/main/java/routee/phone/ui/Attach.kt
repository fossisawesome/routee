// What's attached to a prompt: the chips above the box and the menu behind its + button.
package routee.phone.ui

import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import routee.phone.Attachment
import routee.phone.FileState
import routee.phone.Phone
import routee.phone.logic.isImage
import routee.phone.logic.progress

/** The files in the box, each with how far it got and an X. */
@Composable
internal fun FileChips(files: List<Attachment>) {
    if (files.isEmpty()) return
    val scroll = rememberScrollState()
    Row(
        Modifier.fillMaxWidth().horizontalScroll(scroll).padding(horizontal = Space.s3).padding(bottom = 6.dp).animateContentSize(),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        files.forEach { f -> key(f.key) { FileChip(f) } }
    }
}

@Composable
private fun FileChip(f: Attachment) {
    val c = LocalColors.current
    val shape = RoundedCornerShape(14.dp)
    val share by animateFloatAsState(
        when (f.state) {
            FileState.READY -> 1f
            FileState.SENDING -> progress(f.sent, f.size)
            else -> 0f
        },
        label = "share",
    )
    val failed = f.state == FileState.FAILED
    Row(
        Modifier
            .popIn()
            .clip(shape)
            .background(c.surface)
            .drawBehind {
                // The share that's gone fills the chip from the left.
                drawRect(c.accent.copy(alpha = 0.18f), Offset.Zero, Size(size.width * share, size.height))
            }
            .border(1.dp, if (failed) c.err.copy(alpha = 0.6f) else c.border, shape)
            .padding(start = Space.s3),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(if (isImage(f.name)) Icons.image else Icons.file, null, Modifier.size(16.dp), tint = c.dim)
        Text(
            f.name, Modifier.widthIn(max = 150.dp).padding(horizontal = Space.s2), color = if (failed) c.err else c.fg,
            fontSize = TypeScale.fsMd, maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
        if (f.state == FileState.READING) Text("…", Modifier.padding(end = 6.dp), color = c.dim, fontSize = TypeScale.fsSm)
        if (f.state == FileState.SENDING) Text("${(share * 100).toInt()}%", Modifier.padding(end = 6.dp), color = c.dim, fontSize = TypeScale.fsSm)
        IconTap(Icons.close, "Remove ${f.name}") { Phone.removeFile(f.key) }
    }
}

/** What the + button offers. */
@Composable
internal fun AttachSheet(visible: Boolean, close: () -> Unit, host: Host) {
    Sheet(visible, close, "Attach") {
        val c = LocalColors.current
        listOf(
            Triple(Icons.image, "Photos", { host.pickPhoto() }),
            Triple(Icons.camera, "Camera", { host.takePhoto() }),
            Triple(Icons.file, "File", { host.pickFile() }),
        ).forEachIndexed { i, (icon, name, go) ->
            Row(
                Modifier
                    .fillMaxWidth()
                    .riseIn(wait = i * 25L)
                    .clickable(role = Role.Button) {
                        close()
                        go()
                    }
                    .heightIn(min = 52.dp)
                    .padding(horizontal = 22.dp, vertical = Space.s2),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(icon, null, Modifier.size(22.dp), tint = c.dim)
                Text(name, Modifier.padding(start = Space.s4), fontSize = 16.sp)
            }
        }
        Text(
            "Large photos are made smaller first. Text files up to 256 KB and images up to 10 MB.",
            Modifier.padding(horizontal = 22.dp, vertical = Space.s2), color = c.dim, fontSize = TypeScale.fsMd,
        )
    }
}

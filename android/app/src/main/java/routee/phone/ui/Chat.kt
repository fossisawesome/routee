package routee.phone.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.mikepenz.markdown.m3.Markdown
import com.mikepenz.markdown.m3.markdownTypography
import com.mikepenz.markdown.model.rememberMarkdownState
import routee.phone.Phone
import routee.phone.logic.ChatItem
import routee.phone.logic.chatItems
import uniffi.routee_phone.PendingInfo
import uniffi.routee_phone.SessionInfo

/** routee's modes: the wire name, what to call it, and what it does. */
private val MODES = listOf(
    Triple("default", "Default", "Asks before every change"),
    Triple("plan", "Plan", "Reads and plans, changes nothing"),
    Triple("accept-edits", "Accept edits", "Edits in the project, asks for commands"),
    Triple("auto", "Auto", "Decides itself, asks only for risky steps"),
)

@Composable
fun ColumnScope.ChatScreen(state: UiState, host: Host, menu: () -> Unit) {
    val context = LocalContext.current
    val id = Nav.chat
    val session = state.sessions.firstOrNull { it.id == id }

    TopBar(
        title = if (id == null) "New chat" else session?.title?.ifBlank { "Chat" } ?: "Chat",
        left = { IconTap(Icons.menu, "Chats", onClick = menu) },
        right = { IconTap(Icons.plus, "New chat") { Nav.open(context, null) } },
    )
    if (id == null) {
        Box(Modifier.weight(1f).fillMaxWidth().padding(32.dp), contentAlignment = Alignment.Center) {
            Text(
                if (state.folders.isEmpty() && state.listed) "Add a folder in routee on your PC first."
                else "Pick a folder and say what to do.",
                color = LocalColors.current.dim, textAlign = TextAlign.Center,
            )
        }
    } else {
        Transcript(state, id, session, Modifier.weight(1f))
    }
    ChatInput(state, host, id, session)
}

@Composable
private fun Transcript(state: UiState, id: String, session: SessionInfo?, modifier: Modifier) {
    val c = LocalColors.current
    // Until routee answers, [UiState.transcript] may still be another chat's.
    val entries = if (state.watching == id) state.transcript else emptyList()
    val live = if (state.watching == id) state.live else ""
    val items = remember(entries) { chatItems(entries).asReversed() }
    val asking = state.pending.filter { it.sessionId == id }
    val busy = session?.busy == true
    val list = remember(id) { LazyListState() }
    val open = remember(id) { mutableStateListOf<ULong>() }

    // Stay at the newest, unless you've scrolled up to read.
    LaunchedEffect(items.firstOrNull()?.n, live.isEmpty()) {
        if (list.firstVisibleItemIndex <= 2) list.scrollToItem(0)
    }
    // Something waiting for you comes into view wherever you were.
    LaunchedEffect(asking.size) {
        if (asking.isNotEmpty()) list.scrollToItem(0)
    }
    val atTop by remember(list) {
        derivedStateOf {
            val info = list.layoutInfo
            info.totalItemsCount > 0 && info.visibleItemsInfo.lastOrNull()?.index == info.totalItemsCount - 1
        }
    }
    LaunchedEffect(atTop, entries.firstOrNull()?.n) {
        if (atTop) Phone.older()
    }

    // Reversed: index 0 is the newest, at the bottom, so older pages arrive without a jump.
    LazyColumn(
        modifier.fillMaxWidth(),
        state = list,
        reverseLayout = true,
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp, Alignment.Bottom),
    ) {
        items(asking, key = { "a-${it.requestId}" }) { ApprovalCard(it, state) }
        if (live.isNotEmpty()) {
            item(key = "live") { Reply(live) }
        } else if (busy && asking.isEmpty()) {
            item(key = "busy") { Text("Working…", color = c.dim, fontSize = 14.sp) }
        }
        items(items, key = { it.n.toLong() }) { item ->
            when (item) {
                is ChatItem.You -> Yours(item.text)
                is ChatItem.Reply -> Reply(item.text)
                is ChatItem.Steps -> Steps(item, item.n in open) {
                    if (!open.remove(item.n)) open.add(item.n)
                }
                is ChatItem.Problem -> Code(item.text.lines().take(8).joinToString("\n"), c.err)
                is ChatItem.Note -> Text(item.text, color = c.dim, fontSize = 13.sp)
            }
        }
        if (items.isEmpty() && !busy) {
            item(key = "empty") {
                Text(if (state.connected && state.watching == id) "Nothing here yet." else "Loading…", color = c.dim, fontSize = 14.sp)
            }
        }
    }
}

@Composable
private fun Yours(text: String) {
    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.CenterEnd) {
        SelectionContainer {
            Text(
                text,
                Modifier
                    .widthIn(max = 300.dp)
                    .clip(RoundedCornerShape(18.dp))
                    .background(LocalColors.current.fill)
                    .padding(horizontal = 14.dp, vertical = 10.dp),
                fontSize = 15.sp,
            )
        }
    }
}

/** A reply, as markdown. Links open in the browser, and only https ones. */
@Composable
private fun Reply(text: String) {
    val system = LocalUriHandler.current
    val https = remember(system) {
        object : UriHandler {
            override fun openUri(uri: String) {
                if (uri.startsWith("https://", ignoreCase = true)) runCatching { system.openUri(uri) }
            }
        }
    }
    fun heading(size: Int) = TextStyle(fontSize = size.sp, fontWeight = FontWeight.SemiBold, color = androidx.compose.ui.graphics.Color.Unspecified)
    // Parsed here and now: in the background, text still being written would blink out each time.
    val parsed = rememberMarkdownState(text, immediate = true)
    CompositionLocalProvider(LocalUriHandler provides https) {
        SelectionContainer {
            Markdown(
                parsed,
                typography = markdownTypography(
                    h1 = heading(21), h2 = heading(19), h3 = heading(17), h4 = heading(16), h5 = heading(15), h6 = heading(15),
                ),
                modifier = Modifier.fillMaxWidth(),
            )
        }
    }
}

@Composable
private fun Steps(steps: ChatItem.Steps, open: Boolean, toggle: () -> Unit) {
    val c = LocalColors.current
    Column(Modifier.fillMaxWidth()) {
        Row(
            Modifier.clip(RoundedCornerShape(8.dp)).clickable(role = Role.Button, onClick = toggle).heightIn(min = 32.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(if (open) Icons.down else Icons.chevron, null, Modifier.size(16.dp), tint = c.dim)
            Spacer(Modifier.width(6.dp))
            Text(if (steps.lines.size == 1) "1 step" else "${steps.lines.size} steps", color = c.dim, fontSize = 13.sp)
        }
        if (open) {
            for (line in steps.lines) {
                Text(
                    line, Modifier.padding(start = 22.dp, top = 4.dp), color = c.dim, fontSize = 12.sp,
                    fontFamily = FontFamily.Monospace, maxLines = 2, overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun Code(text: String, color: androidx.compose.ui.graphics.Color) {
    SelectionContainer {
        Text(
            text,
            Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(10.dp))
                .background(LocalColors.current.bg)
                .border(1.dp, LocalColors.current.border, RoundedCornerShape(10.dp))
                .padding(10.dp),
            color = color, fontSize = 12.sp, fontFamily = FontFamily.Monospace,
        )
    }
}

/** One approval: what it does, its exact input, and deny or approve once. */
@Composable
fun ApprovalCard(p: PendingInfo, state: UiState, named: Boolean = false) {
    val c = LocalColors.current
    val haptic = LocalHapticFeedback.current
    val flagged = p.flags.isNotEmpty()
    val seen = p.requestId in state.seen
    Panel(edge = c.accent) {
        Text(if (named) "${p.toolName} · ${p.sessionTitle}" else p.toolName, fontWeight = FontWeight.SemiBold, fontSize = 15.sp)
        Text(p.summary, color = c.dim, fontSize = 14.sp)
        if (flagged) Text("Look first: ${p.flags.joinToString(", ")}", color = c.warn, fontSize = 14.sp)
        // The whole input: a flagged one counts as seen once this is on screen.
        if (!flagged || seen) {
            Code(p.detail, c.fg)
        } else {
            Pill("Show details", Modifier.fillMaxWidth()) { Phone.lookedAt(p.requestId) }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Pill("Deny", Modifier.weight(1f), Kind.DANGER, enabled = state.connected) { Phone.decide(p.requestId, false) }
            Pill("Approve once", Modifier.weight(1f), Kind.SOLID, enabled = state.connected && state.unlocked && (!flagged || seen)) {
                haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                Phone.decide(p.requestId, true)
            }
        }
        if (!state.unlocked) Text("Unlock the phone to approve.", color = c.dim, fontSize = 13.sp)
    }
}

// ---------- typing ----------

/** The box you type in, with [controls] under it. */
@Composable
private fun InputBox(text: String, onText: (String) -> Unit, controls: @Composable RowScope.() -> Unit) {
    val c = LocalColors.current
    val shape = RoundedCornerShape(24.dp)
    Column(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 10.dp, vertical = 8.dp)
            .clip(shape)
            .background(c.surface)
            .border(1.dp, c.border, shape)
            .padding(start = 8.dp, end = 6.dp, top = 12.dp, bottom = 4.dp),
    ) {
        BasicTextField(
            value = text,
            onValueChange = onText,
            modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp),
            textStyle = TextStyle(color = c.fg, fontSize = 16.sp),
            cursorBrush = SolidColor(c.accent),
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
            maxLines = 6,
            decorationBox = { field ->
                Box {
                    if (text.isEmpty()) Text("Message routee", color = c.dim, fontSize = 16.sp)
                    field()
                }
            },
        )
        Row(verticalAlignment = Alignment.CenterVertically) { controls() }
    }
}

@Composable
private fun Round(icon: ImageVector, label: String, enabled: Boolean, onClick: () -> Unit) {
    val c = LocalColors.current
    Box(
        Modifier.size(48.dp).clickable(enabled = enabled, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Box(Modifier.size(36.dp).clip(CircleShape).background(if (enabled) c.accent else c.fill), contentAlignment = Alignment.Center) {
            Icon(icon, label, Modifier.size(20.dp), tint = if (enabled) c.onAccent else c.dim)
        }
    }
}

private data class Choice(val value: String?, val name: String, val note: String? = null)

@Composable
private fun Picker(label: String, choices: List<Choice>, icon: ImageVector? = null, onPick: (String?) -> Unit) {
    val c = LocalColors.current
    var open by remember { mutableStateOf(false) }
    Box {
        Row(
            Modifier.clip(CircleShape).clickable(role = Role.DropdownList) { open = true }.heightIn(min = 40.dp).padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (icon != null) {
                Icon(icon, null, Modifier.size(16.dp), tint = c.dim)
                Spacer(Modifier.width(4.dp))
            }
            Text(label, Modifier.widthIn(max = 130.dp), color = c.dim, fontSize = 13.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            for (choice in choices) {
                DropdownMenuItem(
                    text = {
                        Column {
                            Text(choice.name)
                            choice.note?.let { Text(it, color = c.dim, fontSize = 12.sp) }
                        }
                    },
                    onClick = {
                        open = false
                        onPick(choice.value)
                    },
                )
            }
        }
    }
}

private fun leaf(path: String) = path.trimEnd('/', '\\').substringAfterLast('/').substringAfterLast('\\').ifEmpty { path }

@Composable
private fun ChatInput(state: UiState, host: Host, id: String?, session: SessionInfo?) {
    val c = LocalColors.current
    val key = id ?: ""
    val text = Composer.drafts[key] ?: ""
    val folder = Composer.folder?.takeIf { it in state.folders }
    val busy = session?.busy == true
    val ready = state.connected && text.isNotBlank() && Composer.sending == null && !busy &&
        (if (id == null) folder != null else session != null)

    // A refusal from before this chat was opened isn't about it.
    val before = remember(key) { state.done?.req }
    state.done?.takeIf { !it.ok && it.req != before }?.let {
        Text(it.message, Modifier.padding(horizontal = 18.dp, vertical = 2.dp), color = c.err, fontSize = 13.sp)
    }
    if (session != null && !session.trusted) {
        Text(
            "This folder isn't trusted: it runs read-only in plan mode.",
            Modifier.padding(horizontal = 18.dp, vertical = 2.dp), color = c.warn, fontSize = 13.sp,
        )
    }

    InputBox(text, { Composer.drafts[key] = it }) {
        Row(Modifier.weight(1f).horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically) {
            if (id == null) {
                Picker(folder?.let(::leaf) ?: "Folder", state.folders.map { Choice(it, leaf(it), it) }, Icons.folder) {
                    Composer.folder = it
                }
            }
            val mode = Composer.modes[key] ?: "default"
            Picker(MODES.first { it.first == mode }.second, MODES.map { Choice(it.first, it.second, it.third) }) {
                Composer.modes[key] = it ?: "default"
            }
            if (state.pcNew && state.models.isNotEmpty()) {
                val model = Composer.models[key]
                val picked = state.models.firstOrNull { it.id == model }
                Picker(
                    picked?.alias ?: model ?: "Auto model",
                    listOf(Choice(null, "Auto model", "routee picks for each prompt")) + state.models.map { Choice(it.id, it.alias) },
                ) { chosen ->
                    if (chosen == null) Composer.models.remove(key) else Composer.models[key] = chosen
                    val offered = state.models.firstOrNull { it.id == chosen }?.efforts
                    if (offered != null && Composer.efforts[key] !in offered) Composer.efforts.remove(key)
                }
                val efforts = picked?.efforts ?: listOf("low", "medium", "high", "xhigh", "max")
                Picker(
                    Composer.efforts[key] ?: "Auto effort",
                    listOf(Choice(null, "Auto effort")) + efforts.map { Choice(it, it) },
                ) { chosen ->
                    if (chosen == null) Composer.efforts.remove(key) else Composer.efforts[key] = chosen
                }
            }
        }
        IconTap(Icons.mic, if (state.inCall) "Return to call" else "Call routee", enabled = state.connected || state.inCall) { host.call() }
        if (busy && id != null) {
            Round(Icons.stop, "Stop", state.connected) { Phone.stopTurn(id) }
        } else {
            Round(Icons.send, "Send", ready) {
                val prompt = text.trim()
                if (id != null) {
                    Composer.send(id, key, prompt)
                } else if (folder != null) {
                    Composer.sending = Sending(key, Phone.newSession(folder), creating = true, text = prompt)
                }
            }
        }
    }
}

// ---------- the assistant ----------

/** Typing to the same assistant as on a call. A job or prompt it writes is read back first. */
@Composable
fun ColumnScope.AssistantScreen(state: UiState, host: Host, menu: () -> Unit) {
    val c = LocalColors.current
    val key = "assistant"
    val text = Composer.drafts[key] ?: ""
    val list = remember { LazyListState() }
    val messages = state.chat.asReversed()
    LaunchedEffect(messages.size, state.pending.size) { list.scrollToItem(0) }

    TopBar("Assistant", left = { IconTap(Icons.menu, "Chats", onClick = menu) })
    LazyColumn(
        Modifier.weight(1f).fillMaxSize(),
        state = list,
        reverseLayout = true,
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp, Alignment.Bottom),
    ) {
        // A job started from here may ask for approval: every one waiting shows here too.
        items(state.pending, key = { "a-${it.requestId}" }) { ApprovalCard(it, state, named = true) }
        items(messages) { (you, message) -> if (you) Yours(message) else Reply(message) }
        if (messages.isEmpty()) {
            item {
                Text("Ask a question, start work in a chat, or give routee a job to run on the PC.", color = c.dim, fontSize = 14.sp)
            }
        }
    }
    InputBox(text, { Composer.drafts[key] = it }) {
        Spacer(Modifier.weight(1f))
        IconTap(Icons.mic, if (state.inCall) "Return to call" else "Call routee", enabled = state.connected || state.inCall) { host.call() }
        Round(Icons.send, "Send", state.connected && text.isNotBlank()) {
            Phone.sendChat(text.trim())
            Composer.drafts.remove(key)
        }
    }
}

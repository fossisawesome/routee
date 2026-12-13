package routee.phone.ui

import android.content.ClipData
import android.content.ClipboardManager
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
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
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import routee.phone.FileState
import routee.phone.Phone
import routee.phone.logic.Arrivals
import routee.phone.logic.ChatItem
import routee.phone.logic.chatItems
import routee.phone.logic.MAX_FILES
import routee.phone.logic.ESTIMATE_DELAY_MS
import routee.phone.logic.commandMatches
import routee.phone.logic.estimateWanted
import routee.phone.logic.routeVote
import routee.phone.logic.voteLabel
import routee.phone.logic.rewindBlock
import uniffi.routee_phone.PendingInfo
import uniffi.routee_phone.SessionInfo

/** routee's modes: the wire name, what to call it, and what it does. */
private val MODES = listOf(
    Triple("manual", "Manual", "Asks before every change"),
    Triple("plan", "Plan", "Reads and plans, changes nothing"),
    Triple("accept-edits", "Accept edits", "Edits in the project, asks for commands"),
    Triple("auto", "Auto", "Decides itself, asks only for risky steps"),
)

@Composable
fun ColumnScope.ChatScreen(state: UiState, host: Host, menu: () -> Unit) {
    val context = LocalContext.current
    val id = Nav.chat
    val parent = Nav.side
    // A side chat isn't in the list; it only reads, so its mode and trust don't matter here.
    val session = state.sessions.firstOrNull { it.id == id }
        ?: if (parent != null && id != null) SessionInfo(id, "Side chat", "", "", false, true, 0L, "", "") else null

    if (parent != null) {
        TopBar(
            title = "Side chat",
            left = { IconTap(Icons.back, "Back to the chat") { Nav.open(context, parent) } },
            right = {
                IconTap(Icons.trash, "Clear the side chat") {
                    Phone.side(parent, false)
                    Nav.open(context, parent)
                }
            },
        )
    } else {
        TopBar(
            title = if (id == null) "New chat" else session?.title?.ifBlank { "Chat" } ?: "Chat",
            left = { IconTap(Icons.menu, "Chats", onClick = menu) },
            right = {
                Row {
                    if (id != null && state.artifactsOk && session != null) {
                        IconTap(Icons.file, "Pages and documents") { Phone.openArtifacts(id) }
                    }
                    if (id != null && state.files && session != null) {
                        IconTap(Icons.changes, "What changed in the folder") { Phone.openChanges(id) }
                    }
                    if (id != null && state.drives && state.unlocked && session != null) {
                        IconTap(Icons.chat, "Side chat") { Nav.pendingSide = Phone.side(id, true) to id }
                    }
                    IconTap(Icons.plus, "New chat") { Nav.open(context, null) }
                }
            },
        )
    }
    val body = Modifier.weight(1f)
    key(id) {
        if (id == null) NewChat(state, body) else Transcript(state, id, session, body.riseIn())
    }
    ChatInput(state, host, id, session)
}

@Composable
private fun NewChat(state: UiState, modifier: Modifier) {
    Column(
        modifier.fillMaxWidth().padding(Space.s8),
        verticalArrangement = Arrangement.spacedBy(Space.s3, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Box(Modifier.popIn()) { Mark(120.dp) }
        Text("What should we do?", Modifier.riseIn(wait = 80), fontSize = 24.sp, textAlign = TextAlign.Center)
        Text(
            if (state.folders.isEmpty() && state.listed) "Add a folder in routee on your PC first."
            else "Pick a folder and say what to do.",
            Modifier.riseIn(wait = 160), color = LocalColors.current.dim, fontSize = TypeScale.fsLg, textAlign = TextAlign.Center,
        )
    }
}

@Composable
private fun Transcript(state: UiState, id: String, session: SessionInfo?, modifier: Modifier) {
    val c = LocalColors.current
    // Until routee answers, [UiState.transcript] may still be another chat's.
    val entries = if (state.watching == id) state.transcript else emptyList()
    val live = if (state.watching == id) state.live else ""
    val action = remember(entries) { routee.phone.logic.resultAction(entries) }
    val vote = remember(entries) { routeVote(entries) }
    val arrivals = remember(id) { Arrivals() }
    val items = remember(entries) { chatItems(entries).also { all -> arrivals.update(all.map { it.n }) }.asReversed() }
    val asking = state.pending.filter { it.sessionId == id }
    val questioned = state.questions.filter { it.sessionId == id }
    val busy = session?.busy == true
    val list = remember(id) { LazyListState() }
    val open = remember(id) { mutableStateListOf<ULong>() }
    fun toggle(n: ULong) {
        if (!open.remove(n)) open.add(n)
    }
    val scope = rememberCoroutineScope()
    // The message of yours that's been held, for the rewind sheet; [shown] outlasts it while the sheet slides away.
    var held by remember(id) { mutableStateOf<ChatItem.You?>(null) }
    var shown by remember(id) { mutableStateOf<ChatItem.You?>(null) }
    if (held != null) shown = held
    val context = LocalContext.current

    // Stay at the newest, unless you've scrolled up to read.
    LaunchedEffect(items.firstOrNull()?.n, live.isEmpty()) {
        if (list.firstVisibleItemIndex <= 2) list.scrollToItem(0)
    }
    // Something waiting for you comes into view wherever you were.
    LaunchedEffect(asking.size, questioned.size) {
        if (asking.isNotEmpty() || questioned.isNotEmpty()) list.scrollToItem(0)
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
    val away by remember(list) { derivedStateOf { list.firstVisibleItemIndex > 2 } }

    Box(modifier.fillMaxWidth()) {
        // Reversed: index 0 is the newest, at the bottom, so older pages arrive without a jump.
        LazyColumn(
            Modifier.fillMaxSize(),
            state = list,
            reverseLayout = true,
            contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp, Alignment.Bottom),
        ) {
            items(asking, key = { "a-${it.requestId}" }) { ApprovalCard(it, state) }
            items(questioned, key = { "q-${it.requestId}" }) { QuestionCard(it) }
            if (live.isNotEmpty()) {
                item(key = "live") { Box(Modifier.riseIn()) { Reply(live) } }
            } else if (busy && asking.isEmpty() && questioned.isEmpty()) {
                item(key = "busy") { Box(Modifier.riseIn()) { Working() } }
            }
            items(items, key = { it.n.toLong() }) { item ->
                // A reply already showed as it was written.
                val fresh = remember { arrivals.take(item.n) && item !is ChatItem.Reply }
                Box(Modifier.animateItem(fadeInSpec = null, fadeOutSpec = null).riseIn(fresh)) {
                    when (item) {
                        is ChatItem.You -> Yours(item.text, if (state.files && item.ts != 0L && Nav.side == null) ({ held = item }) else null)
                        is ChatItem.Reply -> Column {
                            Reply(item.text)
                            if (vote != null && vote.first == item.n && !busy && session != null && state.routes) {
                                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    for (direction in listOf("higher", "lower")) {
                                        val voted = state.voted[vote.second]
                                        Pill(
                                            voteLabel(direction, voted),
                                            enabled = state.connected && state.unlocked && voted == null,
                                            onClick = { Phone.voteRoute(id, vote.second, direction) },
                                        )
                                    }
                                }
                            }
                            if (action != null && action.first == item.n && !busy && session != null) {
                                Pill(action.second,
                                    enabled = state.connected && state.unlocked && Composer.sending == null,
                                    onClick = {
                                        val command = "/routee-result ${item.n}"
                                        val req = Phone.sendPrompt(id, command, Composer.modes[id] ?: "auto")
                                        Composer.sending = Sending(id, req, creating = false, text = command, files = false)
                                    },
                                )
                            }
                        }
                        is ChatItem.Steps -> Steps(item, busy, item.n in open) { toggle(item.n) }
                        is ChatItem.Thought -> Thought(item.text, item.n in open) { toggle(item.n) }
                        is ChatItem.Picked -> Picked(item, item.n in open) { toggle(item.n) }
                        is ChatItem.Footer -> Text(item.text, color = c.dim, fontSize = TypeScale.fsSm)
                        is ChatItem.Problem -> Code(item.text.lines().take(8).joinToString("\n"), c.err)
                        is ChatItem.Note -> Text(item.text, color = c.dim, fontSize = TypeScale.fsMd)
                    }
                }
            }
            if (items.isEmpty() && !busy) {
                item(key = "empty") {
                    if (state.connected && state.watching == id) {
                        Text("Nothing here yet.", color = c.dim, fontSize = 14.sp)
                    } else {
                        Working("Loading")
                    }
                }
            }
        }
        StepSheet(state.step, busy)
        ChangesSheet(state.changes)
        ArtifactsSheet(state.artifacts)
        RewindSheet(
            held != null, shown?.text ?: "", shown?.n?.let { it in state.checkpoints } == true,
            rewindBlock(state.connected, state.unlocked, busy),
            copy = {
                shown?.let { context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("message", it.text)) }
            },
            close = { held = null },
        ) { choice ->
            val h = shown
            held = null
            if (h != null) Phone.rewind(id, h.n, h.ts, choice.conversation, choice.code)
        }
        JumpToNewest(away, Modifier.align(Alignment.BottomCenter).padding(bottom = Space.s2)) {
            scope.launch { list.animateScrollToItem(0) }
        }
    }
}

@Composable
private fun JumpToNewest(visible: Boolean, modifier: Modifier, onClick: () -> Unit) {
    val c = LocalColors.current
    AnimatedVisibility(visible, modifier, enter = scaleIn() + fadeIn(), exit = scaleOut() + fadeOut()) {
        val source = remember { MutableInteractionSource() }
        Box(
            Modifier
                .press(source, 0.85f)
                .size(48.dp)
                .clip(CircleShape)
                .background(c.surface)
                .border(1.dp, c.border, CircleShape)
                .clickable(source, LocalIndication.current, role = Role.Button, onClick = onClick),
            contentAlignment = Alignment.Center,
        ) { Icon(Icons.down, "Newest message", Modifier.size(22.dp)) }
    }
}

@Composable
private fun Yours(text: String, onHold: (() -> Unit)? = null) {
    val bubble = Modifier
        .widthIn(max = 300.dp)
        .clip(RoundedCornerShape(20.dp))
        .background(LocalColors.current.fill)
    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.CenterEnd) {
        if (onHold == null) {
            SelectionContainer { Text(text, bubble.padding(horizontal = 14.dp, vertical = 10.dp), fontSize = 16.sp) }
        } else {
            // Holding opens copy and rewind, so the text isn't selectable here.
            val haptic = LocalHapticFeedback.current
            Text(
                text,
                bubble
                    .combinedClickable(onLongClickLabel = "Copy or rewind", onLongClick = {
                        haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                        onHold()
                    }, onClick = {})
                    .padding(horizontal = 14.dp, vertical = 10.dp),
                fontSize = 16.sp,
            )
        }
    }
}

@Composable
internal fun Code(text: String, color: Color) = Code(AnnotatedString(text), color)

@Composable
internal fun Code(text: AnnotatedString, color: Color) {
    SelectionContainer {
        Text(
            text,
            Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(Radius.rMd))
                .background(LocalColors.current.bg)
                .border(1.dp, LocalColors.current.border, RoundedCornerShape(Radius.rMd))
                .padding(10.dp),
            color = color, fontSize = TypeScale.fsSm, fontFamily = FontFamily.Monospace,
        )
    }
}

/** Approvals that already popped, so scrolling back to one doesn't buzz again. */
private val popped = HashSet<String>()

/** One approval: what it does, its exact input, and deny or approve once. */
@Composable
fun ApprovalCard(p: PendingInfo, state: UiState, named: Boolean = false) {
    val c = LocalColors.current
    val haptic = LocalHapticFeedback.current
    val flagged = p.flags.isNotEmpty()
    val seen = p.requestId in state.seen
    val fresh = remember(p.requestId) { popped.add(p.requestId) }
    LaunchedEffect(p.requestId) { if (fresh) haptic.performHapticFeedback(HapticFeedbackType.LongPress) }
    Panel(Modifier.popIn(fresh), edge = c.accent) {
        Text(if (named) "${p.toolName} · ${p.sessionTitle}" else p.toolName, fontWeight = FontWeight.SemiBold, fontSize = TypeScale.fsLg)
        Text(p.summary, color = c.dim, fontSize = 14.sp)
        if (flagged) Text("Look first: ${p.flags.joinToString(", ")}", color = c.warn, fontSize = 14.sp)
        // The whole input: a flagged one counts as seen once this is on screen.
        Column(Modifier.animateContentSize()) {
            if (!flagged || seen) {
                Code(p.detail, c.fg)
            } else {
                Pill("Show details", Modifier.fillMaxWidth()) { Phone.lookedAt(p.requestId) }
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(Space.s2)) {
            Pill("Deny", Modifier.weight(1f), Kind.DANGER, enabled = state.connected) { Phone.decide(p.requestId, false) }
            Pill("Approve once", Modifier.weight(1f), Kind.OK, enabled = state.connected && state.unlocked && (!flagged || seen)) {
                haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                Phone.decide(p.requestId, true)
            }
        }
        if (!state.unlocked) Text("Unlock the phone to approve.", color = c.dim, fontSize = TypeScale.fsMd)
    }
}

// ---------- typing ----------

/** The box you type in, with [controls] under it. */
@Composable
private fun InputBox(text: String, onText: (String) -> Unit, controls: @Composable RowScope.() -> Unit) {
    val c = LocalColors.current
    var focused by remember { mutableStateOf(false) }
    val edge by animateColorAsState(if (focused) c.accent.copy(alpha = 0.6f) else c.border, label = "edge")
    val shape = RoundedCornerShape(28.dp)
    Column(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 10.dp, vertical = Space.s2)
            .surface(28.dp, c.surface, edge)
            .animateContentSize()
            .padding(start = Space.s2, end = 6.dp, top = 14.dp, bottom = Space.s1),
    ) {
        BasicTextField(
            value = text,
            onValueChange = onText,
            modifier = Modifier.fillMaxWidth().padding(horizontal = Space.s2).onFocusChanged { focused = it.isFocused },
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

/** Send, which turns into Stop while a turn runs. */
@Composable
private fun SendButton(stop: Boolean, enabled: Boolean, onClick: () -> Unit) {
    val c = LocalColors.current
    val source = remember { MutableInteractionSource() }
    val fill by animateColorAsState(if (enabled) c.accent else c.fill, label = "send")
    val size by animateFloatAsState(if (enabled) 1f else 0.9f, label = "ready")
    Box(
        Modifier
            .press(source, 0.8f)
            .size(48.dp)
            .clip(CircleShape)
            .clickable(source, LocalIndication.current, enabled = enabled, role = Role.Button, onClick = onClick)
            .semantics { contentDescription = if (stop) "Stop" else "Send" },
        contentAlignment = Alignment.Center,
    ) {
        Box(Modifier.size((38 * size).dp).clip(CircleShape).background(fill), contentAlignment = Alignment.Center) {
            AnimatedContent(
                stop,
                transitionSpec = { (scaleIn(initialScale = 0.3f) + fadeIn()) togetherWith (scaleOut(targetScale = 0.3f) + fadeOut()) },
                label = "icon",
            ) { stopping ->
                Icon(if (stopping) Icons.stop else Icons.send, null, Modifier.size(20.dp), tint = if (enabled) c.onAccent else c.dim)
            }
        }
    }
}

/** Fades the right edge while there's more to scroll to. */
private fun Modifier.fadeEnd(scroll: ScrollState) = graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
    .drawWithContent {
        drawContent()
        if (scroll.canScrollForward) {
            val width = 28.dp.toPx()
            drawRect(
                Brush.horizontalGradient(listOf(Color.Black, Color.Transparent), size.width - width, size.width),
                topLeft = Offset(size.width - width, 0f),
                size = Size(width, size.height),
                blendMode = BlendMode.DstIn,
            )
        }
    }

private data class Choice(val value: String?, val name: String, val note: String? = null)

/** A chip that opens a sheet of [choices]. */
@Composable
private fun Picker(title: String, label: String, choices: List<Choice>, picked: String?, icon: ImageVector? = null, onPick: (String?) -> Unit) {
    val c = LocalColors.current
    var open by remember { mutableStateOf(false) }
    val source = remember { MutableInteractionSource() }
    Row(
        Modifier
            .press(source, 0.92f)
            .clip(CircleShape)
            .clickable(source, LocalIndication.current, role = Role.DropdownList) { open = true }
            .heightIn(min = 48.dp)
            .padding(horizontal = Space.s2)
            .animateContentSize(),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) {
            Icon(icon, null, Modifier.size(16.dp), tint = c.dim)
            Spacer(Modifier.width(4.dp))
        }
        Text(label, Modifier.widthIn(max = 130.dp), color = c.dim, fontSize = TypeScale.fsMd, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
    Sheet(open, { open = false }, title) {
        choices.forEachIndexed { i, choice ->
            val current = choice.value == picked
            Row(
                Modifier
                    .fillMaxWidth()
                    .riseIn(wait = minOf(i, 8) * 25L)
                    .clickable(role = Role.Button) {
                        open = false
                        onPick(choice.value)
                    }
                    .semantics { selected = current }
                    .heightIn(min = 52.dp)
                    .padding(horizontal = 22.dp, vertical = Space.s2),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    Text(choice.name, fontSize = 16.sp)
                    choice.note?.let { Text(it, color = c.dim, fontSize = TypeScale.fsMd) }
                }
                if (current) Icon(Icons.check, null, Modifier.size(20.dp).popIn(), tint = c.accent)
            }
        }
    }
}

private fun leaf(path: String) = path.trimEnd('/', '\\').substringAfterLast('/').substringAfterLast('\\').ifEmpty { path }

@Composable
private fun Warning(text: String?, color: Color) {
    var last by remember { mutableStateOf("") }
    if (text != null) last = text
    AnimatedVisibility(text != null, enter = expandVertically() + fadeIn(), exit = shrinkVertically() + fadeOut()) {
        Text(last, Modifier.padding(horizontal = 18.dp, vertical = 2.dp), color = color, fontSize = TypeScale.fsMd)
    }
}

@Composable
private fun ChatInput(state: UiState, host: Host, id: String?, session: SessionInfo?) {
    val c = LocalColors.current
    val key = id ?: ""
    val text = Composer.drafts[key] ?: ""
    val folder = Composer.folder?.takeIf { it in state.folders }
    val busy = session?.busy == true
    // A newer routee takes a prompt while the turn runs and holds it.
    val queueing = busy && state.drives
    val files = state.attachments.filter { it.chat == key }
    val hasFiles = files.any { it.state == FileState.READY }
    val packing = files.any { it.state == FileState.READING || it.state == FileState.SENDING }
    var attaching by remember { mutableStateOf(false) }
    // Files go with a prompt that runs now: a queued one can't carry them.
    val ready = state.connected && (text.isNotBlank() || hasFiles) && !packing && Composer.sending == null &&
        (!busy || (queueing && !hasFiles)) && (if (id == null) folder != null else session != null)
    // What came off the queue unrun goes back in the box.
    LaunchedEffect(state.returned) {
        if (state.returned.isNotEmpty() && state.watching == id) {
            val back = Phone.takeReturned().joinToString("\n")
            Composer.drafts[key] = listOf(Composer.drafts[key] ?: "", back).filter { it.isNotBlank() }.joinToString("\n")
        }
    }
    val commands = if (state.drives) commandMatches(state.commands, text) else emptyList()

    // A refusal from before this chat was opened isn't about it.
    val before = remember(key) { state.done?.req }
    Warning(state.done?.takeIf { !it.ok && it.req != before }?.message, c.err)
    Warning(files.firstOrNull { it.state == FileState.FAILED }?.error, c.err)
    Warning(if (busy && hasFiles) "Files go with a prompt that runs now. Wait for this turn to finish." else null, c.warn)
    Warning(if (session != null && !session.trusted) "This folder isn't trusted: it runs read-only in plan mode." else null, c.warn)

    if (state.watching == id && state.queue.isNotEmpty()) QueueStrip(state.queue)
    CommandList(commands) { Composer.drafts[key] = "$it " }
    // What the router would pick for this draft, once typing pauses. Only a guess: the judge isn't asked.
    val routeMode = Composer.modes[key] ?: "auto"
    LaunchedEffect(text, routeMode, Composer.models[key], Composer.efforts[key], id, state.routes, state.connected) {
        if (state.routes && state.connected && estimateWanted(text)) {
            delay(ESTIMATE_DELAY_MS)
            Phone.estimateRoute(id, text.trim(), routeMode, Composer.models[key], Composer.efforts[key])
        } else {
            Phone.clearEstimate()
        }
    }
    if (estimateWanted(text) && state.routeEstimate != null) {
        Text(state.routeEstimate, Modifier.padding(horizontal = 18.dp, vertical = 2.dp), color = c.dim, fontSize = TypeScale.fsSm)
    }
    FileChips(files)
    UsageStrip(state.usage)
    AttachSheet(attaching, { attaching = false }, host)
    InputBox(text, { Composer.drafts[key] = it }) {
        // Photos and files need a routee that takes them and an unlocked phone.
        if (state.files) {
            IconTap(
                Icons.clip, "Attach a photo or file",
                enabled = state.connected && state.unlocked && !busy && files.size < MAX_FILES,
            ) { attaching = true }
        }
        val chips = rememberScrollState()
        Row(Modifier.weight(1f).fadeEnd(chips).horizontalScroll(chips), verticalAlignment = Alignment.CenterVertically) {
            if (id == null) {
                Picker("Folder", folder?.let(::leaf) ?: "Folder", state.folders.map { Choice(it, leaf(it), it) }, folder, Icons.folder) {
                    Composer.folder = it
                }
            }
            // A side chat only reads, whatever the mode.
            if (Nav.side == null) {
                val mode = Composer.modes[key] ?: "auto"
                Picker("Mode", MODES.first { it.first == mode }.second, MODES.map { Choice(it.first, it.second, it.third) }, mode) {
                    Composer.modes[key] = it ?: "auto"
                }
            }
            if (state.pcNew && state.models.isNotEmpty()) {
                val model = Composer.models[key]
                val picked = state.models.firstOrNull { it.id == model }
                Picker(
                    "Model",
                    picked?.alias ?: model ?: "Auto model",
                    listOf(Choice(null, "Auto model", "routee picks for each prompt")) + state.models.map { Choice(it.id, it.alias) },
                    model,
                ) { chosen ->
                    if (chosen == null) Composer.models.remove(key) else Composer.models[key] = chosen
                    val offered = state.models.firstOrNull { it.id == chosen }?.efforts
                    if (offered != null && Composer.efforts[key] !in offered) Composer.efforts.remove(key)
                }
                val efforts = picked?.efforts ?: listOf("low", "medium", "high", "xhigh", "max")
                Picker(
                    "Effort",
                    Composer.efforts[key] ?: "Auto effort",
                    listOf(Choice(null, "Auto effort")) + efforts.map { Choice(it, it) },
                    Composer.efforts[key],
                ) { chosen ->
                    if (chosen == null) Composer.efforts.remove(key) else Composer.efforts[key] = chosen
                }
            }
        }
        val stop = busy && id != null && !(queueing && text.isNotBlank())
        SendButton(stop, if (stop) state.connected else ready) {
            val prompt = text.trim()
            if (stop && id != null) {
                Phone.stopTurn(id)
            } else if (id != null) {
                Composer.send(id, key, prompt)
            } else if (folder != null) {
                Composer.sending = Sending(key, Phone.newSession(folder), creating = true, text = prompt)
            }
        }
    }
}

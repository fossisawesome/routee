package routee.phone.ui

import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.ui.draw.rotate
import kotlinx.coroutines.delay
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import routee.phone.Notifier
import routee.phone.OpenStep
import routee.phone.Attachment
import routee.phone.ArtifactsView
import routee.phone.ChangesView
import routee.phone.Phone
import routee.phone.SecureStore
import routee.phone.logic.needsYou
import routee.phone.logic.sections
import routee.phone.logic.projects
import uniffi.routee_phone.EntryInfo
import uniffi.routee_phone.Message
import uniffi.routee_phone.ModelInfo
import uniffi.routee_phone.PendingInfo
import uniffi.routee_phone.QuestionItemInfo
import uniffi.routee_phone.SessionInfo
import uniffi.routee_phone.TokenSourceInfo
import uniffi.routee_phone.UsageTabInfo

/** What the screens draw: a copy of [Phone]'s state, taken each time it changes. */
data class UiState(
    val connected: Boolean,
    val status: String,
    val unlocked: Boolean,
    val pcNew: Boolean,
    val listed: Boolean,
    val sessions: List<SessionInfo>,
    val folders: List<String>,
    val pending: List<PendingInfo>,
    val seen: Set<String>,
    val models: List<ModelInfo>,
    val usage: List<UsageTabInfo>,
    val tokens: List<TokenSourceInfo>,
    val watching: String?,
    val transcript: List<EntryInfo>,
    val atStart: Boolean,
    val live: String,
    val step: OpenStep?,
    /** routee takes queueing, pinning, searching and side chats. */
    val drives: Boolean,
    val commands: List<String>,
    val queue: List<String>,
    val returned: List<String>,
    val found: List<String>,
    val foundFor: String,
    /** routee takes files with a prompt, rewinds and shows a folder's changes. */
    val files: Boolean,
    val attachments: List<Attachment>,
    val checkpoints: Set<ULong>,
    val changes: ChangesView?,
    /** routee shows a chat's pages and documents. */
    val artifactsOk: Boolean,
    val artifacts: ArtifactsView?,
    val done: Message.Done?,
    /** Questions agents wait on; the one the sheet shows; those it has popped up for. */
    val questions: List<QuestionItemInfo> = emptyList(),
    val questionOpen: String? = null,
    val questionsShown: Set<String> = emptySet(),
    /** routee takes route votes and previews; the preview for the draft, if it sent one; votes it took. */
    val routes: Boolean = false,
    val routeEstimate: String? = null,
    val voted: Map<String, String> = emptyMap(),
)

private fun snapshot() = UiState(
    Phone.link != null, Phone.status, Phone.isUnlocked(), Phone.pcNew, Phone.listed,
    Phone.sessions, Phone.folders, Phone.pending, Phone.pendingSeen.toSet(), Phone.models, Phone.usage, Phone.tokens, Phone.watching,
    Phone.transcript.toList(), Phone.atStart, Phone.live, Phone.step,
    Phone.drives, Phone.commands, Phone.queue, Phone.returned, Phone.found, Phone.foundFor,
    Phone.files, Phone.attachments, Phone.checkpoints, Phone.changes, Phone.artifactsOk, Phone.artifacts, Phone.lastDone,
    Phone.questions, Phone.questionOpen, Phone.questionsShown.toSet(),
    Phone.routes, Phone.routeEstimate, Phone.voted,
)

@Composable
private fun phoneState(): UiState {
    var state by remember { mutableStateOf(snapshot()) }
    DisposableEffect(Unit) {
        val changed = { state = snapshot() }
        Phone.watch(changed)
        changed()
        onDispose { Phone.unwatch(changed) }
    }
    return state
}

enum class Route { CHAT, SETTINGS }

/** Where the app is. Outlives the activity, so a recreation comes back to the same place. */
object Nav {
    private const val PREFS = "routee_ui"
    var route by mutableStateOf(Route.CHAT)
    /** The open chat; null is a new one. */
    var chat by mutableStateOf<String?>(null)
        private set
    /** When the open chat is a side chat: the chat it sits beside. */
    var side by mutableStateOf<String?>(null)
        private set
    /** A side chat asked for: the request, and the chat it is beside. */
    var pendingSide: Pair<ULong, String>? = null
    /** The open chat came from last time and may be gone. */
    var unchecked = false
    private var restored = false

    fun restore(context: Context) {
        if (restored) return
        restored = true
        chat = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString("chat", null)
        unchecked = chat != null
    }

    /** A side chat isn't remembered: they're gone at the next start. */
    fun openSide(sideId: String, parent: String) {
        chat = sideId
        side = parent
        unchecked = false
        route = Route.CHAT
        Phone.watchSession(sideId)
    }

    fun open(context: Context, id: String?) {
        side = null
        chat = id
        unchecked = false
        route = Route.CHAT
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putString("chat", id).apply()
        if (id != null) Notifier.cancel(context, id)
        Phone.watchSession(id)
    }
}

/** A send on its way: the box keeps its text until routee takes it. */
data class Sending(val key: String, val req: ULong, val creating: Boolean, val text: String, val files: Boolean = false)

/** What's typed and picked, kept apart for each chat (the key "" is the new one). */
object Composer {
    val drafts = mutableStateMapOf<String, String>()
    val modes = mutableStateMapOf<String, String>()
    val models = mutableStateMapOf<String, String>()
    val efforts = mutableStateMapOf<String, String>()
    /** The folder picked for the new chat. */
    var folder by mutableStateOf<String?>(null)
    var sending by mutableStateOf<Sending?>(null)

    fun clear() {
        drafts.clear()
        modes.clear()
        models.clear()
        efforts.clear()
        folder = null
        sending = null
    }

    fun send(id: String, key: String, text: String) {
        val files = Phone.readyFiles(key)
        // Only files: the prompt says what to do with them.
        val prompt = text.ifBlank { if (files.size == 1) "Look at the attached file." else "Look at the attached files." }
        val req = Phone.sendPrompt(id, prompt, modes[key] ?: "auto", models[key], efforts[key], files)
        sending = Sending(key, req, creating = false, text = text, files = files.isNotEmpty())
    }
}

/** Carries a send through: a new chat is made first, then the prompt goes to it, once. */
@Composable
private fun FollowSends(state: UiState) {
    val context = LocalContext.current
    LaunchedEffect(state.done, state.connected) {
        val asked = Nav.pendingSide
        val answer = state.done
        if (asked != null && answer != null && answer.req == asked.first) {
            Nav.pendingSide = null
            val sideId = answer.sessionId
            if (answer.ok && sideId != null) Nav.openSide(sideId, asked.second)
        }
        val s = Composer.sending ?: return@LaunchedEffect
        val done = state.done
        if (!state.connected || (done != null && done.req > s.req)) {
            Composer.sending = null
            return@LaunchedEffect
        }
        if (done == null || done.req != s.req) return@LaunchedEffect
        Composer.sending = null
        val id = done.sessionId
        if (!done.ok) return@LaunchedEffect
        if (s.creating && id != null) {
            // The new chat takes over what was typed and picked for it.
            for (map in listOf(Composer.drafts, Composer.modes, Composer.models, Composer.efforts)) {
                map.remove(s.key)?.let { map[id] = it }
            }
            Composer.folder = null
            Phone.moveFiles(s.key, id)
            Nav.open(context, id)
            Composer.send(id, id, s.text)
        } else {
            if (Composer.drafts[s.key]?.trim() == s.text) Composer.drafts.remove(s.key)
            // routee has the files now and drops them after the turn.
            if (s.files) Phone.sentFiles(s.key)
        }
    }
}

/** A chat that's gone (deleted here or at the PC) gives way to a new one. */
@Composable
private fun DropMissingChat(state: UiState) {
    val context = LocalContext.current
    val id = Nav.chat
    var known by remember(id) { mutableStateOf(false) }
    LaunchedEffect(id, state.sessions, state.listed) {
        if (id == null) return@LaunchedEffect
        if (state.sessions.any { it.id == id }) {
            known = true
            Nav.unchecked = false
        } else if (state.listed && (known || Nav.unchecked)) {
            Nav.open(context, null)
        }
    }
}

@Composable
fun App(saved: SecureStore.Saved?, host: Host) {
    RouteeTheme {
        SheetHost {
            if (saved == null) {
                Box(Modifier.fillMaxSize().safeDrawingPadding()) { Setup(host) }
            } else {
                Paired(saved, host)
            }
        }
    }
}

@Composable
private fun Paired(saved: SecureStore.Saved, host: Host) {
    val state = phoneState()
    val handle = rememberDrawerHandle()
    val chats = rememberLazyListState()
    val focus = LocalFocusManager.current
    FollowSends(state)
    DropMissingChat(state)

    val menu: () -> Unit = {
        focus.clearFocus()
        handle.open()
    }
    // Before the drawer, so an open drawer takes the back gesture first.
    BackHandler(enabled = Nav.route != Route.CHAT) { Nav.route = Route.CHAT }

    PushDrawer(handle, drawer = { Drawer(state, chats) { handle.close() } }) {
        Column(Modifier.fillMaxSize().safeDrawingPadding()) {
            AnimatedVisibility(!state.connected, enter = expandVertically() + fadeIn(), exit = shrinkVertically() + fadeOut()) {
                Offline(state.status)
            }
            AnimatedContent(
                Nav.route,
                Modifier.weight(1f),
                transitionSpec = {
                    val way = if (targetState == Route.CHAT) -1 else 1
                    (slideInHorizontally { way * it / 4 } + fadeIn()) togetherWith (slideOutHorizontally { -way * it / 4 } + fadeOut())
                },
                label = "screen",
            ) { route ->
                Column(Modifier.fillMaxSize()) {
                    when (route) {
                        Route.CHAT -> ChatScreen(state, host, menu)
                        Route.SETTINGS -> SettingsScreen(saved, state, host, menu)
                    }
                }
            }
        }
    }
    // Over every screen, as the desktop's popup is.
    QuestionSheet(state)
}

@Composable
private fun Offline(status: String) {
    Row(
        Modifier.fillMaxWidth().background(LocalColors.current.fill).padding(horizontal = Space.s4, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Dots(12.dp)
        Spacer(Modifier.width(10.dp))
        Text(
            status.replaceFirstChar { it.uppercase() },
            fontSize = TypeScale.fsMd, color = LocalColors.current.dim, maxLines = 2, overflow = TextOverflow.Ellipsis,
        )
    }
}

// ---------- the drawer ----------

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Drawer(state: UiState, list: LazyListState, close: () -> Unit) {
    val context = LocalContext.current
    val haptic = LocalHapticFeedback.current
    val c = LocalColors.current
    var query by remember { mutableStateOf("") }
    var held by remember { mutableStateOf<SessionInfo?>(null) }
    var holding by remember { mutableStateOf(false) }
    val waiting = needsYou(state.sessions.filter { !it.archived }, state.pending)
    val parts = sections(state.sessions, query, if (state.foundFor.trim() == query.trim()) state.found else emptyList())
    var showArchived by remember { mutableStateOf(false) }
    // Ask routee what the chats say, once typing stops.
    LaunchedEffect(query) {
        if (state.drives && query.trim().length >= 2) {
            delay(300)
            Phone.search(query.trim())
        }
    }
    val open: (String?) -> Unit = {
        Nav.open(context, it)
        query = ""
        close()
    }

    @Composable
    fun chatRow(s: SessionInfo, modifier: Modifier) {
        val note = when {
            s.status == "waiting" -> "needs you" to c.accent
            s.status == "question" -> "question" to c.accent
            s.busy -> "running" to c.accent
            s.status == "error" -> "failed" to c.err
            else -> age(s.updated) to c.dim
        }
        val current = Nav.route == Route.CHAT && s.id == Nav.chat
        val fill by animateColorAsState(if (current) c.fill else Color.Transparent, label = "row")
        Row(
            modifier
                .fillMaxWidth()
                .padding(horizontal = Space.s2)
                .clip(RoundedCornerShape(14.dp))
                .background(fill)
                .combinedClickable(
                    onLongClick = {
                        if (state.pcNew) {
                            haptic.performHapticFeedback(HapticFeedbackType.LongPress)
                            held = s
                            holding = true
                        }
                    },
                    onClick = { open(s.id) },
                )
                .heightIn(min = 48.dp)
                .padding(horizontal = Space.s3),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(s.title.ifBlank { "Chat" }, Modifier.weight(1f), fontSize = TypeScale.fsLg, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Spacer(Modifier.width(8.dp))
            if (s.busy && s.status != "waiting") {
                Dots(12.dp)
                Spacer(Modifier.width(6.dp))
            }
            Text(note.first, fontSize = TypeScale.fsSm, color = note.second, maxLines = 1)
        }
    }

    Column(Modifier.fillMaxSize().safeDrawingPadding()) {
        Field(query, { query = it }, "Search chats", Modifier.fillMaxWidth().padding(horizontal = Space.s3, vertical = Space.s2), Icons.search)
        DrawerRow(Icons.plus, "New chat", Modifier.fillMaxWidth()) { open(null) }
        LazyColumn(Modifier.weight(1f), state = list) {
            if (waiting.isNotEmpty() && query.isBlank()) {
                item(key = "needs") { Heading("Needs you (${waiting.size})") }
                items(waiting, key = { "w-${it.id}" }) { chatRow(it, Modifier.animateItem()) }
            }
            if (parts.pinned.isNotEmpty()) {
                item(key = "pinned") { Heading("Pinned") }
                items(parts.pinned, key = { "k-${it.id}" }) { chatRow(it, Modifier.animateItem()) }
            }
            for ((name, found) in parts.projects) {
                item(key = "p-$name") { Heading(name) }
                items(found, key = { it.id }) { chatRow(it, Modifier.animateItem()) }
            }
            if (parts.inside.isNotEmpty()) {
                item(key = "inside") { Heading("In chats") }
                items(parts.inside, key = { "i-${it.id}" }) { chatRow(it, Modifier.animateItem()) }
            }
            if (parts.archived.isNotEmpty()) {
                val open = showArchived || query.isNotBlank()
                item(key = "archived") { FoldHeading("Archived (${parts.archived.size})", open) { showArchived = !showArchived } }
                if (open) items(parts.archived, key = { "z-${it.id}" }) { chatRow(it, Modifier.animateItem()) }
            }
            if (state.sessions.isEmpty()) {
                item {
                    Text(
                        if (state.listed) "No chats yet" else "Waiting for your PC",
                        Modifier.padding(20.dp), color = c.dim, fontSize = 14.sp,
                    )
                }
            }
        }
        Box(Modifier.fillMaxWidth().height(1.dp).background(c.border))
        Row(Modifier.fillMaxWidth().padding(vertical = Space.s1)) {
            DrawerRow(Icons.settings, "Settings", Modifier.weight(1f)) {
                Nav.route = Route.SETTINGS
                close()
            }
        }
    }

    ChatMenu(held, holding, state) { holding = false }
}

@Composable
private fun DrawerRow(icon: ImageVector, label: String, modifier: Modifier, onClick: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    Row(
        modifier
            .press(source, 0.97f)
            .padding(horizontal = Space.s2)
            .clip(RoundedCornerShape(14.dp))
            .clickable(source, LocalIndication.current, role = Role.Button, onClick = onClick)
            .heightIn(min = 52.dp)
            .padding(horizontal = Space.s3),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(icon, null, Modifier.size(20.dp))
        Spacer(Modifier.width(14.dp))
        Text(label, fontSize = TypeScale.fsLg, maxLines = 1)
    }
}

@Composable
private fun FoldHeading(text: String, open: Boolean, toggle: () -> Unit) {
    val turn by animateFloatAsState(if (open) 90f else 0f, label = "chevron")
    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = toggle).heightIn(min = 48.dp).padding(horizontal = 20.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(text, Modifier.weight(1f), fontSize = TypeScale.fsSm, color = LocalColors.current.dim, maxLines = 1)
        Icon(Icons.chevron, null, Modifier.size(16.dp).rotate(turn), tint = LocalColors.current.dim)
    }
}

@Composable
private fun Heading(text: String) {
    Text(
        text, Modifier.padding(start = 20.dp, top = 14.dp, bottom = Space.s1, end = 20.dp),
        fontSize = TypeScale.fsSm, color = LocalColors.current.dim, maxLines = 1, overflow = TextOverflow.Ellipsis,
    )
}

/** Rename or delete, after a long press. Delete asks first. */
@Composable
private fun ChatMenu(chat: SessionInfo?, visible: Boolean, state: UiState, close: () -> Unit) {
    var title by remember { mutableStateOf("") }
    var deleting by remember { mutableStateOf(false) }
    // Fresh each time it opens.
    LaunchedEffect(visible, chat?.id) {
        if (visible) {
            title = chat?.title ?: ""
            deleting = false
        }
    }
    Sheet(visible, close, if (deleting) "Delete this chat?" else "Chat") {
        Column(
            Modifier.fillMaxWidth().animateContentSize().padding(horizontal = 18.dp, vertical = 6.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            if (deleting) {
                Text("\"${chat?.title}\" and its transcript are removed from your PC.", fontSize = TypeScale.fsLg)
                Pill("Delete", Modifier.fillMaxWidth(), Kind.END) {
                    chat?.let { Phone.delete(it.id) }
                    close()
                }
                Pill("Cancel", Modifier.fillMaxWidth()) { deleting = false }
            } else {
                Field(title, { title = it.take(120) }, "Name", Modifier.fillMaxWidth(), Icons.pencil)
                Pill("Rename", Modifier.fillMaxWidth(), Kind.SOLID, enabled = title.isNotBlank()) {
                    chat?.let { Phone.rename(it.id, title.trim()) }
                    close()
                }
                if (state.drives && chat != null) {
                    Pill(if (chat.pinned) "Unpin" else "Pin", Modifier.fillMaxWidth(), enabled = state.unlocked && !chat.archived) {
                        Phone.mark(chat.id, !chat.pinned, false)
                        close()
                    }
                    Pill(if (chat.archived) "Move back" else "Put away", Modifier.fillMaxWidth(), enabled = state.unlocked) {
                        Phone.mark(chat.id, false, !chat.archived)
                        close()
                    }
                    if (!state.unlocked) Text("Unlock your phone to pin or put away.", fontSize = TypeScale.fsMd, color = LocalColors.current.dim)
                }
                Pill("Delete", Modifier.fillMaxWidth(), Kind.DANGER) { deleting = true }
            }
        }
    }
}

private fun age(updated: Long): String {
    val s = System.currentTimeMillis() / 1000 - updated
    return when {
        s < 60 -> "now"
        s < 3600 -> "${s / 60}m"
        s < 86400 -> "${s / 3600}h"
        else -> "${s / 86400}d"
    }
}

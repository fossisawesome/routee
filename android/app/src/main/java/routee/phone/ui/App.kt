package routee.phone.ui

import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDrawerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.launch
import routee.phone.Notifier
import routee.phone.Phone
import routee.phone.SecureStore
import routee.phone.logic.needsYou
import routee.phone.logic.projects
import uniffi.routee_phone.EntryInfo
import uniffi.routee_phone.Message
import uniffi.routee_phone.ModelInfo
import uniffi.routee_phone.PendingInfo
import uniffi.routee_phone.SessionInfo

/** What the screens draw: a copy of [Phone]'s state, taken each time it changes. */
data class UiState(
    val connected: Boolean,
    val status: String,
    val unlocked: Boolean,
    val pcNew: Boolean,
    val inCall: Boolean,
    val listed: Boolean,
    val sessions: List<SessionInfo>,
    val folders: List<String>,
    val pending: List<PendingInfo>,
    val seen: Set<String>,
    val models: List<ModelInfo>,
    val watching: String?,
    val transcript: List<EntryInfo>,
    val atStart: Boolean,
    val live: String,
    val chat: List<Pair<Boolean, String>>,
    val done: Message.Done?,
)

private fun snapshot() = UiState(
    Phone.link != null, Phone.status, Phone.isUnlocked(), Phone.pcNew, Phone.callState != Phone.CallState.NONE, Phone.listed,
    Phone.sessions, Phone.folders, Phone.pending, Phone.pendingSeen.toSet(), Phone.models, Phone.watching,
    Phone.transcript.toList(), Phone.atStart, Phone.live, Phone.chat.toList(), Phone.lastDone,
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

enum class Route { CHAT, ASSISTANT, SETTINGS }

/** Where the app is. Outlives the activity, so a recreation comes back to the same place. */
object Nav {
    private const val PREFS = "routee_ui"
    var route by mutableStateOf(Route.CHAT)
    /** The open chat; null is a new one. */
    var chat by mutableStateOf<String?>(null)
        private set
    /** The open chat came from last time and may be gone. */
    var unchecked = false
    private var restored = false

    fun restore(context: Context) {
        if (restored) return
        restored = true
        chat = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString("chat", null)
        unchecked = chat != null
    }

    fun open(context: Context, id: String?) {
        chat = id
        unchecked = false
        route = Route.CHAT
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putString("chat", id).apply()
        if (id != null) Notifier.cancel(context, id)
        Phone.watchSession(id)
    }
}

/** A send on its way: the box keeps its text until routee takes it. */
data class Sending(val key: String, val req: ULong, val creating: Boolean, val text: String)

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
        val req = Phone.sendPrompt(id, text, modes[key] ?: "default", models[key], efforts[key])
        sending = Sending(key, req, creating = false, text = text)
    }
}

/** Carries a send through: a new chat is made first, then the prompt goes to it, once. */
@Composable
private fun FollowSends(state: UiState) {
    val context = LocalContext.current
    LaunchedEffect(state.done, state.connected) {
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
            Nav.open(context, id)
            Composer.send(id, id, s.text)
        } else if (Composer.drafts[s.key]?.trim() == s.text) {
            Composer.drafts.remove(s.key)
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
        Surface(Modifier.fillMaxSize()) {
            if (saved == null) {
                Box(Modifier.safeDrawingPadding()) { Setup(host) }
            } else {
                Paired(saved, host)
            }
        }
    }
}

@Composable
private fun Paired(saved: SecureStore.Saved, host: Host) {
    val state = phoneState()
    val drawer = rememberDrawerState(DrawerValue.Closed)
    val scope = rememberCoroutineScope()
    val focus = LocalFocusManager.current
    FollowSends(state)
    DropMissingChat(state)

    val close: () -> Unit = { scope.launch { drawer.close() } }
    val menu: () -> Unit = {
        focus.clearFocus()
        scope.launch { drawer.open() }
    }
    BackHandler(enabled = drawer.isOpen || Nav.route != Route.CHAT) {
        if (drawer.isOpen) close() else Nav.route = Route.CHAT
    }

    ModalNavigationDrawer(
        drawerState = drawer,
        drawerContent = {
            ModalDrawerSheet(Modifier.width(300.dp), drawerContainerColor = LocalColors.current.surface) {
                Drawer(state, close)
            }
        },
    ) {
        Column(Modifier.fillMaxSize().safeDrawingPadding()) {
            if (!state.connected) Offline(state.status)
            when (Nav.route) {
                Route.CHAT -> ChatScreen(state, host, menu)
                Route.ASSISTANT -> AssistantScreen(state, host, menu)
                Route.SETTINGS -> SettingsScreen(saved, state, host, menu)
            }
        }
    }
}

@Composable
private fun Offline(status: String) {
    Text(
        status.replaceFirstChar { it.uppercase() },
        Modifier.fillMaxWidth().background(LocalColors.current.fill).padding(horizontal = 16.dp, vertical = 6.dp),
        fontSize = 13.sp,
        color = LocalColors.current.dim,
        maxLines = 2,
        overflow = TextOverflow.Ellipsis,
    )
}

// ---------- the drawer ----------

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Drawer(state: UiState, close: () -> Unit) {
    val context = LocalContext.current
    val c = LocalColors.current
    var query by remember { mutableStateOf("") }
    var held by remember { mutableStateOf<SessionInfo?>(null) }
    val waiting = needsYou(state.sessions, state.pending)
    val open: (String?) -> Unit = {
        Nav.open(context, it)
        query = ""
        close()
    }

    @Composable
    fun chatRow(s: SessionInfo) {
        val note = when {
            s.status == "waiting" -> "needs you" to c.accent
            s.status == "question" -> "question" to c.accent
            s.busy -> "running" to c.accent
            s.status == "error" -> "failed" to c.err
            else -> age(s.updated) to c.dim
        }
        Row(
            Modifier
                .fillMaxWidth()
                .background(if (Nav.route == Route.CHAT && s.id == Nav.chat) c.fill else c.surface)
                .combinedClickable(onLongClick = { if (state.pcNew) held = s }, onClick = { open(s.id) })
                .heightIn(min = 46.dp)
                .padding(start = 24.dp, end = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(s.title.ifBlank { "Chat" }, Modifier.weight(1f), fontSize = 15.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Spacer(Modifier.width(8.dp))
            Text(note.first, fontSize = 12.sp, color = note.second, maxLines = 1)
        }
    }

    Column(Modifier.fillMaxSize()) {
        DrawerRow(Icons.plus, "New chat") { open(null) }
        OutlinedTextField(
            query, { query = it },
            Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp),
            placeholder = { Text("Search") },
            leadingIcon = { Icon(Icons.search, null, Modifier.size(18.dp)) },
            singleLine = true,
        )
        LazyColumn(Modifier.weight(1f)) {
            if (waiting.isNotEmpty() && query.isBlank()) {
                item { Heading("Needs you (${waiting.size})") }
                items(waiting, key = { "w-${it.id}" }) { chatRow(it) }
            }
            for ((name, chats) in projects(state.sessions, query)) {
                item(key = "p-$name") { Heading(name) }
                items(chats, key = { it.id }) { chatRow(it) }
            }
            if (state.sessions.isEmpty()) {
                item {
                    Text(
                        if (state.listed) "No chats yet" else "Waiting for your PC",
                        Modifier.padding(16.dp), color = c.dim, fontSize = 14.sp,
                    )
                }
            }
        }
        HorizontalDivider()
        DrawerRow(Icons.chat, "Assistant") {
            Nav.route = Route.ASSISTANT
            close()
        }
        DrawerRow(Icons.settings, "Settings") {
            Nav.route = Route.SETTINGS
            close()
        }
    }

    held?.let { ChatMenu(it) { held = null } }
}

@Composable
private fun DrawerRow(icon: ImageVector, label: String, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clickable(onClick = onClick).heightIn(min = 52.dp).padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(icon, null, Modifier.size(20.dp))
        Spacer(Modifier.width(14.dp))
        Text(label, fontSize = 15.sp)
    }
}

@Composable
private fun Heading(text: String) {
    Text(
        text, Modifier.padding(start = 16.dp, top = 14.dp, bottom = 4.dp, end = 16.dp),
        fontSize = 12.sp, color = LocalColors.current.dim, maxLines = 1, overflow = TextOverflow.Ellipsis,
    )
}

/** Rename or delete, after a long press. Delete asks first. */
@Composable
private fun ChatMenu(chat: SessionInfo, close: () -> Unit) {
    var title by remember { mutableStateOf(chat.title) }
    var deleting by remember { mutableStateOf(false) }
    AlertDialog(
        onDismissRequest = close,
        title = { Text(if (deleting) "Delete this chat?" else "Chat") },
        text = {
            if (deleting) {
                Text("\"${chat.title}\" and its transcript are removed from your PC.")
            } else {
                OutlinedTextField(title, { title = it.take(120) }, label = { Text("Name") }, singleLine = true)
            }
        },
        confirmButton = {
            TextButton(onClick = {
                if (deleting) Phone.delete(chat.id) else if (title.isNotBlank()) Phone.rename(chat.id, title.trim())
                close()
            }) { Text(if (deleting) "Delete" else "Rename") }
        },
        dismissButton = {
            Row {
                if (!deleting) {
                    TextButton(onClick = { deleting = true }) { Text("Delete", color = LocalColors.current.err) }
                }
                TextButton(onClick = close) { Text("Cancel") }
            }
        },
    )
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

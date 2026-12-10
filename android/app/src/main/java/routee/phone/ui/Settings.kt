package routee.phone.ui

import routee.phone.UiStyle
import routee.phone.logic.Look
import androidx.compose.ui.platform.LocalContext
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import routee.phone.SecureStore
import uniffi.routee_phone.relayHost

/** What only the activity can do, and what it knows about this phone. */
interface Host {
    val notifications: Boolean
    fun scan()
    /** Android's photo picker, then the photos go to the open chat's box. */
    fun pickPhoto()
    /** The camera, asking for its permission first. */
    fun takePhoto()
    /** Android's file picker. */
    fun pickFile()
    fun allow()
    fun appSettings()
    fun forget()
}

@Composable
private fun Section(title: String, content: @Composable () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(title, Modifier.padding(start = Space.s1), color = LocalColors.current.dim, fontSize = TypeScale.fsMd)
        Panel { content() }
    }
}

@Composable
private fun Fact(name: String, value: String) {
    Row {
        Text(name, Modifier.width(110.dp), color = LocalColors.current.dim, fontSize = 14.sp)
        Text(value, fontSize = 14.sp)
    }
}

@Composable
fun ColumnScope.SettingsScreen(saved: SecureStore.Saved, state: UiState, host: Host, menu: () -> Unit) {
    val c = LocalColors.current
    var forgetting by remember { mutableStateOf(false) }
    TopBar("Settings", left = { IconTap(Icons.menu, "Chats", onClick = menu) })
    Column(
        Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.s3, vertical = Space.s2),
        verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        Section("Connection") {
            val lost = state.status.contains("no longer knows")
            Text(
                if (state.connected) "Connected" else state.status.replaceFirstChar { it.uppercase() },
                color = if (state.connected) c.ok else if (lost) c.err else c.fg,
            )
            Fact("PC", saved.pcName)
            val relay = saved.credentials.relay
            if (relay != null) Fact("Relay", relayHost(relay)) else Fact("Port", saved.credentials.port.toString())
            Fact("Key", saved.credentials.serverFingerprint.take(16).chunked(4).joinToString(" ") + " …")
            if (lost) Pill("Pair again", Modifier.fillMaxWidth(), Kind.SOLID) { host.scan() }
        }
        Section("Notifications") {
            Fact("Notifications", if (host.notifications) "Allowed" else "Off: routee can't tell you when a chat needs you")
            if (!host.notifications) Pill("Allow", Modifier.fillMaxWidth(), Kind.SOLID) { host.allow() }
            Pill("Android settings for routee", Modifier.fillMaxWidth()) { host.appSettings() }
        }
        Section("Interface") {
            val look = UiStyle.look
            val context = LocalContext.current
            Row(horizontalArrangement = Arrangement.spacedBy(Space.s2)) {
                Pill("Routee", Modifier.weight(1f), if (look == Look.ROUTEE) Kind.SOLID else Kind.QUIET) { UiStyle.set(context, Look.ROUTEE) }
                Pill("Glass", Modifier.weight(1f), if (look == Look.GLASS) Kind.SOLID else Kind.QUIET) { UiStyle.set(context, Look.GLASS) }
            }
            Text("Glass bends and blurs what is behind it. Needs Android 13 for the full effect.", color = c.dim, fontSize = 14.sp)
        }
        Section("This phone") {
            Fact("Name", "${android.os.Build.MANUFACTURER} ${android.os.Build.MODEL}".trim())
        }
        Section("How approvals work") {
            for (line in listOf(
                "One tap approves while this phone is unlocked, and only once.",
                "Standing rules (always allow) are only made at the PC.",
            )) {
                Text(line, color = c.dim, fontSize = 14.sp)
            }
        }
        if (!forgetting) {
            Pill("Forget this PC", Modifier.fillMaxWidth(), Kind.DANGER) { forgetting = true }
        } else {
            Panel(edge = c.err) {
                Text("Forget this PC?", fontWeight = FontWeight.SemiBold)
                Text("The phone deletes its key and stops connecting. Revoke it in routee as well.", fontSize = 14.sp)
                Row(horizontalArrangement = Arrangement.spacedBy(Space.s2)) {
                    Pill("Cancel", Modifier.weight(1f)) { forgetting = false }
                    Pill("Forget", Modifier.weight(1f), Kind.DANGER) { host.forget() }
                }
            }
        }
    }
}

/** Not paired yet. */
@Composable
fun Setup(host: Host) {
    val c = LocalColors.current
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(Space.s6),
        verticalArrangement = Arrangement.spacedBy(20.dp),
    ) {
        Text("Pair with routee", fontSize = 26.sp, fontWeight = FontWeight.SemiBold)
        listOf(
            "On your PC, open routee's Settings, then Phone, and turn calls on",
            "Press Show pairing code",
            "Scan it with this phone",
        ).forEachIndexed { i, step ->
            Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                Text("${i + 1}", color = c.accent, fontSize = 18.sp)
                Text(step, fontSize = 16.sp)
            }
        }
        Pill("Scan pairing code", Modifier.fillMaxWidth(), Kind.SOLID) { host.scan() }
    }
}

package routee.phone

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.view.View
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import uniffi.routee_phone.relayHost

/**
 * Home: the link to routee, its sessions and approvals, the assistant chat, "call routee",
 * routee as a contact, permissions, forgetting the PC.
 */
class MainActivity : ComponentActivity() {
    private lateinit var screen: Screen
    private val refresh = { render() }
    /** What the screen was last built from: it's only rebuilt when this changes. */
    private var shownFor: List<Any?>? = null
    /** Read when the screen starts and after adding, not on every change (it's a contacts query). */
    private var contactAdded = false
    /** "forget this pc" was pressed once: the box asks to confirm. */
    private var confirmingForget = false
    /** Asked once this session already, so a refusal leads to Settings instead. */
    private var askedContacts = false

    private val askPermissions = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        render(force = true)
    }

    private val askContacts = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        if (RouteeContact.canWrite(this)) RouteeContact.add(this)
        contactAdded = RouteeContact.isAdded(this)
        render(force = true)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        screen = Screen(this, "phone")
        askForPermissions()
    }

    override fun onStart() {
        super.onStart()
        Phone.watch(refresh)
        Phone.subscribe(true)
        // Starting from the foreground always works; the service is a no-op if it's running.
        if (SecureStore(this).load() != null) LinkService.start(this)
        contactAdded = RouteeContact.isAdded(this)
        render(force = true)
    }

    override fun onStop() {
        Phone.unwatch(refresh)
        Phone.subscribe(false)
        confirmingForget = false
        super.onStop()
    }

    private fun granted(p: String) = checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED

    private fun missingPermissions() = buildList {
        add(Manifest.permission.RECORD_AUDIO)
        if (Build.VERSION.SDK_INT >= 33) add(Manifest.permission.POST_NOTIFICATIONS)
    }.filter { !granted(it) }

    private fun askForPermissions() {
        val wanted = missingPermissions()
        if (wanted.isNotEmpty()) askPermissions.launch(wanted.toTypedArray())
    }

    private fun openAppSettings() {
        startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
    }

    // ---------- render ----------

    private fun render(force: Boolean = false) {
        val saved = SecureStore(this).load()
        // Phone state changes for many reasons; rebuild only when something shown here changed,
        // so a press isn't lost to a rebuild.
        val key = listOf(
            saved?.pcName, Phone.link != null, Phone.status, Phone.callState, confirmingForget, contactAdded, missingPermissions(),
            Phone.sessions.count { it.busy }, Phone.sessions.size, Phone.pending.size,
        )
        if (!force && key == shownFor) return
        shownFor = key
        screen.body.removeAllViews()
        screen.actions.removeAllViews()

        if (saved == null) unpaired() else paired(saved)
        thisPhone()
        about()
        if (saved != null) forget()
    }

    private fun linkLine(): Pair<CharSequence, Int> {
        val s = Phone.status
        return when {
            Phone.link != null -> "● connected" to Palette.ok
            s.startsWith("connecting") -> "○ $s" to Palette.accent
            s.contains("no longer knows") -> "✗ $s" to Palette.err
            s.startsWith("routee is offline") -> "○ $s" to Palette.err
            else -> "○ $s" to Palette.dim
        }
    }

    private fun unpaired() {
        screen.titleRight.text = "not paired"
        val box = screen.box("pair with routee")
        box.tone = Palette.accent
        box.line("○ not paired", Palette.dim)
        val steps = listOf(
            spans { add("on the PC, open routee's ", Palette.fg); add("phone", Palette.accent); add(" tab and turn calls on", Palette.fg) },
            spans { add("press ", Palette.fg); add("show pairing code", Palette.accent) },
            spans { add("scan it with this phone", Palette.fg) },
        )
        steps.forEachIndexed { i, s ->
            box.line(spans { add("${i + 1}  ", Palette.accent); add(s) }, size = 13f, topDp = if (i == 0) 12 else 4)
        }
        box.button("scan pairing code", Look.SOLID, topDp = 16) { startActivity(Intent(this, ScanActivity::class.java)) }
        screen.actions.visibility = View.GONE
        screen.status.text = "○ not paired"
    }

    private fun paired(saved: SecureStore.Saved) {
        val (line, color) = linkLine()
        screen.titleRight.text = if (Phone.link != null) "online" else "offline"
        screen.titleRight.setTextColor(if (Phone.link != null) Palette.ok else Palette.dim)

        val box = screen.box("link")
        if (Phone.link == null && Phone.status.startsWith("connecting")) {
            box.ticking(100) { t -> spans { add(spinner(t) + " ", Palette.accent); add(Phone.status, Palette.accent) } }
        } else {
            box.line(line, color)
        }
        val kv = box.kv(topDp = 10)
        kv.row("pc", saved.pcName)
        val relay = saved.credentials.relay
        if (relay != null) kv.row("relay", relayHost(relay)) else kv.row("port", saved.credentials.port.toString())
        kv.row("key", saved.credentials.serverFingerprint.take(16).chunked(4).joinToString(" ") + " …", Palette.dim)
        if (Phone.status.contains("no longer knows")) {
            box.button("pair again", Look.PRIMARY, topDp = 14) { startActivity(Intent(this, ScanActivity::class.java)) }
        }

        if (Phone.link != null) remote()
        contact()

        // The call button sits above the status bar, where a thumb reaches it.
        screen.actions.visibility = View.VISIBLE
        if (Phone.callState != Phone.CallState.NONE) {
            screen.actions.button("return to call", Look.OK_SOLID, topDp = 12) {
                startActivity(Intent(this, CallActivity::class.java))
            }
        } else {
            screen.actions.button("call routee", Look.SOLID, topDp = 12) {
                screen.root.confirmTap()
                Phone.dial()
                startActivity(Intent(this, CallActivity::class.java))
            }.isEnabled = Phone.link != null
        }
        screen.status.text = buildString {
            append(line)
            append(if (relay != null) " · via ${relayHost(relay)}" else " · ${saved.pcName}:${saved.credentials.port}")
        }
    }

    /** Sessions and approvals on the PC, and the assistant by text. */
    private fun remote() {
        val box = screen.box("routee")
        val waiting = Phone.pending.size
        if (waiting > 0) box.tone = Palette.accent
        val kv = box.kv()
        val busy = Phone.sessions.count { it.busy }
        kv.row("sessions", "${Phone.sessions.size}" + if (busy > 0) " · $busy running" else "", if (busy > 0) Palette.accent else Palette.fg)
        kv.row("approvals", if (waiting > 0) "$waiting waiting" else "none", if (waiting > 0) Palette.accent else Palette.dim)
        box.button(if (waiting > 0) "answer approvals" else "sessions", if (waiting > 0) Look.PRIMARY else Look.PLAIN, topDp = 12) {
            startActivity(Intent(this, SessionsActivity::class.java))
        }
        box.button("chat with the assistant", Look.PLAIN) { startActivity(Intent(this, ChatActivity::class.java)) }
    }

    private fun contact() {
        val box = screen.box("contact")
        if (contactAdded) {
            box.line(spans { add("✓ ", Palette.ok); add("routee is in your contacts", Palette.fg) })
            box.line("Call it from your phone app like anyone else.", Palette.dim, size = 13f, topDp = 4)
            return
        }
        box.line("Add routee to your contacts, so you can call it from your phone app.", Palette.fg, size = 13f)
        val denied = askedContacts && !RouteeContact.canWrite(this) &&
            RouteeContact.PERMISSIONS.none { shouldShowRequestPermissionRationale(it) }
        if (denied) {
            box.line("The contacts permission is off.", Palette.warn, size = 13f, topDp = 8)
            box.button("open settings", Look.PRIMARY, topDp = 12) { openAppSettings() }
        } else {
            box.button("add to contacts", Look.PRIMARY, topDp = 12) {
                if (RouteeContact.canWrite(this)) {
                    RouteeContact.add(this)
                    contactAdded = RouteeContact.isAdded(this)
                    render()
                } else {
                    askedContacts = true
                    askContacts.launch(RouteeContact.PERMISSIONS)
                }
            }
        }
    }

    private fun thisPhone() {
        val box = screen.box("this phone")
        val kv = box.kv()
        val mic = granted(Manifest.permission.RECORD_AUDIO)
        kv.row("microphone", if (mic) "● allowed" else "✗ off: routee can't hear you", if (mic) Palette.ok else Palette.err)
        if (Build.VERSION.SDK_INT >= 33) {
            val n = granted(Manifest.permission.POST_NOTIFICATIONS)
            kv.row("notifications", if (n) "● allowed" else "✗ off: calls can't ring", if (n) Palette.ok else Palette.err)
        }
        kv.row("name", "${Build.MANUFACTURER} ${Build.MODEL}".trim())
        if (missingPermissions().isNotEmpty()) {
            box.button("allow", Look.PRIMARY, topDp = 12) {
                val wanted = missingPermissions()
                if (wanted.any { shouldShowRequestPermissionRationale(it) }) askForPermissions() else openAppSettings()
            }
        }
    }

    private fun about() {
        val box = screen.box("how calls work")
        listOf(
            "routee rings this phone when a session needs you and you're away from the PC.",
            "A spoken yes to an approval only counts while this phone is unlocked.",
            "Standing rules (always allow) are only made at the PC, never from a call.",
            "Outside a call, one tap approves while this phone is unlocked, and only once.",
        ).forEachIndexed { i, t ->
            box.line(spans { add("· ", Palette.dim); add(t, Palette.dim) }, size = 13f, topDp = if (i == 0) 0 else 4)
        }
    }

    private fun forget() {
        if (!confirmingForget) {
            screen.body.addBlock(TuiButton(this, "forget this pc", Look.DANGER).apply {
                setOnClickListener {
                    confirmingForget = true
                    render()
                }
            })
            return
        }
        val box = screen.box("forget this pc?")
        box.tone = Palette.err
        box.line("The phone deletes its key and stops connecting. Revoke it in routee as well.", Palette.fg, size = 13f)
        val row = box.buttonRow(topDp = 14)
        row.half("cancel", Look.PLAIN) {
            confirmingForget = false
            render()
        }
        row.half("forget", Look.ERR_SOLID) {
            confirmingForget = false
            LinkService.stop(this)
            Phone.disconnect("not paired")
            SecureStore(this).clear()
            RouteeContact.remove(this)
            contactAdded = false
            // Unpaired: back to the default theme (this rebuilds the screen if it changes).
            Palette.reset(this)
            render()
        }
        box.post { screen.scroll.smoothScrollTo(0, screen.body.height) }
    }
}

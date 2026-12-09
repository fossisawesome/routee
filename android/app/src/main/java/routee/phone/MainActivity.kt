package routee.phone

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.FileProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import routee.phone.ui.App
import routee.phone.ui.Composer
import routee.phone.ui.Host
import routee.phone.ui.Nav
import routee.phone.ui.Route
import java.io.File

/**
 * The app: chats on the PC, the assistant and settings (ui/). It never shows over the lock
 * screen, so sending and approving here always happen on an unlocked phone. routee checks every
 * rule itself; these screens only keep their buttons honest.
 */
class MainActivity : ComponentActivity(), Host {
    private var saved by mutableStateOf<SecureStore.Saved?>(null)
    override var microphone by mutableStateOf(false)
        private set
    override var notifications by mutableStateOf(false)
        private set
    override var contactAdded by mutableStateOf(false)
        private set
    override var contactDenied by mutableStateOf(false)
        private set
    /** Asked for contacts once already, so a refusal leads to Android's settings. */
    private var askedContacts = false

    private val askPermissions = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { look() }

    private val askContacts = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        if (RouteeContact.canWrite(this)) RouteeContact.add(this)
        look()
    }

    /** Files go to the box of the chat that's open. */
    private fun chatKey() = Nav.chat ?: ""

    private val photoPicker = registerForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri != null) Picked.add(this, chatKey(), uri, photo = true)
    }

    private val filePicker = registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) Picked.add(this, chatKey(), uri, photo = false)
    }

    /** Where the camera is writing; deleted once read. */
    private var shot: File? = null

    private val camera = registerForActivityResult(ActivityResultContracts.TakePicture()) { taken ->
        val file = shot
        shot = null
        if (taken && file != null) {
            Picked.add(this, chatKey(), FileProvider.getUriForFile(this, "$packageName.files", file), photo = true, temp = file)
        } else {
            file?.delete()
        }
    }

    private val askCamera = registerForActivityResult(ActivityResultContracts.RequestPermission()) { allowed ->
        if (allowed) shoot() else Picked.refused(chatKey(), "Camera", "The camera isn't allowed. Allow it in Android's settings for routee.")
    }

    private fun shoot() {
        val dir = File(cacheDir, "camera").apply { mkdirs() }
        val file = File.createTempFile("photo-", ".jpg", dir)
        shot = file
        camera.launch(FileProvider.getUriForFile(this, "$packageName.files", file))
    }

    private val themed = { bars() }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // The camera app may have taken this activity's place while it ran.
        shot = savedInstanceState?.getString(KEY_SHOT)?.let { File(it) }
        bars()
        Palette.listeners.add(themed)
        Nav.restore(this)
        saved = SecureStore(this).load()
        setContent { App(saved, this) }
        openAsked(intent)
        val wanted = missingPermissions()
        if (savedInstanceState == null && wanted.isNotEmpty()) askPermissions.launch(wanted.toTypedArray())
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        shot?.let { outState.putString(KEY_SHOT, it.path) }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        openAsked(intent)
    }

    override fun onDestroy() {
        Palette.listeners.remove(themed)
        super.onDestroy()
    }

    override fun onStart() {
        super.onStart()
        Phone.subscribe(true)
        saved = SecureStore(this).load()
        // Starting from the foreground always works; the service is a no-op if it's running.
        if (saved != null) LinkService.start(this)
        Phone.watchSession(Nav.chat)
        look()
    }

    override fun onResume() {
        super.onResume()
        Notifier.visible = true
        Nav.chat?.takeIf { Nav.route == Route.CHAT }?.let { Notifier.cancel(this, it) }
        Phone.reportLock()
    }

    override fun onPause() {
        Notifier.visible = false
        super.onPause()
    }

    override fun onStop() {
        Phone.watchSession(null)
        Phone.subscribe(false)
        super.onStop()
    }

    /** A notification asks for its chat. */
    private fun openAsked(intent: Intent) {
        val chat = intent.getStringExtra(EXTRA_CHAT) ?: return
        intent.removeExtra(EXTRA_CHAT)
        Nav.open(this, chat)
    }

    /** The theme behind the window and under the system bars. */
    private fun bars() {
        val style = if (Palette.light) {
            SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT)
        } else {
            SystemBarStyle.dark(Color.TRANSPARENT)
        }
        enableEdgeToEdge(style, style)
        window.setBackgroundDrawable(ColorDrawable(Palette.bg))
    }

    private fun granted(p: String) = checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED

    private fun missingPermissions() = buildList {
        add(Manifest.permission.RECORD_AUDIO)
        if (Build.VERSION.SDK_INT >= 33) add(Manifest.permission.POST_NOTIFICATIONS)
    }.filter { !granted(it) }

    /** Reads what Android allows now (the contact is a query, so not on every change). */
    private fun look() {
        microphone = granted(Manifest.permission.RECORD_AUDIO)
        notifications = Build.VERSION.SDK_INT < 33 || granted(Manifest.permission.POST_NOTIFICATIONS)
        contactAdded = RouteeContact.isAdded(this)
        contactDenied = askedContacts && !RouteeContact.canWrite(this) &&
            RouteeContact.PERMISSIONS.none { shouldShowRequestPermissionRationale(it) }
    }

    // ---------- Host ----------

    override fun scan() {
        startActivity(Intent(this, ScanActivity::class.java))
    }

    override fun pickPhoto() {
        photoPicker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
    }

    override fun takePhoto() {
        // The manifest names the camera, so Android wants the permission before it opens.
        if (granted(Manifest.permission.CAMERA)) shoot() else askCamera.launch(Manifest.permission.CAMERA)
    }

    override fun pickFile() {
        filePicker.launch(arrayOf("*/*"))
    }

    override fun call() {
        if (Phone.callState == Phone.CallState.NONE) Phone.dial()
        startActivity(Intent(this, CallActivity::class.java))
    }

    override fun allow() {
        val wanted = missingPermissions()
        if (wanted.any { shouldShowRequestPermissionRationale(it) }) askPermissions.launch(wanted.toTypedArray()) else appSettings()
    }

    override fun addContact() {
        if (RouteeContact.canWrite(this)) {
            RouteeContact.add(this)
            look()
        } else {
            askedContacts = true
            askContacts.launch(RouteeContact.PERMISSIONS)
        }
    }

    override fun appSettings() {
        startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
    }

    override fun forget() {
        LinkService.stop(this)
        Phone.disconnect("not paired")
        Phone.forgetLists()
        Notifier.cancelAll(this)
        SecureStore(this).clear()
        RouteeContact.remove(this)
        // Unpaired: back to the default theme.
        Palette.reset(this)
        Nav.open(this, null)
        Nav.route = Route.CHAT
        Composer.clear()
        saved = null
        look()
    }

    companion object {
        const val EXTRA_CHAT = "chat"
        private const val KEY_SHOT = "shot"
    }
}

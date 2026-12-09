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
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.MultiFormatReader
import com.google.zxing.NotFoundException
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import routee.phone.ui.PairActions
import routee.phone.ui.PairScreen
import routee.phone.ui.PairStep
import routee.phone.ui.RouteeTheme
import uniffi.routee_phone.OfferInfo
import uniffi.routee_phone.PhoneException
import uniffi.routee_phone.newIdentity
import uniffi.routee_phone.pair
import uniffi.routee_phone.readOffer
import uniffi.routee_phone.relayHost

/**
 * Pairing, as explicit steps: scan routee's code, check routee's key against the PC, pair, then
 * done or failed. The camera only runs while scanning, so a code that's still in view can't
 * reopen the check after a failure, and a failure stays on screen until you choose what next.
 * The code is single-use and expires after a few minutes.
 */
class ScanActivity : ComponentActivity(), PairActions {
    private var step by mutableStateOf<PairStep>(PairStep.Scanning())
    private var camera by mutableStateOf(false)
    private var contactAdded by mutableStateOf(false)
    private var provider: ProcessCameraProvider? = null
    private val worker: ExecutorService = Executors.newSingleThreadExecutor()
    /** Set once a code is read, so the analyzer stops before the camera is unbound. */
    private val found = AtomicBoolean(false)
    private var cameraDenied = false
    /** A code already turned down, and why: seeing it again only repeats the note. */
    private var rejected: String? = null
    private var rejectedWhy: String = ""

    private val askCamera = registerForActivityResult(ActivityResultContracts.RequestPermission()) { ok ->
        cameraDenied = !ok
        camera = ok
        show(PairStep.Scanning())
    }

    private val askContacts = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        if (RouteeContact.canWrite(this)) RouteeContact.add(this)
        contactAdded = RouteeContact.isAdded(this)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val style = if (Palette.light) SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT) else SystemBarStyle.dark(Color.TRANSPARENT)
        enableEdgeToEdge(style, style)
        window.setBackgroundDrawable(ColorDrawable(Palette.bg))
        camera = hasCamera()
        contactAdded = RouteeContact.isAdded(this)
        setContent { RouteeTheme { PairScreen(step, camera, contactAdded, this@ScanActivity) } }
        if (!camera) askCamera.launch(Manifest.permission.CAMERA)
    }

    override fun onResume() {
        super.onResume()
        // Allowed in Android's settings meanwhile.
        camera = hasCamera()
    }

    override fun onDestroy() {
        worker.shutdown()
        super.onDestroy()
    }

    private fun hasCamera() = checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED

    // ---------- steps ----------

    private fun show(next: PairStep) {
        step = next
        if (next !is PairStep.Scanning) stopCamera()
    }

    // The screen being left still takes taps while it slides out, so each action checks the step.

    override fun close() = finish()

    override fun allowCamera() {
        if (cameraDenied && !shouldShowRequestPermissionRationale(Manifest.permission.CAMERA)) {
            startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
        } else {
            askCamera.launch(Manifest.permission.CAMERA)
        }
    }

    override fun expired(step: PairStep.Confirm) {
        if (this.step != step) return
        rejected = step.qr
        rejectedWhy = "That code has expired. Make a new one in routee."
        show(PairStep.Failed("the code expired", listOf("Make a new code in routee's phone tab and scan it again.")))
    }

    override fun noMatch(step: PairStep.Confirm) {
        if (this.step != step) return
        rejected = step.qr
        rejectedWhy = "That code's key didn't match. Make a new one in routee."
        show(
            PairStep.Failed(
                "don't pair",
                listOf(
                    "The key doesn't match, so this code may not be from your routee.",
                    "Close the code on the PC, make a new one, and scan again only once you've checked the screen.",
                ),
            )
        )
    }

    override fun matches(step: PairStep.Confirm) {
        if (this.step == step) doPair(step.qr, step.info)
    }

    override fun scanAgain() {
        if (step is PairStep.Failed) show(PairStep.Scanning())
    }

    override fun addContact() {
        if (RouteeContact.canWrite(this)) {
            RouteeContact.add(this)
            contactAdded = RouteeContact.isAdded(this)
        } else {
            askContacts.launch(RouteeContact.PERMISSIONS)
        }
    }

    // ---------- camera ----------

    override fun startCamera(preview: PreviewView) {
        found.set(false)
        val future = ProcessCameraProvider.getInstance(this)
        future.addListener({
            if (isDestroyed || step !is PairStep.Scanning) return@addListener
            val p = future.get().also { provider = it }
            val shown = Preview.Builder().build().also { it.surfaceProvider = preview.surfaceProvider }
            val analysis = ImageAnalysis.Builder()
                .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                .build()
            analysis.setAnalyzer(worker, ::analyze)
            p.unbindAll()
            p.bindToLifecycle(this, CameraSelector.DEFAULT_BACK_CAMERA, shown, analysis)
        }, mainExecutor)
    }

    private fun stopCamera() {
        found.set(true)
        provider?.unbindAll()
    }

    private val reader = MultiFormatReader().apply {
        setHints(mapOf(DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE)))
    }

    private fun analyze(image: ImageProxy) {
        image.use {
            if (found.get()) return
            // The Y plane is the greyscale picture ZXing wants.
            val plane = it.planes[0]
            val buf = plane.buffer
            val data = ByteArray(buf.remaining()).also { b -> buf.get(b) }
            val source = PlanarYUVLuminanceSource(
                data, plane.rowStride, it.height, 0, 0, it.width, it.height, false,
            )
            val text = try {
                reader.decodeWithState(BinaryBitmap(HybridBinarizer(source))).text
            } catch (_: NotFoundException) {
                return
            } finally {
                reader.reset()
            }
            if (found.compareAndSet(false, true)) runOnUiThread { offer(text) }
        }
    }

    private fun offer(qr: String) {
        if (step !is PairStep.Scanning) return
        if (qr == rejected) return note(rejectedWhy)
        val info = try {
            readOffer(qr)
        } catch (e: PhoneException) {
            return reject(qr, "That isn't a routee pairing code.")
        }
        if (info.expires.toLong() * 1000 < System.currentTimeMillis()) {
            return reject(qr, "That code has expired. Make a new one in routee.")
        }
        show(PairStep.Confirm(qr, info))
    }

    /** Turns a code down without leaving the scan step; the camera keeps looking for another. */
    private fun reject(qr: String, why: String) {
        rejected = qr
        rejectedWhy = why
        note(why)
    }

    private fun note(text: String) {
        step = PairStep.Scanning(text)
        found.set(false)
    }

    private fun doPair(qr: String, info: OfferInfo) {
        show(PairStep.Pairing(info))
        val device = "${Build.MANUFACTURER} ${Build.MODEL}".trim()
        val app = applicationContext
        Thread({
            // Anything thrown here would otherwise kill the thread silently and leave the
            // spinner going: every failure becomes a Failed step.
            val result: PairStep = try {
                val id = newIdentity(device)
                val creds = pair(qr, id, device)
                SecureStore(app).save(SecureStore.Saved(id, creds, if (info.relay != null) "routee" else info.addrs.firstOrNull() ?: "your PC"))
                PairStep.Done(info)
            } catch (e: PhoneException.Denied) {
                PairStep.Failed(
                    "routee refused the code",
                    listOf("It was already used or has expired. Make a new code in routee's phone tab and scan it again."),
                )
            } catch (e: PhoneException.Offline) {
                val relay = info.relay
                if (relay != null) {
                    PairStep.Failed(
                        "couldn't reach routee",
                        listOf(
                            "The phone couldn't reach routee through ${relayHost(relay)}. Check:",
                            "· routee is still open, with phone calls on, and its phone tab shows the relay connected",
                            "· this phone has internet",
                            "· the relay is up: its owner can check its admin page",
                        ),
                        e.message,
                    )
                } else {
                    val where = info.addrs.joinToString(", ") { "$it:${info.port}" }
                    PairStep.Failed(
                        "couldn't reach routee",
                        listOf(
                            "The phone couldn't reach routee at $where. Check:",
                            "· this phone is on the same network as the PC, or on the same Tailscale",
                            "· if routee runs in a virtual machine, its address may only work inside that machine: join a relay or listen on the Tailscale address in routee's phone tab, or bridge the VM's network",
                            "· routee is still open, with phone calls on",
                            "· the PC's firewall lets routee in on that network",
                        ),
                        e.message,
                    )
                }
            } catch (e: PhoneException) {
                PairStep.Failed("pairing failed", listOf("routee and the phone couldn't finish pairing."), e.message)
            } catch (e: Exception) {
                PairStep.Failed("pairing failed", listOf("Something went wrong on the phone."), e.toString())
            }
            runOnUiThread {
                if (result is PairStep.Done) LinkService.start(app)
                if (result is PairStep.Failed && result.title == "routee refused the code") {
                    rejected = qr
                    rejectedWhy = "That code was already used or has expired. Make a new one in routee."
                }
                if (!isDestroyed) show(result)
            }
        }, "routee-pair").start()
    }
}

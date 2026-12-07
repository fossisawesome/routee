package routee.phone

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Canvas
import android.graphics.Paint
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.MultiFormatReader
import com.google.zxing.NotFoundException
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import uniffi.routee_phone.relayHost
import uniffi.routee_phone.OfferInfo
import uniffi.routee_phone.PhoneException
import uniffi.routee_phone.newIdentity
import uniffi.routee_phone.pair
import uniffi.routee_phone.readOffer
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.max

/**
 * Pairing, as explicit steps: scan routee's code, check routee's key against the PC, pair, then
 * done or failed. The camera only runs while scanning, so a code that's still in view can't
 * reopen the check after a failure, and a failure stays on screen until you choose what next.
 * The code is single-use and expires after a few minutes.
 */
class ScanActivity : ComponentActivity() {
    private sealed interface Step {
        data class Scanning(val note: String? = null) : Step
        data class Confirm(val qr: String, val info: OfferInfo) : Step
        data class Pairing(val info: OfferInfo) : Step
        data class Failed(val title: String, val lines: List<String>, val detail: String? = null) : Step
        data class Done(val info: OfferInfo) : Step
    }

    private lateinit var screen: Screen
    private var step: Step = Step.Scanning()
    private var provider: ProcessCameraProvider? = null
    private val worker: ExecutorService = Executors.newSingleThreadExecutor()
    /** Set once a code is read, so the analyzer stops before the camera is unbound. */
    private val found = AtomicBoolean(false)
    private var cameraDenied = false
    /** A code already turned down, and why: seeing it again only repeats the note. */
    private var rejected: String? = null
    private var rejectedWhy: String = ""
    private var scanNote: android.widget.TextView? = null

    private val askCamera = registerForActivityResult(ActivityResultContracts.RequestPermission()) { ok ->
        cameraDenied = !ok
        show(Step.Scanning())
    }

    private val askContacts = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        if (RouteeContact.canWrite(this)) RouteeContact.add(this)
        (step as? Step.Done)?.let { show(it) }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        screen = Screen(this, "pair", live = false)
        if (!hasCamera()) askCamera.launch(Manifest.permission.CAMERA)
        show(Step.Scanning())
    }

    override fun onDestroy() {
        worker.shutdown()
        super.onDestroy()
    }

    private fun hasCamera() = checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED

    // ---------- steps ----------

    private fun show(next: Step) {
        val changed = next::class != step::class
        step = next
        if (next !is Step.Scanning) stopCamera()
        screen.body.removeAllViews()
        screen.actions.removeAllViews()
        screen.actions.visibility = View.GONE
        val box = when (next) {
            is Step.Scanning -> scanning(next)
            is Step.Confirm -> confirm(next)
            is Step.Pairing -> pairing(next)
            is Step.Failed -> failed(next)
            is Step.Done -> done(next)
        }
        if (changed) box.enter()
        screen.scroll.scrollTo(0, 0)
    }

    private fun scanning(s: Step.Scanning): View {
        screen.titleRight.text = "1/3 scan"
        screen.status.text = "○ not paired"
        val box = screen.box("scan routee's code")
        if (!hasCamera()) {
            box.line("routee needs the camera to read its pairing code. The camera is used for nothing else.", Palette.fg)
            box.button(if (cameraDenied) "open settings" else "allow camera", Look.PRIMARY, topDp = 14) {
                if (cameraDenied && !shouldShowRequestPermissionRationale(Manifest.permission.CAMERA)) {
                    startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
                } else {
                    askCamera.launch(Manifest.permission.CAMERA)
                }
            }
        } else {
            val frame = SquareFrame(this)
            val preview = PreviewView(this).apply { scaleType = PreviewView.ScaleType.FILL_CENTER }
            frame.addView(preview)
            frame.addView(Corners(this))
            box.addView(frame, LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT))
            box.line(spans {
                add("on the pc: ", Palette.dim)
                add("phone tab", Palette.fg); add(" ▸ ", Palette.dim)
                add("pair a phone", Palette.fg); add(" ▸ ", Palette.dim)
                add("show pairing code", Palette.accent)
            }, size = 13f, topDp = 12)
            found.set(false)
            startCamera(preview)
        }
        scanNote = box.line(s.note ?: "", Palette.warn, size = 13f, topDp = 10).apply {
            visibility = if (s.note == null) View.GONE else View.VISIBLE
        }
        screen.body.addBlock(steps(1))
        cancelAction()
        return box
    }

    private fun confirm(s: Step.Confirm): View {
        screen.titleRight.text = "2/3 check"
        val fp = s.info.fingerprint
        val box = screen.box("check routee's key")
        box.tone = Palette.accent
        box.line("routee shows its key under the code. The start should match exactly:", Palette.dim, size = 13f)
        box.line(group(fp.take(16)), Palette.accent, size = 22f, bold = true, topDp = 12).apply {
            contentDescription = "key starts " + fp.take(16).toList().joinToString(" ")
        }
        box.line(group(fp.drop(16)), Palette.dim, size = 12f, topDp = 4)
        val kv = box.kv(topDp = 14)
        val relay = s.info.relay
        if (relay != null) kv.row("relay", relayHost(relay)) else kv.row("address", s.info.addrs.joinToString(", ") { "$it:${s.info.port}" })
        val expiresAt = s.info.expires.toLong() * 1000
        box.ticking(1000, topDp = 4) {
            val left = max(0L, (expiresAt - System.currentTimeMillis()) / 1000)
            if (left == 0L && step == s) box.post {
                rejected = s.qr
                rejectedWhy = "That code has expired. Make a new one in routee."
                show(Step.Failed("the code expired", listOf("Make a new code in routee's phone tab and scan it again.")))
            }
            spans { add("code expires in ", Palette.dim); add("%d:%02d".format(left / 60, left % 60), if (left < 30) Palette.warn else Palette.fg) }
        }.textSize = 13f
        val row = box.buttonRow(topDp = 18)
        row.half("no match", Look.DANGER) {
            rejected = s.qr
            rejectedWhy = "That code's key didn't match. Make a new one in routee."
            show(
                Step.Failed(
                    "don't pair",
                    listOf(
                        "The key doesn't match, so this code may not be from your routee.",
                        "Close the code on the PC, make a new one, and scan again only once you've checked the screen.",
                    ),
                )
            )
        }
        row.half("it matches", Look.SOLID) { doPair(s.qr, s.info) }
        screen.status.text = "○ not paired · checking routee's key"
        screen.body.addBlock(steps(2))
        cancelAction()
        return box
    }

    private fun pairing(s: Step.Pairing): View {
        screen.titleRight.text = "3/3 pair"
        val box = screen.box("pairing")
        box.tone = Palette.accent
        val where = s.info.relay?.let { "routee via ${relayHost(it)}" } ?: s.info.addrs.firstOrNull()?.let { "$it:${s.info.port}" } ?: "routee"
        box.ticking(100) { t ->
            spans { add(spinner(t), Palette.accent); add("  connecting to $where", Palette.fg); add("  ${t / 10}s", Palette.dim) }
        }
        box.line("This takes a few seconds. Keep routee open on the PC.", Palette.dim, size = 13f, topDp = 8)
        screen.status.text = "○ pairing…"
        screen.body.addBlock(steps(3))
        return box
    }

    private fun failed(s: Step.Failed): View {
        val box = screen.box("pairing failed")
        box.tone = Palette.err
        box.line("✗ ${s.title}", Palette.err, size = 16f, bold = true)
        s.lines.forEachIndexed { i, l -> box.line(l, if (l.startsWith("·")) Palette.fg else Palette.dim, size = 13f, topDp = if (i == 0) 8 else 4) }
        s.detail?.let { box.code(it, topDp = 12) }
        val row = box.buttonRow(topDp = 18)
        row.half("close", Look.PLAIN) { finish() }
        row.half("scan again", Look.SOLID) { show(Step.Scanning()) }
        screen.status.text = "✗ not paired"
        return box
    }

    private fun done(s: Step.Done): View {
        screen.titleRight.text = "paired"
        val box = screen.box("paired")
        box.tone = Palette.ok
        box.line(spans { add("● ", Palette.ok); add("paired with routee", Palette.fg) }, size = 16f, bold = true)
        box.line("This phone keeps a light link to routee, so routee can ring you while you're away from the PC.", Palette.dim, size = 13f, topDp = 8)

        val contact = screen.box("contact")
        if (RouteeContact.isAdded(this)) {
            contact.line(spans { add("✓ ", Palette.ok); add("routee is in your contacts", Palette.fg) })
            contact.line("Call it from your phone app like anyone else.", Palette.dim, size = 13f, topDp = 4)
        } else {
            contact.line("Add routee to your contacts, so you can call it from your phone app.", Palette.fg, size = 13f)
            contact.button("add to contacts", Look.PRIMARY, topDp = 12) {
                if (RouteeContact.canWrite(this)) {
                    RouteeContact.add(this)
                    show(s)
                } else {
                    askContacts.launch(RouteeContact.PERMISSIONS)
                }
            }
        }
        screen.actions.visibility = View.VISIBLE
        screen.actions.button("done", Look.SOLID, topDp = 12) { finish() }
        screen.status.text = "● paired · ${s.info.relay?.let { "via ${relayHost(it)}" } ?: s.info.addrs.firstOrNull() ?: "routee"}"
        return box
    }

    private fun cancelAction() {
        screen.actions.visibility = View.VISIBLE
        screen.actions.button("cancel", Look.PLAIN, topDp = 12) { finish() }
    }

    /** The three steps, the current one in the accent colour. */
    private fun steps(current: Int): View {
        val names = listOf("scan routee's code", "check routee's key", "pair")
        val col = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        names.forEachIndexed { i, n ->
            val k = i + 1
            col.line(spans {
                add(if (k < current) "✓ " else "$k ", if (k < current) Palette.ok else if (k == current) Palette.accent else Palette.dim)
                add(n, if (k == current) Palette.fg else Palette.dim)
            }, size = 13f, topDp = if (i == 0) 0 else 2)
        }
        return col
    }

    // ---------- camera ----------

    private fun startCamera(preview: PreviewView) {
        val future = ProcessCameraProvider.getInstance(this)
        future.addListener({
            if (isDestroyed || step !is Step.Scanning) return@addListener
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
        if (step !is Step.Scanning) return
        if (qr == rejected) return note(rejectedWhy)
        val info = try {
            readOffer(qr)
        } catch (e: PhoneException) {
            return reject(qr, "That isn't a routee pairing code.")
        }
        if (info.expires.toLong() * 1000 < System.currentTimeMillis()) {
            return reject(qr, "That code has expired. Make a new one in routee.")
        }
        show(Step.Confirm(qr, info))
    }

    /** Turns a code down without leaving the scan step; the camera keeps looking for another. */
    private fun reject(qr: String, why: String) {
        rejected = qr
        rejectedWhy = why
        note(why)
    }

    private fun note(text: String) {
        scanNote?.apply {
            this.text = text
            visibility = View.VISIBLE
        }
        found.set(false)
    }

    private fun doPair(qr: String, info: OfferInfo) {
        show(Step.Pairing(info))
        val device = "${Build.MANUFACTURER} ${Build.MODEL}".trim()
        val app = applicationContext
        Thread({
            // Anything thrown here would otherwise kill the thread silently and leave the
            // spinner going: every failure becomes a Failed step.
            val result: Step = try {
                val id = newIdentity(device)
                val creds = pair(qr, id, device)
                SecureStore(app).save(SecureStore.Saved(id, creds, if (info.relay != null) "routee" else info.addrs.firstOrNull() ?: "your PC"))
                Step.Done(info)
            } catch (e: PhoneException.Denied) {
                Step.Failed(
                    "routee refused the code",
                    listOf("It was already used or has expired. Make a new code in routee's phone tab and scan it again."),
                )
            } catch (e: PhoneException.Offline) {
                val relay = info.relay
                if (relay != null) {
                    Step.Failed(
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
                    Step.Failed(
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
                Step.Failed("pairing failed", listOf("routee and the phone couldn't finish pairing."), e.message)
            } catch (e: Exception) {
                Step.Failed("pairing failed", listOf("Something went wrong on the phone."), e.toString())
            }
            runOnUiThread {
                if (result is Step.Done) LinkService.start(app)
                if (result is Step.Failed && result.title == "routee refused the code") {
                    rejected = qr
                    rejectedWhy = "That code was already used or has expired. Make a new one in routee."
                }
                if (!isDestroyed) show(result)
            }
        }, "routee-pair").start()
    }

    /** Group a hex key in fours, as routee shows it on the PC. */
    private fun group(hex: String) = hex.chunked(4).joinToString(" ")
}

/** A square frame for the camera preview. */
private class SquareFrame(ctx: Context) : FrameLayout(ctx) {
    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        super.onMeasure(widthMeasureSpec, widthMeasureSpec)
    }
}

/** Corner brackets over the camera, in the accent colour: where to put the code. */
private class Corners(ctx: Context) : View(ctx) {
    private val paint = Paint().apply {
        color = Palette.accent
        style = Paint.Style.STROKE
        strokeWidth = ctx.dp(2).toFloat()
        strokeCap = Paint.Cap.SQUARE
    }

    override fun onDraw(canvas: Canvas) {
        val inset = width * 0.14f
        val arm = width * 0.1f
        val l = inset
        val t = inset
        val r = width - inset
        val b = height - inset
        canvas.drawLine(l, t, l + arm, t, paint); canvas.drawLine(l, t, l, t + arm, paint)
        canvas.drawLine(r, t, r - arm, t, paint); canvas.drawLine(r, t, r, t + arm, paint)
        canvas.drawLine(l, b, l + arm, b, paint); canvas.drawLine(l, b, l, b - arm, paint)
        canvas.drawLine(r, b, r - arm, b, paint); canvas.drawLine(r, b, r, b - arm, paint)
    }
}

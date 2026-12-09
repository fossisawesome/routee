// What pairing looks like. ScanActivity owns the steps, the camera and the pairing itself.
package routee.phone.ui

import androidx.camera.view.PreviewView
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import kotlin.math.max
import kotlinx.coroutines.delay
import routee.phone.R
import uniffi.routee_phone.OfferInfo
import uniffi.routee_phone.relayHost

sealed interface PairStep {
    data class Scanning(val note: String? = null) : PairStep
    data class Confirm(val qr: String, val info: OfferInfo) : PairStep
    data class Pairing(val info: OfferInfo) : PairStep
    data class Failed(val title: String, val lines: List<String>, val detail: String? = null) : PairStep
    data class Done(val info: OfferInfo) : PairStep
}

/** What the screen can ask of the activity. */
interface PairActions {
    fun close()
    fun allowCamera()
    fun startCamera(preview: PreviewView)
    fun expired(step: PairStep.Confirm)
    fun noMatch(step: PairStep.Confirm)
    fun matches(step: PairStep.Confirm)
    fun scanAgain()
    fun addContact()
}

@Composable
fun PairScreen(step: PairStep, camera: Boolean, contactAdded: Boolean, act: PairActions) {
    val c = LocalColors.current
    val dotted = remember { FontFamily(Font(R.font.doto)) }
    val count = when (step) {
        is PairStep.Scanning -> "1/3"
        is PairStep.Confirm -> "2/3"
        is PairStep.Pairing -> "3/3"
        else -> ""
    }
    Column(Modifier.fillMaxSize().safeDrawingPadding()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 12.dp), verticalAlignment = Alignment.Bottom) {
            Column(Modifier.weight(1f)) {
                Text("routee", color = c.dim, fontSize = 13.sp, fontFamily = dotted)
                Text("Pair", Modifier.semantics { heading() }, fontSize = 30.sp, fontWeight = FontWeight.SemiBold)
            }
            Text(count, color = c.dim, fontSize = 16.sp, fontFamily = dotted)
        }
        AnimatedContent(
            step,
            Modifier.weight(1f).fillMaxWidth(),
            transitionSpec = { (slideInHorizontally { it / 3 } + fadeIn()) togetherWith (slideOutHorizontally { -it / 3 } + fadeOut()) },
            // A new note on the scan step isn't a new screen: the camera stays.
            contentKey = { it::class },
            label = "step",
        ) { s ->
            Column(
                Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(20.dp),
            ) {
                when (s) {
                    is PairStep.Scanning -> Scanning(s, camera, act)
                    is PairStep.Confirm -> Confirm(s, dotted, act)
                    is PairStep.Pairing -> Connecting(s)
                    is PairStep.Failed -> Failed(s, act)
                    is PairStep.Done -> Paired(contactAdded, act)
                }
            }
        }
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            when (step) {
                is PairStep.Scanning, is PairStep.Confirm -> Pill("Cancel", Modifier.fillMaxWidth()) { act.close() }
                is PairStep.Done -> Pill("Done", Modifier.fillMaxWidth(), Kind.SOLID) { act.close() }
                else -> {}
            }
            val status = when (step) {
                is PairStep.Confirm -> "Not paired · checking routee's key"
                is PairStep.Pairing -> "Pairing…"
                is PairStep.Done -> "Paired · ${step.info.relay?.let { "via ${relayHost(it)}" } ?: step.info.addrs.firstOrNull() ?: "routee"}"
                else -> "Not paired"
            }
            Text(status, Modifier.fillMaxWidth(), color = c.dim, fontSize = 12.sp, textAlign = TextAlign.Center, maxLines = 1)
        }
    }
}

@Composable
private fun Scanning(s: PairStep.Scanning, camera: Boolean, act: PairActions) {
    val c = LocalColors.current
    Panel {
        Text("Scan routee's code", color = c.dim, fontSize = 13.sp)
        if (!camera) {
            Text("routee needs the camera to read its pairing code. The camera is used for nothing else.", fontSize = 15.sp)
            Pill("Allow camera", Modifier.fillMaxWidth(), Kind.SOLID) { act.allowCamera() }
        } else {
            Viewfinder(act)
            Text(
                buildAnnotatedString {
                    withStyle(SpanStyle(color = c.dim)) { append("On the PC: ") }
                    append("Phone · Pair a phone · ")
                    withStyle(SpanStyle(color = c.accent)) { append("Show pairing code") }
                },
                fontSize = 13.sp,
            )
        }
        s.note?.let { Text(it, color = c.warn, fontSize = 13.sp) }
    }
    Steps(1)
}

/** The camera, with corner brackets and a line sweeping where the code goes. */
@Composable
private fun Viewfinder(act: PairActions) {
    val colour = LocalColors.current.accent
    val sweep by rememberInfiniteTransition(label = "scan")
        .animateFloat(0f, 1f, infiniteRepeatable(tween(1800), RepeatMode.Reverse), label = "line")
    Box(Modifier.fillMaxWidth().aspectRatio(1f).clip(RoundedCornerShape(14.dp))) {
        AndroidView(
            factory = {
                PreviewView(it).apply {
                    // A texture, so it clips and slides with the rest of the screen.
                    implementationMode = PreviewView.ImplementationMode.COMPATIBLE
                    scaleType = PreviewView.ScaleType.FILL_CENTER
                    act.startCamera(this)
                }
            },
            modifier = Modifier.fillMaxSize(),
        )
        Canvas(Modifier.fillMaxSize()) {
            val inset = size.width * 0.14f
            val arm = size.width * 0.1f
            val far = size.width - inset
            val stroke = 3.dp.toPx()
            for ((x, dx) in listOf(inset to arm, far to -arm)) {
                for ((y, dy) in listOf(inset to arm, far to -arm)) {
                    drawLine(colour, Offset(x, y), Offset(x + dx, y), stroke, StrokeCap.Round)
                    drawLine(colour, Offset(x, y), Offset(x, y + dy), stroke, StrokeCap.Round)
                }
            }
            val y = inset + (far - inset) * sweep
            drawLine(colour, Offset(inset, y), Offset(far, y), stroke / 2, StrokeCap.Round, alpha = 0.7f)
        }
    }
}

/** A hex key in fours, as routee shows it on the PC. */
private fun group(hex: String) = hex.chunked(4).joinToString(" ")

@Composable
private fun Confirm(s: PairStep.Confirm, dotted: FontFamily, act: PairActions) {
    val c = LocalColors.current
    val fp = s.info.fingerprint
    val expires = s.info.expires.toLong() * 1000
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(s) {
        while (true) {
            now = System.currentTimeMillis()
            if (now >= expires) break
            delay(1000)
        }
        act.expired(s)
    }
    Panel(edge = c.accent) {
        Text("Check routee's key", color = c.dim, fontSize = 13.sp)
        Text("routee shows its key under the code. The start should match exactly:", color = c.dim, fontSize = 13.sp)
        val spoken = "key starts " + fp.take(16).toList().joinToString(" ")
        Text(group(fp.take(16)), Modifier.clearAndSetSemantics { contentDescription = spoken }, fontSize = 24.sp, fontFamily = dotted)
        Text(group(fp.drop(16)), color = c.dim, fontSize = 12.sp, fontFamily = FontFamily.Monospace)
        val relay = s.info.relay
        Text(
            if (relay != null) "Relay  ${relayHost(relay)}" else "Address  " + s.info.addrs.joinToString(", ") { "$it:${s.info.port}" },
            fontSize = 14.sp,
        )
        val left = max(0L, (expires - now) / 1000)
        Text("Code expires in %d:%02d".format(left / 60, left % 60), color = if (left < 30) c.warn else c.dim, fontSize = 13.sp)
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Pill("No match", Modifier.weight(1f), Kind.DANGER) { act.noMatch(s) }
            Pill("It matches", Modifier.weight(1f), Kind.SOLID) { act.matches(s) }
        }
    }
    Steps(2)
}

@Composable
private fun Connecting(s: PairStep.Pairing) {
    val c = LocalColors.current
    val where = s.info.relay?.let { "routee via ${relayHost(it)}" } ?: s.info.addrs.firstOrNull()?.let { "$it:${s.info.port}" } ?: "routee"
    Panel(edge = c.accent) {
        Working("Connecting to $where")
        Text("This takes a few seconds. Keep routee open on the PC.", color = c.dim, fontSize = 13.sp)
    }
    Steps(3)
}

@Composable
private fun Failed(s: PairStep.Failed, act: PairActions) {
    val c = LocalColors.current
    Panel(Modifier.popIn(), edge = c.err) {
        Text(s.title.replaceFirstChar { it.uppercase() }, color = c.err, fontSize = 16.sp)
        for (line in s.lines) Text(line, color = if (line.startsWith("·")) c.fg else c.dim, fontSize = 13.sp)
        s.detail?.let { Code(it, c.fg) }
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Pill("Close", Modifier.weight(1f)) { act.close() }
            Pill("Scan again", Modifier.weight(1f), Kind.SOLID) { act.scanAgain() }
        }
    }
}

@Composable
private fun Paired(contactAdded: Boolean, act: PairActions) {
    val c = LocalColors.current
    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
        Box(Modifier.popIn()) { Mark(120.dp) }
    }
    Panel(Modifier.riseIn(wait = 80), edge = c.ok) {
        Text("Paired with routee", fontSize = 16.sp)
        Text("This phone keeps a light link to routee, so routee can ring you while you're away from the PC.", color = c.dim, fontSize = 13.sp)
    }
    Panel(Modifier.riseIn(wait = 160)) {
        if (contactAdded) {
            Text("routee is in your contacts", fontSize = 15.sp)
            Text("Call it from your phone app like anyone else.", color = c.dim, fontSize = 13.sp)
        } else {
            Text("Add routee to your contacts, so you can call it from your phone app.", fontSize = 13.sp)
            Pill("Add to contacts", Modifier.fillMaxWidth(), Kind.SOLID) { act.addContact() }
        }
    }
}

/** The three steps, the current one in the accent colour. */
@Composable
private fun Steps(current: Int) {
    val c = LocalColors.current
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        listOf("Scan routee's code", "Check routee's key", "Pair").forEachIndexed { i, name ->
            val n = i + 1
            Row(Modifier.riseIn(wait = i * 50L), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(8.dp).clip(CircleShape).background(if (n < current) c.ok else if (n == current) c.accent else c.border))
                Box(Modifier.width(10.dp))
                Text(name, color = if (n == current) c.fg else c.dim, fontSize = 14.sp)
            }
        }
    }
}

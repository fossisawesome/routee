// Bottom sheets, drawn over the whole app by one host: they spring up, drag or fling away,
// and follow the back gesture.
package routee.phone.ui

import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.coroutines.launch
import routee.phone.logic.settlesOpen

private class SheetEntry {
    var wanted by mutableStateOf(false)
    var title by mutableStateOf<String?>(null)
    var content by mutableStateOf<@Composable ColumnScope.() -> Unit>({})
    var dismiss: () -> Unit = {}
}

private class Sheets {
    val entries = mutableStateListOf<SheetEntry>()
}

private val LocalSheets = staticCompositionLocalOf<Sheets> { error("no SheetHost") }

@Composable
fun SheetHost(content: @Composable () -> Unit) {
    val sheets = remember { Sheets() }
    CompositionLocalProvider(LocalSheets provides sheets) {
        Box(Modifier.fillMaxSize()) {
            val covered = sheets.entries.any { it.wanted }
            // In the Glass look a sheet sees the screen behind it, not just the backdrop.
            val outer = LocalGlass.current
            val screen = outer?.let { o -> val l = rememberGraphicsLayer(); remember(l, o) { GlassSource(l, o) } }
            Box(
                Modifier.fillMaxSize()
                    .then(if (screen != null) Modifier.glassSource(screen) else Modifier)
                    .then(if (covered) Modifier.clearAndSetSemantics {} else Modifier),
            ) { content() }
            CompositionLocalProvider(LocalGlass provides (screen ?: outer)) {
                for (entry in sheets.entries) key(entry) { SheetView(sheets, entry) }
            }
        }
    }
}

/** A sheet shown while [visible]. Keep it composed while hidden, so it can slide away. */
@Composable
fun Sheet(visible: Boolean, onDismiss: () -> Unit, title: String? = null, content: @Composable ColumnScope.() -> Unit) {
    val host = LocalSheets.current
    val entry = remember { SheetEntry() }
    SideEffect {
        entry.wanted = visible
        entry.title = title
        entry.content = content
        entry.dismiss = onDismiss
    }
    LaunchedEffect(visible) {
        if (visible && entry !in host.entries) host.entries.add(entry)
    }
    DisposableEffect(Unit) { onDispose { host.entries.remove(entry) } }
}

/** Swallows every touch. */
private fun Modifier.deaf() = pointerInput(Unit) {
    awaitPointerEventScope {
        while (true) awaitPointerEvent(PointerEventPass.Initial).changes.forEach { it.consume() }
    }
}

@Composable
private fun SheetView(sheets: Sheets, entry: SheetEntry) {
    val c = LocalColors.current
    val scope = rememberCoroutineScope()
    val shown = remember { Animatable(0f) }
    var height by remember { mutableIntStateOf(0) }
    val up = spring<Float>(dampingRatio = 0.78f, stiffness = 420f)

    LaunchedEffect(entry.wanted) {
        if (entry.wanted) {
            shown.animateTo(1f, up)
        } else {
            shown.animateTo(0f, tween(180))
            sheets.entries.remove(entry)
        }
    }
    PredictiveBackHandler(enabled = entry.wanted) { progress ->
        try {
            progress.collect { shown.snapTo(1f - it.progress * 0.3f) }
            entry.dismiss()
        } catch (e: CancellationException) {
            scope.launch { shown.animateTo(1f, up) }
            throw e
        }
    }
    val drag = rememberDraggableState { dy ->
        scope.launch { if (height > 0) shown.snapTo((shown.value - dy / height).coerceIn(0f, 1f)) }
    }

    Box(Modifier.fillMaxSize()) {
        Box(
            Modifier
                .fillMaxSize()
                .drawBehind { drawRect(Color.Black, alpha = (0.5f * shown.value).coerceIn(0f, 1f)) }
                // On its way out, it no longer takes taps meant for what's behind.
                .then(
                    if (!entry.wanted) Modifier else Modifier
                        .semantics { contentDescription = "Close" }
                        .clickable(interactionSource = null, indication = null) { entry.dismiss() },
                ),
        )
        Column(
            Modifier
                .align(Alignment.BottomCenter)
                .statusBarsPadding()
                .padding(top = 48.dp)
                .fillMaxWidth()
                .onSizeChanged { height = it.height }
                // Until it's measured it would flash in place.
                .graphicsLayer {
                    alpha = if (height == 0) 0f else 1f
                    translationY = (1f - shown.value) * height
                }
                .surface(28.dp, c.surface, null, strong = true, topOnly = true)
                // Taps on the sheet itself don't fall through to the shade behind. Not `clickable`:
                // that would read the whole sheet out as one button.
                .pointerInput(Unit) { detectTapGestures { } }
                .draggable(
                    drag,
                    Orientation.Vertical,
                    onDragStopped = { velocity ->
                        if (settlesOpen(shown.value, -velocity)) shown.animateTo(1f, up) else entry.dismiss()
                    },
                )
                .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom + WindowInsetsSides.Horizontal))
                .semantics { paneTitle = entry.title ?: "Options" }
                // Nor does a button on it count twice while it leaves.
                .then(if (entry.wanted) Modifier else Modifier.deaf()),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Box(Modifier.padding(top = 10.dp, bottom = Space.s2).width(36.dp).height(4.dp).clip(CircleShape).background(c.border))
            entry.title?.let {
                Text(it, Modifier.fillMaxWidth().padding(horizontal = 22.dp, vertical = 6.dp), fontSize = 18.sp)
            }
            Column(
                Modifier.weight(1f, fill = false).fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = Space.s3),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) { entry.content(this) }
        }
    }
}

// A drawer that pushes the screen aside, follows the finger and the back gesture.
package routee.phone.ui

import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import routee.phone.logic.settlesOpen

class DrawerHandle(private val scope: CoroutineScope) {
    /** How open: 0 closed, 1 open. */
    val shown = Animatable(0f)
    /** Where it's heading. */
    var isOpen by mutableStateOf(false)
        private set

    fun open(velocity: Float = 0f) {
        isOpen = true
        scope.launch { shown.animateTo(1f, spring(dampingRatio = 0.8f, stiffness = 380f), velocity) }
    }

    fun close(velocity: Float = 0f) {
        isOpen = false
        scope.launch { shown.animateTo(0f, spring(dampingRatio = 0.9f, stiffness = 420f), velocity) }
    }

    fun drag(by: Float) {
        scope.launch { shown.snapTo((shown.value + by).coerceIn(0f, 1f)) }
    }
}

@Composable
fun rememberDrawerHandle(): DrawerHandle {
    val scope = rememberCoroutineScope()
    return remember { DrawerHandle(scope) }
}

private val WIDTH = 304.dp

@Composable
fun PushDrawer(state: DrawerHandle, drawer: @Composable () -> Unit, content: @Composable () -> Unit) {
    val c = LocalColors.current
    val focus = LocalFocusManager.current
    val width = with(LocalDensity.current) { WIDTH.toPx() }
    val visible by remember(state) { derivedStateOf { state.isOpen || state.shown.value > 0.001f } }
    val drag = rememberDraggableState { state.drag(it / width) }

    PredictiveBackHandler(enabled = state.isOpen) { progress ->
        try {
            progress.collect { state.shown.snapTo(1f - it.progress * 0.35f) }
            state.close()
        } catch (e: CancellationException) {
            state.open()
            throw e
        }
    }

    Box(
        Modifier.fillMaxSize().then(if (LocalGlass.current == null) Modifier.background(c.surface) else Modifier).draggable(
            drag,
            Orientation.Horizontal,
            onDragStarted = { focus.clearFocus() },
            onDragStopped = { velocity ->
                val v = velocity / width
                if (settlesOpen(state.shown.value, velocity)) state.open(v) else state.close(v)
            },
        ),
    ) {
        if (visible) {
            Box(
                Modifier.width(WIDTH).fillMaxHeight().graphicsLayer {
                    val p = state.shown.value
                    translationX = -width * 0.28f * (1f - p)
                    alpha = 0.3f + 0.7f * p
                },
            ) { drawer() }
        }
        Box(
            Modifier.fillMaxSize().graphicsLayer {
                val p = state.shown.value
                translationX = width * p
                scaleX = 1f - 0.05f * p
                scaleY = 1f - 0.05f * p
                shape = RoundedCornerShape(28.dp.toPx() * p.coerceIn(0f, 1f))
                clip = p > 0f
                shadowElevation = 24.dp.toPx() * p.coerceIn(0f, 1f)
            }.then(if (LocalGlass.current == null) Modifier.background(c.bg) else Modifier),
        ) {
            // Behind an open drawer, the screen reader has nothing to find here.
            Box(Modifier.fillMaxSize().then(if (state.isOpen) Modifier.clearAndSetSemantics {} else Modifier)) { content() }
            if (visible) {
                Box(
                    Modifier
                        .fillMaxSize()
                        .drawBehind { drawRect(Color.Black, alpha = (0.3f * state.shown.value).coerceIn(0f, 1f)) }
                        // Closing, it only dims: the screen takes taps again at once.
                        .then(
                            if (!state.isOpen) Modifier else Modifier
                                .semantics { contentDescription = "Close chats" }
                                .clickable(interactionSource = null, indication = null) { state.close() },
                        ),
                )
            }
        }
    }
}

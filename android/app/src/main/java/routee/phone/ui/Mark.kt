// routee's moving pieces: how things arrive, the working dots, the mark and the call orb.
package routee.phone.ui

import android.animation.ValueAnimator
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.PI
import kotlin.math.sin
import kotlinx.coroutines.delay
import routee.phone.R

/** Comes up from just below, once, if [play]. It's tappable from the start. */
@Composable
fun Modifier.riseIn(play: Boolean = true, wait: Long = 0): Modifier {
    val p = remember { Animatable(if (play) 0f else 1f) }
    LaunchedEffect(Unit) {
        if (p.value < 1f) {
            if (wait > 0 && ValueAnimator.areAnimatorsEnabled()) delay(wait)
            p.animateTo(1f, spring(dampingRatio = 0.75f, stiffness = 380f))
        }
    }
    return graphicsLayer {
        alpha = p.value.coerceIn(0f, 1f)
        translationY = (1f - p.value) * 22.dp.toPx()
    }
}

/** Grows into place with a little overshoot, once, if [play]. */
@Composable
fun Modifier.popIn(play: Boolean = true): Modifier {
    val p = remember { Animatable(if (play) 0f else 1f) }
    LaunchedEffect(Unit) { p.animateTo(1f, spring(dampingRatio = 0.55f, stiffness = 360f)) }
    return graphicsLayer {
        val s = 0.86f + 0.14f * p.value
        scaleX = s
        scaleY = s
        alpha = p.value.coerceIn(0f, 1f)
    }
}

/** A wave running over a square of dots, while something works. */
@Composable
fun Dots(size: Dp = 16.dp) {
    val colour = LocalColors.current.accent
    val t by rememberInfiniteTransition(label = "dots")
        .animateFloat(0f, 1f, infiniteRepeatable(tween(1100, easing = LinearEasing)), label = "wave")
    Canvas(Modifier.size(size)) {
        val step = this.size.width / 3f
        for (row in 0..2) {
            for (col in 0..2) {
                val wave = (sin(2 * PI * (t - (row + col) / 8.0)) + 1) / 2
                drawCircle(
                    colour,
                    radius = step * (0.18f + 0.18f * wave.toFloat()),
                    center = Offset(step * (col + 0.5f), step * (row + 0.5f)),
                    alpha = 0.35f + 0.65f * wave.toFloat(),
                )
            }
        }
    }
}

@Composable
fun Working(label: String = "Working") {
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
        Dots()
        Text(label, color = LocalColors.current.dim, fontSize = 14.sp)
    }
}

/** routee's mark, floating gently. */
@Composable
fun Mark(size: Dp) {
    val t by rememberInfiniteTransition(label = "mark")
        .animateFloat(-1f, 1f, infiniteRepeatable(tween(2600), RepeatMode.Reverse), label = "float")
    Image(
        painterResource(R.drawable.ic_launcher_foreground),
        contentDescription = null,
        Modifier.size(size).graphicsLayer { translationY = t * 4.dp.toPx() },
        colorFilter = ColorFilter.tint(LocalColors.current.accent),
    )
}

/** The mark in rings that swell with the voices on the call. [level] is read every frame. */
@Composable
fun Orb(live: Boolean, level: () -> Float, size: Dp) {
    val colour = LocalColors.current.accent
    var heard by remember { mutableFloatStateOf(0f) }
    LaunchedEffect(live) {
        heard = 0f
        // A loop of our own: "remove animations" has to be asked about.
        if (!live || !ValueAnimator.areAnimatorsEnabled()) return@LaunchedEffect
        while (true) {
            withFrameNanos {
                val now = level()
                heard += (now - heard) * (if (now > heard) 0.4f else 0.1f)
            }
        }
    }
    val breath by rememberInfiniteTransition(label = "orb")
        .animateFloat(0f, 1f, infiniteRepeatable(tween(2200), RepeatMode.Reverse), label = "breath")
    Box(Modifier.size(size), contentAlignment = Alignment.Center) {
        Canvas(Modifier.fillMaxSize()) {
            val half = this.size.minDimension / 2
            for (ring in 3 downTo 1) {
                drawCircle(colour, radius = half * (0.5f + 0.07f * ring + 0.09f * ring * heard + 0.02f * breath), alpha = 0.05f + 0.03f * (3 - ring))
            }
        }
        Mark(size * 0.62f)
    }
}

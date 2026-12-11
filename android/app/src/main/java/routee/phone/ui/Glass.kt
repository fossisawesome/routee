// Liquid glass for the phone: the same lens as the desktop (src/glass.ts), as an AGSL shader on
// Android 13+. A glass surface draws what is behind it (a recorded layer), bends it across a
// curved edge with Snell's law, splits red/green/blue slightly, blurs and saturates it, then adds
// a tint and a rim of light. Android 12 gets blur only; older versions get tint only.
package routee.phone.ui

import android.graphics.RenderEffect
import android.graphics.RuntimeShader
import android.graphics.Shader
import android.os.Build
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.asComposeRenderEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.layer.GraphicsLayer
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import routee.phone.UiStyle
import routee.phone.logic.GlassMode
import routee.phone.logic.Look
import routee.phone.logic.Lens
import routee.phone.logic.cornerRadii
import routee.phone.logic.glassMode
import kotlin.math.max

/** Something glass can see through to: a recorded layer, and where it sits on screen. [below] is drawn first. */
class GlassSource(val layer: GraphicsLayer, val below: GlassSource? = null) {
    var origin by mutableStateOf(Offset.Zero)
}

/** Null in the Routee look: surfaces draw flat. */
val LocalGlass = staticCompositionLocalOf<GlassSource?> { null }

/** Records what this draws into [source], and draws it as usual. Glass must not sit inside what it records. */
fun Modifier.glassSource(source: GlassSource): Modifier = this
    .onGloballyPositioned { source.origin = it.positionInRoot() }
    .drawWithContent {
        source.layer.record(this, layoutDirection, IntSize(size.width.toInt().coerceAtLeast(1), size.height.toInt().coerceAtLeast(1))) {
            this@drawWithContent.drawContent()
        }
        drawLayer(source.layer)
    }

/** The colours the glass backdrop is painted from: the theme's accents over its background. */
@Composable
fun GlassBackdrop(content: @Composable () -> Unit) {
    val c = LocalColors.current
    val layer = rememberGraphicsLayer()
    val source = remember(layer) { GlassSource(layer) }
    CompositionLocalProvider(LocalGlass provides source) {
        androidx.compose.foundation.layout.Box(Modifier.fillMaxSize()) {
            androidx.compose.foundation.layout.Box(
                Modifier.fillMaxSize().glassSource(source).background(c.bg).drawBehind {
                    fun blob(color: Color, x: Float, y: Float, r: Float, a: Float) = drawCircle(
                        Brush.radialGradient(listOf(color.copy(alpha = a), Color.Transparent), Offset(size.width * x, size.height * y), size.maxDimension * r),
                        radius = size.maxDimension * r, center = Offset(size.width * x, size.height * y),
                    )
                    blob(c.accent, 0.1f, 0.06f, 0.55f, 0.6f)
                    blob(c.fg, 0.95f, 0.3f, 0.4f, 0.12f)
                    blob(c.accent, 0.8f, 0.98f, 0.6f, 0.4f)
                    blob(c.ok, 0.2f, 0.75f, 0.4f, 0.22f)
                },
            )
            content()
        }
    }
}

/** A flat surface in the Routee look; in the Glass look, a pane of glass of the same shape. */
@Composable
fun Modifier.surface(corner: Dp, fill: Color, edge: Color?, strong: Boolean = false, topOnly: Boolean = false): Modifier {
    val source = LocalGlass.current
    val shape = if (topOnly) RoundedCornerShape(topStart = corner, topEnd = corner) else RoundedCornerShape(corner)
    if (source != null) return glass(source, corner, shape, fill, strong, topOnly)
    return clip(shape).background(fill).then(if (edge == null) Modifier else Modifier.border(1.dp, edge, shape))
}

@Composable
private fun Modifier.glass(source: GlassSource, corner: Dp, shape: androidx.compose.ui.graphics.Shape, fill: Color, strong: Boolean, topOnly: Boolean): Modifier {
    val layer = rememberGraphicsLayer()
    val cache = remember { EffectCache() }
    var at by remember { mutableStateOf(Offset.Zero) }
    val tint = fill.copy(alpha = if (strong) 0.62f else 0.34f)
    val mode = glassMode(Build.VERSION.SDK_INT)
    return this
        .onGloballyPositioned { at = it.positionInRoot() }
        .clip(shape)
        .drawBehind {
            val w = size.width.toInt()
            val h = size.height.toInt()
            if (w < 2 || h < 2) return@drawBehind
            val radii = cornerRadii(corner.toPx(), size.width, size.height, topOnly)
            // Below Android 12 nothing is recorded or blurred, so the backdrop is not drawn at all: tint only.
            if (mode != GlassMode.TINT) {
                layer.renderEffect = cache.effect(size.width, size.height, radii, density)
                layer.record(this, layoutDirection, IntSize(w, h)) {
                    val chain = generateSequence(source) { it.below }.toList().reversed()
                    for (s in chain) translate(s.origin.x - at.x, s.origin.y - at.y) { drawLayer(s.layer) }
                }
                drawLayer(layer)
            }
            drawRect(tint)
            // The shader draws its own rim on Android 13+; this edge is for the rest. It is inset by half its
            // width so the whole stroke is inside the shape (clipping the path used to cut away its outer half).
            val stroke = 1.5f * density
            val inset = stroke / 2f
            val rimPath = Path().apply {
                addRoundRect(
                    RoundRect(
                        inset, inset, size.width - inset, size.height - inset,
                        CornerRadius(max(radii[0] - inset, 0f)), CornerRadius(max(radii[1] - inset, 0f)),
                        CornerRadius(max(radii[2] - inset, 0f)), CornerRadius(max(radii[3] - inset, 0f)),
                    ),
                )
            }
            drawPath(
                rimPath,
                Brush.linearGradient(
                    listOf(Color.White.copy(alpha = 0.55f), Color.White.copy(alpha = 0.06f), Color.White.copy(alpha = 0.3f)),
                    Offset.Zero, Offset(size.width, size.height),
                ),
                style = Stroke(stroke),
            )
        }
}

/** One render effect per size, so it isn't rebuilt every frame. */
private class EffectCache {
    private var key = ""
    private var value: androidx.compose.ui.graphics.RenderEffect? = null

    fun effect(w: Float, h: Float, radii: FloatArray, density: Float): androidx.compose.ui.graphics.RenderEffect? {
        if (Build.VERSION.SDK_INT < 31) return null
        val k = "$w $h ${radii.joinToString()} $density"
        if (k != key) {
            key = k
            value = build(w, h, radii, density)
        }
        return value
    }

    @androidx.annotation.RequiresApi(31)
    private fun build(w: Float, h: Float, radii: FloatArray, density: Float): androidx.compose.ui.graphics.RenderEffect {
        val blur = RenderEffect.createBlurEffect(3f * density, 3f * density, Shader.TileMode.CLAMP)
        if (Build.VERSION.SDK_INT < 33) return blur.asComposeRenderEffect()
        val bezel = Lens.bezelPx(w, h, density)
        val shader = RuntimeShader(LENS)
        shader.setFloatUniform("size", w, h)
        shader.setFloatUniform("radii", radii[0], radii[1], radii[2], radii[3])
        shader.setFloatUniform("bezel", bezel)
        shader.setFloatUniform("scale", Lens.scalePx(bezel))
        shader.setFloatUniform("ior", Lens.IOR)
        shader.setFloatUniform("rim", 1.5f * density)
        val lens = RenderEffect.createRuntimeShaderEffect(shader, "content")
        // Blur first, then bend: the inner effect runs first.
        return RenderEffect.createChainEffect(lens, blur).asComposeRenderEffect()
    }
}

/**
 * The same lens as src/glass.ts: convex bezel, Snell's law, dispersion, rim light from the top left.
 * Only rimLight and sampleClamp in logic/Glass.kt mirror this shader, and only as test-only copies: no UI code calls them.
 * cornerRadii is called directly by the UI. The shader itself is not unit-tested; change the mirrors with it.
 */
private const val LENS = """
uniform shader content;
uniform float2 size;
uniform float4 radii; // top-left, top-right, bottom-right, bottom-left
uniform float bezel;
uniform float scale;
uniform float ior;
uniform float rim;

float rawBend(float x) {
  float u = max(x, 0.0005);
  float slope = (1.0 - u) / sqrt(1.0 - (1.0 - u) * (1.0 - u));
  float a1 = atan(slope);
  return tan(a1 - asin(sin(a1) / ior));
}

half4 main(float2 p) {
  float2 c = size * 0.5;
  float2 d = p - c;
  float2 s = float2(d.x < 0.0 ? -1.0 : 1.0, d.y < 0.0 ? -1.0 : 1.0);
  float radius = d.y < 0.0 ? (d.x < 0.0 ? radii.x : radii.y) : (d.x < 0.0 ? radii.w : radii.z);
  float2 q = abs(d) - (c - float2(radius));
  float2 n;
  float depth;
  if (q.x > 0.0 && q.y > 0.0) {
    float len = max(length(q), 0.0001);
    depth = radius - len;
    n = s * q / len;
  } else if (q.x > q.y) {
    depth = radius - q.x;
    n = float2(s.x, 0.0);
  } else {
    depth = radius - q.y;
    n = float2(0.0, s.y);
  }
  float m = 0.0;
  if (depth >= 0.0 && depth < bezel) {
    m = min(1.0, rawBend(depth / bezel) / rawBend(0.0));
  }
  float2 shift = -n * m * scale;
  // Clamped to pixel centres inside the layer (see sampleClamp in logic/Glass.kt).
  float2 lo = float2(0.5);
  float2 hi = size - float2(0.5);
  half r = content.eval(clamp(p + shift, lo, hi)).r;
  half g = content.eval(clamp(p + shift * 0.93, lo, hi)).g;
  half b = content.eval(clamp(p + shift * 0.86, lo, hi)).b;
  half3 col = half3(r, g, b);
  float luma = dot(col, half3(0.2126, 0.7152, 0.0722));
  col = mix(half3(luma), col, 1.6);
  float lit = dot(n, float2(-0.7071, -0.7071));
  float spec = pow(abs(lit), 3.0) * (lit > 0.0 ? 1.0 : 0.55) * exp(-max(depth, 0.0) / rim) * 0.85 * step(0.0, depth);
  col = col + half3(spec);
  return half4(col, 1.0);
}
"""

/** Provides the glass backdrop in the Glass look; the plain flat root otherwise. */
@Composable
fun GlassRoot(content: @Composable () -> Unit) {
    if (UiStyle.look == Look.GLASS) GlassBackdrop(content) else content()
}

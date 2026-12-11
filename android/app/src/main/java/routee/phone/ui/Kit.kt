// routee's own controls, on Compose foundation only: no Material anywhere.
package routee.phone.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.IndicationNodeFactory
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.node.DelegatableNode
import androidx.compose.ui.node.DrawModifierNode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import routee.phone.logic.pillUsesGlass

// ---------- text and icons ----------

@Composable
fun Text(
    text: AnnotatedString,
    modifier: Modifier = Modifier,
    color: Color = LocalColors.current.fg,
    fontSize: TextUnit = 16.sp,
    fontWeight: FontWeight? = null,
    fontFamily: FontFamily? = null,
    textAlign: TextAlign = TextAlign.Unspecified,
    maxLines: Int = Int.MAX_VALUE,
    overflow: TextOverflow = TextOverflow.Clip,
    lineHeight: TextUnit = TextUnit.Unspecified,
) {
    BasicText(
        text,
        modifier,
        TextStyle(
            color = color, fontSize = fontSize, fontWeight = fontWeight, fontFamily = fontFamily,
            textAlign = textAlign, lineHeight = lineHeight,
        ),
        overflow = overflow,
        maxLines = maxLines,
    )
}

@Composable
fun Text(
    text: String,
    modifier: Modifier = Modifier,
    color: Color = LocalColors.current.fg,
    fontSize: TextUnit = 16.sp,
    fontWeight: FontWeight? = null,
    fontFamily: FontFamily? = null,
    textAlign: TextAlign = TextAlign.Unspecified,
    maxLines: Int = Int.MAX_VALUE,
    overflow: TextOverflow = TextOverflow.Clip,
    lineHeight: TextUnit = TextUnit.Unspecified,
) {
    Text(AnnotatedString(text), modifier, color, fontSize, fontWeight, fontFamily, textAlign, maxLines, overflow, lineHeight)
}

@Composable
fun Icon(icon: ImageVector, label: String?, modifier: Modifier = Modifier, tint: Color = LocalColors.current.fg) {
    Image(rememberVectorPainter(icon), label, modifier, colorFilter = ColorFilter.tint(tint))
}

// ---------- pressing ----------

/** What every tappable thing shows under a finger: a quick shade that fades off on release. */
class PressShade(private val shade: Color) : IndicationNodeFactory {
    override fun create(interactionSource: InteractionSource): DelegatableNode = ShadeNode(interactionSource, shade)
    override fun equals(other: Any?) = other is PressShade && other.shade == shade
    override fun hashCode() = shade.hashCode()
}

private class ShadeNode(private val source: InteractionSource, private val shade: Color) : Modifier.Node(), DrawModifierNode {
    private val pressed = Animatable(0f)

    override fun onAttach() {
        coroutineScope.launch {
            source.interactions.collectLatest {
                when (it) {
                    is PressInteraction.Press -> pressed.animateTo(1f, tween(60))
                    is PressInteraction.Release -> {
                        // A quick tap still shows.
                        pressed.animateTo(1f, tween(40))
                        pressed.animateTo(0f, tween(220))
                    }
                    is PressInteraction.Cancel -> pressed.animateTo(0f, tween(150))
                }
            }
        }
    }

    override fun ContentDrawScope.draw() {
        drawContent()
        if (pressed.value > 0f) drawRect(shade, alpha = pressed.value)
    }
}

/** Shrinks while [source] is pressed and springs back. Put it before the shape and fill. */
@Composable
fun Modifier.press(source: InteractionSource, depth: Float = 0.95f): Modifier {
    val scale = remember { Animatable(1f) }
    LaunchedEffect(source, depth) {
        val back = spring<Float>(dampingRatio = 0.45f, stiffness = Spring.StiffnessMedium)
        source.interactions.collectLatest {
            when (it) {
                is PressInteraction.Press -> scale.animateTo(depth, tween(80))
                is PressInteraction.Release -> {
                    scale.animateTo(depth, tween(50))
                    scale.animateTo(1f, back)
                }
                is PressInteraction.Cancel -> scale.animateTo(1f, back)
            }
        }
    }
    return graphicsLayer {
        scaleX = scale.value
        scaleY = scale.value
    }
}

// ---------- buttons ----------

@Composable
fun IconTap(icon: ImageVector, label: String, enabled: Boolean = true, tint: Color = LocalColors.current.fg, onClick: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    Box(
        Modifier
            .press(source, 0.85f)
            .size(48.dp)
            .clip(CircleShape)
            .clickable(source, LocalIndication.current, enabled = enabled, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, label, Modifier.size(22.dp), tint = if (enabled) tint else LocalColors.current.dim.copy(alpha = 0.5f))
    }
}

/** [OK] says yes (approve, answer), [END] hangs up; the rest follow the theme's accent. */
enum class Kind { SOLID, QUIET, DANGER, OK, END }

@Composable
fun Pill(label: String, modifier: Modifier = Modifier, kind: Kind = Kind.QUIET, enabled: Boolean = true, onClick: () -> Unit) {
    val c = LocalColors.current
    val (fill, ink) = when (kind) {
        Kind.SOLID -> c.accent to c.onAccent
        Kind.OK -> c.ok to c.onOk
        Kind.END -> c.err to c.onErr
        Kind.DANGER -> c.fill to c.err
        Kind.QUIET -> c.fill to c.fg
    }
    val source = remember { MutableInteractionSource() }
    val background by animateColorAsState(if (enabled) fill else c.fill, label = "pill")
    Box(
        modifier
            .press(source)
            .clip(CircleShape)
            .then(
                if (pillUsesGlass(LocalGlass.current != null, kind == Kind.QUIET || kind == Kind.DANGER, enabled)) Modifier.surface(100.dp, c.surface, null)
                else Modifier.background(background),
            )
            .clickable(source, LocalIndication.current, enabled = enabled, role = Role.Button, onClick = onClick)
            .heightIn(min = 48.dp)
            .padding(horizontal = 18.dp, vertical = Space.s3),
        contentAlignment = Alignment.Center,
    ) {
        Text(label, color = if (enabled) ink else c.dim, fontSize = TypeScale.fsLg, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

// ---------- boxes ----------

/** A quiet box with a hairline border. */
@Composable
fun Panel(modifier: Modifier = Modifier, edge: Color = LocalColors.current.border, content: @Composable () -> Unit) {
    val c = LocalColors.current
    val shape = RoundedCornerShape(18.dp)
    Column(
        modifier.fillMaxWidth().surface(18.dp, c.surface, edge)
            // Glass has no hairline, but a warning edge must still show.
            .then(if (LocalGlass.current != null && edge != c.border) Modifier.border(1.dp, edge, shape) else Modifier)
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(Space.s2),
    ) { content() }
}

@Composable
fun TopBar(title: String, left: @Composable () -> Unit, right: @Composable () -> Unit = { Box(Modifier.size(48.dp)) }) {
    Row(Modifier.fillMaxWidth().height(56.dp).padding(horizontal = Space.s1), verticalAlignment = Alignment.CenterVertically) {
        left()
        Text(title, Modifier.weight(1f).padding(horizontal = Space.s2), fontSize = 17.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
        right()
    }
}

/** A one-line text box; its edge takes the accent while you're in it. */
@Composable
fun Field(value: String, onValue: (String) -> Unit, hint: String, modifier: Modifier = Modifier, leading: ImageVector? = null) {
    val c = LocalColors.current
    var focused by remember { mutableStateOf(false) }
    val edge by animateColorAsState(if (focused) c.accent else c.border, label = "edge")
    val lift by animateFloatAsState(if (focused) 1.015f else 1f, label = "lift")
    val shape = RoundedCornerShape(Radius.rLg)
    BasicTextField(
        value,
        onValue,
        modifier.onFocusChanged { focused = it.isFocused },
        singleLine = true,
        textStyle = TextStyle(color = c.fg, fontSize = 16.sp),
        cursorBrush = SolidColor(c.accent),
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
        decorationBox = { field ->
            Row(
                Modifier
                    .fillMaxWidth()
                    .graphicsLayer { scaleY = lift }
                    .clip(shape)
                    .background(c.bg)
                    .border(1.dp, edge, shape)
                    .heightIn(min = 48.dp)
                    .padding(horizontal = 14.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (leading != null) {
                    Icon(leading, null, Modifier.size(18.dp), tint = c.dim)
                    Spacer(Modifier.width(10.dp))
                }
                Box(Modifier.weight(1f)) {
                    if (value.isEmpty()) Text(hint, color = c.dim)
                    field()
                }
            }
        },
    )
}

package routee.phone.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.LocalIndication
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.text.selection.LocalTextSelectionColors
import androidx.compose.foundation.text.selection.TextSelectionColors
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.addPathNodes
import androidx.compose.ui.unit.dp
import routee.phone.Palette

/** The desktop's colours ([Palette]), for Compose. */
data class Colors(
    val bg: Color,
    val surface: Color,
    val border: Color,
    val fg: Color,
    val dim: Color,
    val accent: Color,
    val onAccent: Color,
    val ok: Color,
    val warn: Color,
    val err: Color,
    val fill: Color,
    val onOk: Color,
    val onErr: Color,
)

private fun colors() = Colors(
    Color(Palette.bg), Color(Palette.surface), Color(Palette.border), Color(Palette.fg), Color(Palette.dim),
    Color(Palette.accent), Color(Palette.onAccent), Color(Palette.ok), Color(Palette.warn), Color(Palette.err), Color(Palette.fill),
    Color(Palette.on(Palette.ok)), Color(Palette.on(Palette.err)),
)

val LocalColors = staticCompositionLocalOf { colors() }

@Composable
fun RouteeTheme(content: @Composable () -> Unit) {
    var version by remember { mutableIntStateOf(0) }
    DisposableEffect(Unit) {
        val listener: () -> Unit = { version++ }
        Palette.listeners.add(listener)
        onDispose { Palette.listeners.remove(listener) }
    }
    val c = remember(version) { colors() }
    val base = if (Palette.light) lightColorScheme() else darkColorScheme()
    val scheme = base.copy(
        primary = c.accent, onPrimary = c.onAccent, background = c.bg, onBackground = c.fg,
        surface = c.bg, onSurface = c.fg, surfaceVariant = c.surface, onSurfaceVariant = c.dim,
        surfaceContainerLowest = c.bg, surfaceContainerLow = c.surface, surfaceContainer = c.surface,
        surfaceContainerHigh = c.surface, surfaceContainerHighest = c.surface,
        outline = c.border, outlineVariant = c.border, error = c.err,
    )
    MaterialTheme(colorScheme = scheme) {
        CompositionLocalProvider(
            LocalColors provides c,
            LocalIndication provides PressShade(c.fg.copy(alpha = 0.08f)),
            LocalTextSelectionColors provides TextSelectionColors(c.accent, c.accent.copy(alpha = 0.35f)),
        ) {
            Box(Modifier.fillMaxSize().background(c.bg)) { content() }
        }
    }
}

// ---------- icons: the desktop's line icons (src/icons.ts), on a 24 grid ----------

private fun line(name: String, vararg paths: String): ImageVector {
    val b = ImageVector.Builder(name, 24.dp, 24.dp, 24f, 24f)
    for (d in paths) {
        b.addPath(
            pathData = addPathNodes(d),
            stroke = SolidColor(Color.Black),
            strokeLineWidth = 1.6f,
            strokeLineCap = StrokeCap.Round,
            strokeLineJoin = StrokeJoin.Round,
        )
    }
    return b.build()
}

object Icons {
    val menu = line("menu", "M4 7h16", "M4 12h16", "M4 17h16")
    val plus = line("plus", "M12 5v14", "M5 12h14")
    val search = line("search", "M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14Z", "M20 20l-4-4")
    val chevron = line("chevron", "M9 6l6 6-6 6")
    val down = line("down", "M6 9l6 6 6-6")
    val back = line("back", "M15 6l-6 6 6 6")
    val folder = line("folder", "M3.5 7A1.5 1.5 0 0 1 5 5.5h4l2 2h8A1.5 1.5 0 0 1 20.5 9v8.5A1.5 1.5 0 0 1 19 19H5a1.5 1.5 0 0 1-1.5-1.5Z")
    val stop = line("stop", "M7 7h10v10H7Z")
    val send = line("send", "M12 19V5", "M6 11l6-6 6 6")
    val mic = line("mic", "M12 15a3 3 0 0 0 3-3V7a3 3 0 0 0-6 0v5a3 3 0 0 0 3 3Z", "M6 11.5a6 6 0 0 0 12 0", "M12 17.5V21")
    val chat = line("chat", "M6 4.5h12A2 2 0 0 1 20 6.5v9a2 2 0 0 1-2 2h-7l-4.5 3v-3H6a2 2 0 0 1-2-2v-9a2 2 0 0 1 2-2Z")
    val settings = line(
        "settings", "M4 7h9", "M17 7h3", "M15 9.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5Z", "M4 17h3", "M11 17h9",
        "M9 19.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5Z",
    )
    val close = line("close", "M6 6l12 12", "M18 6L6 18")
    val check = line("check", "M5 12.5l4.5 4.5L19 7.5")
    val pencil = line("pencil", "M4 20l1-4L16 5l3 3L8 19Z", "M14 7l3 3")
    val trash = line("trash", "M4.5 7h15", "M9.5 7V5h5v2", "M6.5 7l1 12.5h9l1-12.5")
}

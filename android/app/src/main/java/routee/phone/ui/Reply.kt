// A reply, as markdown, in routee's colours.
package routee.phone.ui

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.sp
import com.mikepenz.markdown.compose.Markdown
import com.mikepenz.markdown.model.DefaultMarkdownColors
import com.mikepenz.markdown.model.DefaultMarkdownTypography
import com.mikepenz.markdown.model.rememberMarkdownState

/** Links open in the browser, and only https ones. Nothing here makes the phone fetch. */
@Composable
internal fun Reply(text: String) {
    val system = LocalUriHandler.current
    val https = remember(system) {
        object : UriHandler {
            override fun openUri(uri: String) {
                if (uri.startsWith("https://", ignoreCase = true)) runCatching { system.openUri(uri) }
            }
        }
    }
    val c = LocalColors.current
    val colors = remember(c) {
        DefaultMarkdownColors(
            text = c.fg, codeText = c.fg, inlineCodeText = c.fg, linkText = c.accent, codeBackground = c.surface,
            inlineCodeBackground = c.fill, dividerColor = c.border, tableText = c.fg, tableBackground = c.surface,
        )
    }
    val typography = remember(c) {
        val body = TextStyle(color = c.fg, fontSize = 16.sp, lineHeight = 24.sp)
        val code = body.copy(fontFamily = FontFamily.Monospace, fontSize = TypeScale.fsMd, lineHeight = 19.sp)
        fun heading(size: Int) = body.copy(fontSize = size.sp, lineHeight = (size + 7).sp, fontWeight = FontWeight.SemiBold)
        val link = SpanStyle(color = c.accent, textDecoration = TextDecoration.Underline)
        DefaultMarkdownTypography(
            h1 = heading(21), h2 = heading(19), h3 = heading(17), h4 = heading(16), h5 = heading(15), h6 = heading(15),
            text = body, code = code, inlineCode = code.copy(fontSize = 14.sp, lineHeight = 24.sp),
            quote = body.copy(color = c.dim), paragraph = body, ordered = body, bullet = body, list = body,
            link = body.copy(color = c.accent, textDecoration = TextDecoration.Underline),
            textLink = TextLinkStyles(style = link), table = body,
        )
    }
    // Parsed here and now: in the background, text still being written would blink out each time.
    val parsed = rememberMarkdownState(text, immediate = true)
    CompositionLocalProvider(LocalUriHandler provides https) {
        SelectionContainer {
            Markdown(parsed, colors, typography, Modifier.fillMaxWidth())
        }
    }
}

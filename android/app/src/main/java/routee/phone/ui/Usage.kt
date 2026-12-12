package routee.phone.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.horizontalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.dp
import routee.phone.logic.ringLabel
import routee.phone.logic.sweepDegrees
import uniffi.routee_phone.UsageTabInfo
import uniffi.routee_phone.RingInfo
import uniffi.routee_phone.TokenSourceInfo
import routee.phone.logic.TokenRange
import routee.phone.logic.kfmt
import routee.phone.logic.tokenBars
import routee.phone.logic.tokenSources
import java.time.LocalDate
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.height
import androidx.compose.ui.text.font.FontWeight
import routee.phone.logic.pickTab
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics

/** The usage rings above the prompt box, with a tab for each account when there are several. */
@Composable
fun UsageStrip(tabs: List<UsageTabInfo>) {
    if (tabs.isEmpty()) return
    val c = LocalColors.current
    val now = System.currentTimeMillis() / 1000
    var picked by remember { mutableStateOf<String?>(null) }
    val names = tabs.map { it.name }
    val tab = tabs[pickTab(names, tabs.firstOrNull { it.active }?.name, picked)]
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 18.dp, vertical = 2.dp),
        horizontalArrangement = Arrangement.spacedBy(14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (tabs.size > 1) {
            Row(horizontalArrangement = Arrangement.spacedBy(2.dp), modifier = Modifier.semantics { contentDescription = "Account" }) {
                for (t in tabs) {
                    val on = t === tab
                    Text(
                        t.name,
                        Modifier
                            .clip(RoundedCornerShape(6.dp))
                            .background(if (on) c.surface else Color.Transparent)
                            .clickable(role = Role.Tab) { picked = t.name }
                            .semantics { selected = on }
                            .heightIn(min = 32.dp)
                            .padding(horizontal = Space.s2, vertical = 6.dp),
                        color = if (on) c.fg else c.dim,
                        fontSize = TypeScale.fsSm,
                        maxLines = 1,
                    )
                }
            }
        }
        for (r in tab.rings) RingView(r, now)
    }
}

@Composable
private fun RingView(r: RingInfo, now: Long) {
    val c = LocalColors.current
    val color = when (r.tone) { "err" -> c.err; "warn" -> c.warn; else -> c.dim }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Canvas(Modifier.size(18.dp)) {
            val w = 2.5.dp.toPx()
            val box = Size(size.width - w, size.height - w)
            val at = Offset(w / 2, w / 2)
            drawArc(color.copy(alpha = 0.2f), 0f, 360f, false, at, box, style = Stroke(w))
            if (r.pct != null) drawArc(color, -90f, sweepDegrees(r.pct?.toInt()), false, at, box, style = Stroke(w, cap = StrokeCap.Round))
        }
        Text(ringLabel(r.label, r.text, r.reset, now), color = color, fontSize = TypeScale.fsSm)
    }
}

/** Settings: each account's rings with their resets, then a bar graph of output tokens. */
@Composable
fun UsagePanel(tabs: List<UsageTabInfo>, tokens: List<TokenSourceInfo>) {
    val c = LocalColors.current
    val now = System.currentTimeMillis() / 1000
    var range by remember { mutableStateOf(TokenRange.WEEK) }
    var source by remember { mutableStateOf<String?>(null) }
    val log = remember(tokens) { tokens.associate { s -> s.name to s.days.associate { it.day to it.tokens.toLong() } } }
    val names = remember(log) { tokenSources(log) }
    val shown = source?.takeIf { it in names }
    val bars = remember(log, shown, range) { tokenBars(log, shown, range, LocalDate.now()) }
    val max = maxOf(1L, bars.maxOfOrNull { it.tokens } ?: 0L)
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        for (t in tabs) {
            Text(t.name, fontWeight = FontWeight.SemiBold, fontSize = TypeScale.fsMd)
            if (t.rings.isEmpty()) Text("No token budget set.", color = c.dim, fontSize = TypeScale.fsSm)
            for (r in t.rings.filter { it.label != "Spend today" }) RingView(r, now)
        }
        tabs.firstOrNull()?.rings?.firstOrNull { it.label == "Spend today" }?.let {
            Text("API spend", fontWeight = FontWeight.SemiBold, fontSize = TypeScale.fsMd)
            RingView(it, now)
        }
        Text("Output tokens", fontWeight = FontWeight.SemiBold, fontSize = TypeScale.fsMd)
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(2.dp)) {
            for (rg in TokenRange.values()) Chip(rg.label, range == rg) { range = rg }
        }
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(2.dp)) {
            Chip("All accounts", shown == null) { source = null }
            for (n in names) Chip(n, shown == n) { source = n }
        }
        Text("${kfmt(bars.sumOf { it.tokens })} output tokens", fontSize = TypeScale.fsMd)
        Row(Modifier.fillMaxWidth().height(140.dp).semantics { contentDescription = "Output tokens, ${bars.sumOf { it.tokens }} in total" }, horizontalArrangement = Arrangement.spacedBy(2.dp), verticalAlignment = Alignment.Bottom) {
            for (b in bars) {
                val f = if (b.tokens == 0L) 0f else maxOf(0.02f, b.tokens.toFloat() / max)
                Box(Modifier.weight(1f).fillMaxHeight(), contentAlignment = Alignment.BottomCenter) {
                    Box(Modifier.fillMaxWidth().fillMaxHeight(f).clip(RoundedCornerShape(topStart = 3.dp, topEnd = 3.dp)).background(c.accent))
                }
            }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Text(bars.first().label, color = c.dim, fontSize = TypeScale.fsSm)
            Text(bars.last().label, color = c.dim, fontSize = TypeScale.fsSm)
        }
        Text("Counts replies only, not what you send.", color = c.dim, fontSize = TypeScale.fsSm)
    }
}

@Composable
private fun Chip(label: String, on: Boolean, onClick: () -> Unit) {
    val c = LocalColors.current
    Text(
        label,
        Modifier
            .clip(RoundedCornerShape(6.dp))
            .background(if (on) c.surface else Color.Transparent)
            .clickable(role = Role.Tab, onClick = onClick)
            .semantics { selected = on }
            .heightIn(min = 32.dp)
            .padding(horizontal = Space.s2, vertical = 6.dp),
        color = if (on) c.fg else c.dim,
        fontSize = TypeScale.fsSm,
        maxLines = 1,
    )
}

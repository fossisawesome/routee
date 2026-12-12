package routee.phone.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** A flat surface: [fill] inside a rounded shape, with an optional 1dp [edge]. [topOnly] keeps the bottom corners square. */
fun Modifier.surface(corner: Dp, fill: Color, edge: Color?, topOnly: Boolean = false): Modifier {
    val shape = if (topOnly) RoundedCornerShape(topStart = corner, topEnd = corner) else RoundedCornerShape(corner)
    return clip(shape).background(fill).then(if (edge == null) Modifier else Modifier.border(1.dp, edge, shape))
}

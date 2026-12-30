package sh.transom.theme

import androidx.compose.foundation.border
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/**
 * The web's `textarea`: [lines] lines tall at least, ruled, with the accent's outline while
 * focused. [typed] holds what the person types, and [label] is what a screen reader calls it.
 */
@Composable
fun TextBox(
    typed: TextFieldState,
    label: String,
    modifier: Modifier = Modifier,
    lines: Int = 3,
) {
    val interaction = remember { MutableInteractionSource() }
    val focused by interaction.collectIsFocusedAsState()
    val colors = MaterialTheme.colorScheme
    BasicTextField(
        state = typed,
        modifier =
            modifier
                .fillMaxWidth()
                .semantics { contentDescription = label }
                .border(
                    if (focused) 2.dp else 1.dp,
                    if (focused) colors.primary else colors.outline,
                    RoundedCornerShape(4.dp),
                )
                .padding(horizontal = 10.dp, vertical = 8.dp),
        textStyle =
            TextStyle(color = colors.onSurface, fontSize = 16.sp, lineHeight = BodyLineHeight),
        cursorBrush = SolidColor(colors.primary),
        lineLimits = TextFieldLineLimits.MultiLine(minHeightInLines = lines),
        interactionSource = interaction,
    )
}

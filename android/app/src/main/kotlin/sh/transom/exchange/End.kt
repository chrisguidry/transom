package sh.transom.exchange

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import sh.transom.R
import sh.transom.theme.ActionButton
import sh.transom.theme.BodyLineHeight
import sh.transom.theme.ButtonKind

/**
 * The quiet End button of an ongoing exchange, which first asks in its place who the end is for:
 * "End for everyone in @homelab?" when the exchange went to [group], a group the person is in, and
 * otherwise "End for @chris?", naming [to]. The server cannot undo an end, so there is no Undo, and
 * [onEnd] runs only once the person confirms.
 */
@Composable
internal fun End(to: String, group: Boolean, onEnd: () -> Unit) {
    var asking by rememberSaveable { mutableStateOf(false) }
    if (!asking) {
        ActionButton(stringResource(R.string.end), { asking = true }, kind = ButtonKind.Quiet)
        return
    }
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(
            stringResource(if (group) R.string.end_for_group else R.string.end_for, to),
            lineHeight = BodyLineHeight,
        )
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            ActionButton(
                stringResource(R.string.end),
                {
                    asking = false
                    onEnd()
                },
                kind = ButtonKind.Primary,
            )
            ActionButton(
                stringResource(R.string.end_cancel),
                { asking = false },
                kind = ButtonKind.Quiet,
            )
        }
    }
}

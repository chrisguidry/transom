package sh.transom.writing

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.flow.map
import sh.transom.Account
import sh.transom.Place
import sh.transom.R
import sh.transom.exchange.title
import sh.transom.inbox.SectionHeader
import sh.transom.inbox.fire
import sh.transom.pictures.PartyPicture
import sh.transom.pictures.Pictures
import sh.transom.theme.ActionButton
import sh.transom.theme.BodyLineHeight
import sh.transom.theme.ButtonKind
import sh.transom.theme.MetaText
import sh.transom.theme.PageHeading

/**
 * The message this person wrote on the phone with [key], while the server does not have it. Once it
 * does, [onSent] opens the exchange it made. When the server refused it for good, the screen says
 * why, and the person can change it, which [onChange] opens as a new message in its place, or drop
 * it. They can also drop one that a try to send failed for, and the screen says that the server may
 * have it all the same: a try can fail after the server took it. [onGone] closes the screen of a
 * message that is dropped.
 */
@Composable
internal fun UnsentScreen(
    account: Account,
    key: String,
    onSent: (String) -> Unit,
    onChange: (Place.NewMessage) -> Unit,
    onGone: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val found by
        remember(account, key) { account.store.unsent(key).map { Found(it) } }
            .collectAsStateWithLifecycle(null)
    val message = (found ?: return).message
    val exchange = message?.exchange
    LaunchedEffect(message == null, exchange) {
        if (message == null) onGone()
        exchange?.let {
            onSent(it)
            account.background { account.outbox.drop(key) }
        }
    }
    if (message == null || exchange != null) return
    Column(
        modifier
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = 24.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            PartyPicture(account.pictures, message.picture, message.to, 40.dp)
            MetaText(AnnotatedString(stringResource(R.string.unsent_to, message.to)))
        }
        PageHeading(message.message.title)
        Text(message.text, lineHeight = BodyLineHeight)
        val refused = message.refused
        val drop = { account.background { account.outbox.drop(key) } }
        if (refused == null) {
            MetaText(AnnotatedString(stringResource(R.string.unsent_note)))
            if (message.tried) {
                MetaText(AnnotatedString(stringResource(R.string.unsent_tried)))
                ActionButton(
                    stringResource(R.string.unsent_drop),
                    { drop() },
                    kind = ButtonKind.Quiet,
                )
            }
        } else {
            Text(stringResource(R.string.unsent_refused, refused), color = fire(), fontSize = 14.sp)
            ChangeOrDrop(onChange = { onChange(message.change) }, onDrop = { drop() })
        }
    }
}

/** What the person can do with a message the server refused. */
@Composable
private fun ChangeOrDrop(onChange: () -> Unit, onDrop: () -> Unit) {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        ActionButton(stringResource(R.string.unsent_change), onChange)
        ActionButton(stringResource(R.string.unsent_drop), onDrop, kind = ButtonKind.Quiet)
    }
}

/** What the phone has of a message once it has looked, which is nothing for one dropped. */
private class Found(val message: Unsent?)

/** What the inbox does with a message that is not sent. */
class UnsentActions(
    /** Opens it by its key. */
    val onOpen: (String) -> Unit = {},
    /** Opens the new message that changes it. */
    val onChange: (Place.NewMessage) -> Unit = {},
    /** Drops it by its key. */
    val onDrop: (String) -> Unit = {},
)

/**
 * The [messages] the server does not have, under [label], in the inbox: each by its first line and
 * whom it is to, and one the server refused with why, and Change and Drop.
 */
internal fun LazyListScope.unsentSection(
    label: String,
    messages: List<Unsent>,
    pictures: Pictures,
    actions: UnsentActions,
) {
    if (messages.isEmpty()) return
    item(key = "unsent") { SectionHeader(label, null) }
    items(messages, key = { it.key }) { UnsentRow(it, pictures, actions) }
}

@Composable
private fun UnsentRow(message: Unsent, pictures: Pictures, actions: UnsentActions) {
    Column {
        Row(
            Modifier.fillMaxWidth()
                .clickable { actions.onOpen(message.key) }
                .padding(horizontal = 4.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            PartyPicture(pictures, message.picture, message.to, 40.dp)
            Column(Modifier.weight(1f)) {
                Text(
                    message.message.title,
                    fontSize = 16.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                val refused = message.refused
                Text(
                    if (refused == null) stringResource(R.string.unsent_row, message.recipient)
                    else stringResource(R.string.unsent_refused_row, message.recipient, refused),
                    color =
                        if (refused == null) MaterialTheme.colorScheme.onSurfaceVariant else fire(),
                    fontSize = 13.sp,
                    fontStyle = FontStyle.Italic,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                if (refused != null) {
                    ChangeOrDrop(
                        onChange = { actions.onChange(message.change) },
                        onDrop = { actions.onDrop(message.key) },
                    )
                }
            }
        }
        HorizontalDivider(thickness = 1.dp, color = MaterialTheme.colorScheme.outline)
    }
}

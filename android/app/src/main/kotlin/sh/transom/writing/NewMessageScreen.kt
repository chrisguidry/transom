package sh.transom.writing

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.RadioButtonDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.Job
import sh.transom.Account
import sh.transom.Place
import sh.transom.R
import sh.transom.pictures.PartyPicture
import sh.transom.pictures.Pictures
import sh.transom.theme.ActionButton
import sh.transom.theme.BodyLineHeight
import sh.transom.theme.ButtonKind
import sh.transom.theme.LineField
import sh.transom.theme.PageHeading
import sh.transom.theme.TextBox

/**
 * A new message, as the web's: whom it is to, from the person's contacts or by a name they type,
 * what it says, whether it asks for an answer or just tells, and Send. It begins as [draft] says,
 * and what the person has written since is in its saved state, which outlives the phone turning and
 * the process.
 *
 * Send queues it in the outbox, so it needs no connection, and calls [onSent] with its key. The
 * message is queued as the account's own work, so leaving the screen does not stop it halfway. When
 * the activity is made again before [onSent] is called, as when the phone turns, the screen that
 * comes back queues the message again under the same key, which queues nothing twice, and goes on.
 */
@Composable
internal fun NewMessageScreen(
    account: Account,
    draft: Place.NewMessage,
    onSent: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val to = rememberTextFieldState(draft.to)
    val message = rememberTextFieldState(draft.text)
    var asks by rememberSaveable { mutableStateOf(draft.asks) }
    var sending by rememberSaveable { mutableStateOf(false) }
    var queueing by remember { mutableStateOf<Job?>(null) }
    var writing by remember { mutableStateOf(false) }
    val focus = LocalFocusManager.current
    val messageBox = remember { FocusRequester() }
    // Every name is in lowercase.
    val name = to.text.toString().trim().removePrefix("@").lowercase()
    val text = message.text.toString().trim()
    // Each thing they could say has a key of its own, and a refused message sent again as it was
    // keeps the one it had.
    val key =
        rememberSaveable(name, text, asks) {
            draft.instead?.takeIf { draft.says(name, text, asks) } ?: newKey()
        }
    val queue = {
        account.background { account.outbox.write(name, text, asks, key, draft.instead) }
    }
    LaunchedEffect(sending) {
        if (sending) {
            (queueing ?: queue()).join()
            onSent(key)
        }
    }
    Column(
        modifier
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = 24.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        PageHeading(stringResource(R.string.new_message), Modifier.padding(top = 4.dp))
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            val label = stringResource(R.string.new_message_to)
            Label(label)
            LineField(
                to,
                label,
                stringResource(R.string.new_message_name),
                onGo = messageBox::requestFocus,
                Modifier.fillMaxWidth(),
            )
            Recipients(account, name, named = writing) {
                to.setTextAndPlaceCursorAtEnd(it.name)
                messageBox.requestFocus()
            }
        }
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            val label = stringResource(R.string.new_message_text)
            Label(label)
            TextBox(
                message,
                label,
                Modifier.focusRequester(messageBox).onFocusChanged { writing = it.isFocused },
                lines = 5,
            )
        }
        Row(
            Modifier.selectableGroup(),
            horizontalArrangement = Arrangement.spacedBy(24.dp),
        ) {
            Kind(stringResource(R.string.new_message_ask), asks) { asks = true }
            Kind(stringResource(R.string.new_message_tell), !asks) { asks = false }
        }
        ActionButton(
            stringResource(R.string.new_message_send),
            {
                // Nothing is sent twice by a second tap before the screen closes.
                sending = true
                focus.clearFocus()
                queueing = queue()
            },
            kind = ButtonKind.Primary,
            enabled = name.isNotEmpty() && text.isNotEmpty() && !sending,
        )
    }
}

@Composable
private fun Label(text: String) {
    Text(text, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

/**
 * The contacts that [name], what the person has typed so far, could be, which a tap chooses with
 * [onChoose], or once it is all of a contact's name, that one. Before they type, it is the first
 * few, whom they wrote to last, so the message is not a long way down. A name that is no contact's
 * may be someone's whom transom asks first, and the screen says the message waits for them once the
 * name can be no contact's, or once it is [named]: the person has gone on from it to the message.
 */
@Composable
private fun Recipients(
    account: Account,
    name: String,
    named: Boolean,
    onChoose: (Contact) -> Unit,
) {
    LaunchedEffect(account) { account.contacts.refresh() }
    val kept by account.contacts.all.collectAsStateWithLifecycle(null)
    val contacts = kept ?: return
    val chosen = contacts.find { it.name == name }
    val offered =
        when {
            chosen != null -> listOf(chosen)
            name.isEmpty() -> contacts.take(FIRST_CONTACTS)
            else -> contacts.filter { it.matches(name) }
        }
    val label = stringResource(R.string.new_message_contacts)
    Column {
        Column(Modifier.selectableGroup().semantics { contentDescription = label }) {
            offered.forEach { Offered(it, account.pictures, chosen = it == chosen, onChoose) }
        }
        if (name.isNotEmpty() && chosen == null && (named || offered.isEmpty())) {
            Text(
                stringResource(R.string.new_message_held, name),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                fontSize = 14.sp,
                lineHeight = BodyLineHeight,
            )
        }
    }
}

/** How many contacts show before the person types. */
private const val FIRST_CONTACTS = 8

/** One contact, by its picture and its display name beside its handle, in bold once [chosen]. */
@Composable
private fun Offered(
    contact: Contact,
    pictures: Pictures,
    chosen: Boolean,
    onChoose: (Contact) -> Unit,
) {
    Row(
        Modifier.fillMaxWidth()
            .selectable(chosen) { onChoose(contact) }
            .heightIn(min = 48.dp)
            .padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        PartyPicture(pictures, contact.picture, contact.shown, 32.dp)
        Text(contact.shown, fontWeight = if (chosen) FontWeight.SemiBold else null, maxLines = 1)
        if (contact.displayName != null) {
            Text(
                stringResource(R.string.who, contact.name),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                fontSize = 14.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** One of the two kinds of message, a radio button with its [text], both of which choose it. */
@Composable
private fun Kind(text: String, selected: Boolean, onClick: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Row(
        Modifier.selectable(selected, role = Role.RadioButton, onClick = onClick)
            .heightIn(min = 48.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        RadioButton(
            selected,
            // The row chooses it, so the button itself only shows the choice.
            onClick = null,
            colors =
                RadioButtonDefaults.colors(
                    selectedColor = colors.primary,
                    unselectedColor = colors.onSurfaceVariant,
                ),
        )
        Text(text)
    }
}

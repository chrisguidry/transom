package sh.transom.inbox

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import sh.transom.R
import sh.transom.exchange.ago
import sh.transom.exchange.disposition
import sh.transom.exchange.title
import sh.transom.pictures.Badged
import sh.transom.pictures.PartyPicture
import sh.transom.pictures.Pictures
import sh.transom.sync.Inbox
import sh.transom.sync.Listing
import sh.transom.sync.Ongoing

/** What the Ongoing section shows beyond its first rows, which the person chose to see. */
internal class Opened(
    /** Whether every row shows, rather than the first five and "Show N more ongoing". */
    val all: Boolean,
    val onAll: () -> Unit,
    /** The titles of the merged rows that show their members in their place. */
    val merged: Set<String>,
    val onMerged: (String) -> Unit,
)

/**
 * [inbox]'s Ongoing section for [name], with its own Mark all read while any of its rows is unread,
 * or nothing when no situation is going on. It shows the rows that [Ongoing] makes: each in full,
 * or on one line when [Ongoing.Row.compact]. A merged row, such as `KubePodCrashLooping × 22`,
 * offers no choices, and tapping it shows its members in its place, as [opened] keeps.
 */
internal fun LazyListScope.ongoingSection(
    name: String,
    inbox: Inbox,
    pictures: Pictures,
    actions: InboxActions,
    opened: Opened,
) {
    val ongoing = inbox.ongoing
    if (ongoing.entries.isEmpty()) return
    item(key = "ongoing") {
        val markAll: (@Composable () -> Unit)? =
            if (ongoing.markable.isEmpty()) null
            else {
                {
                    MarkAll(stringResource(R.string.mark_all_read)) {
                        actions.onRead(ongoing.markable)
                    }
                }
            }
        SectionHeader(stringResource(R.string.inbox_ongoing, ongoing.entries.size), markAll)
    }
    val rows = if (opened.all) ongoing.rows else ongoing.shown
    for (row in rows) {
        val title = row.entry.exchange.message.title
        when {
            row.merged && title in opened.merged ->
                items(row.members, key = { it.exchange.id }) {
                    InboxRow(Listing(listOf(it)), name, false, pictures, inbox, actions, true)
                }
            row.merged ->
                item(key = "merged:$title") {
                    Merged(row, name, pictures, inbox) { opened.onMerged(title) }
                }
            row.compact -> item(key = row.entry.exchange.id) { OneLine(row, inbox, actions) }
            else ->
                item(key = row.entry.exchange.id) {
                    InboxRow(
                        Listing(listOf(row.entry)),
                        name,
                        false,
                        pictures,
                        inbox,
                        actions,
                        true,
                    )
                }
        }
    }
    if (!opened.all && ongoing.more.isNotEmpty()) {
        item(key = "more-ongoing") {
            val more = ongoing.more.size
            Text(
                pluralStringResource(R.plurals.inbox_more_ongoing, more, more),
                Modifier.fillMaxWidth()
                    .clickable(onClick = opened.onAll)
                    .heightIn(min = 48.dp)
                    .padding(vertical = 14.dp),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                fontSize = 14.sp,
            )
        }
    }
}

/**
 * A merged row: the title its members share, with how many there are, the time of the first, who
 * sent it, and the unread dot while any member is unread. [onOpen] shows the members.
 */
@Composable
private fun Merged(
    row: Ongoing.Row,
    name: String,
    pictures: Pictures,
    inbox: Inbox,
    onOpen: () -> Unit,
) {
    val exchange = row.entry.exchange
    val (picture, party) = picture(row.entry, name)
    val unread = row.members.any { it.read == false }
    Column {
        Row(
            Modifier.fillMaxWidth()
                .clickable(onClick = onOpen)
                .heightIn(min = 60.dp)
                .padding(horizontal = 4.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Badged(exchange.disposition, 16.dp) { PartyPicture(pictures, picture, party, 32.dp) }
            Column(Modifier.weight(1f)) {
                TitleLine(
                    stringResource(R.string.inbox_merged, exchange.message.title, row.members.size),
                    exchange.updated.ago(inbox.now),
                    bold = unread,
                    unread,
                )
                Text(
                    party,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    fontSize = 13.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        HorizontalDivider(thickness = 1.dp, color = MaterialTheme.colorScheme.outline)
    }
}

/** A read row past the section's first three: its title and its time, on one line. */
@Composable
private fun OneLine(row: Ongoing.Row, inbox: Inbox, actions: InboxActions) {
    val exchange = row.entry.exchange
    Column {
        Row(
            Modifier.fillMaxWidth()
                .clickable { actions.onOpen(exchange.id) }
                .heightIn(min = 48.dp)
                .padding(horizontal = 4.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                TitleLine(exchange.message.title, exchange.updated.ago(inbox.now), bold = false)
            }
        }
        HorizontalDivider(thickness = 1.dp, color = MaterialTheme.colorScheme.outline)
    }
}

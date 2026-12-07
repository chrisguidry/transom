package sh.transom.inbox

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import sh.transom.exchange.isGoingOn
import sh.transom.exchange.lasting
import sh.transom.exchange.meta
import sh.transom.exchange.ordinal
import sh.transom.exchange.rose
import sh.transom.sync.Inbox
import sh.transom.sync.InboxEntry
import sh.transom.sync.Listing
import sh.transom.theme.DarkPalette
import sh.transom.theme.LightPalette

/**
 * What a row of [name]'s [inbox] says under its title: who [this] listing is from and where it
 * stands, as [meta] says it, then, for a situation going on, how long it has gone on or when it
 * ends, when it rose to urgent, and which of the day's episodes of its key it is, such as `3rd time
 * today`, when two or more started today. A row of several exchanges with one key counts them: the
 * episodes of a situation that started today, `2 times today`, when there are two or more, or a
 * notification's repeats, `3 times`. Each time is in the phone's zone and on its clock, a 24-hour
 * one when [twentyFourHours].
 */
internal fun Listing.meta(name: String, inbox: Inbox, twentyFourHours: Boolean): String {
    val exchange = entry.exchange
    val parts = mutableListOf(entry.meta(name))
    exchange.lasting(inbox.now, twentyFourHours, inbox.zone)?.let(parts::add)
    exchange.rose(inbox.now)?.let(parts::add)
    val today = entries.count(inbox::startedToday)
    when {
        exchange.isGoingOn && entries.size == 1 ->
            inbox.today(entry).takeIf { it > 1 }?.let { parts += "${ordinal(it)} time today" }
        today > 1 -> parts += "$today times today"
        // Only a notification's repeats are counted whatever their day; an ongoing situation's
        // episodes count only when two or more started today.
        !exchange.ongoing && entries.size > 1 -> parts += "${entries.size} times"
    }
    return parts.joinToString(" · ")
}

/**
 * The picture a row of [name]'s inbox shows for [entry], and the name it stands for: whoever sent
 * it, or, for one [name] sent, whoever it went to.
 */
internal fun picture(entry: InboxEntry, name: String): Pair<String?, String> {
    val exchange = entry.exchange
    return if (exchange.from == "@$name") exchange.toPicture to (exchange.toName ?: exchange.to)
    else exchange.fromPicture to (exchange.fromName ?: exchange.from)
}

/** The palette's fire color, the color of a problem, in the theme the phone uses. */
@Composable
internal fun fire(): Color = (if (isSystemInDarkTheme()) DarkPalette else LightPalette).fire

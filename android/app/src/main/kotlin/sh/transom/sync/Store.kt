package sh.transom.sync

import java.time.Duration
import java.time.Instant
import java.time.ZoneId
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map
import sh.transom.exchange.Choice
import sh.transom.exchange.Exchange
import sh.transom.exchange.Reply
import sh.transom.exchange.State
import sh.transom.exchange.isGoingOn
import sh.transom.writing.Unsent

/**
 * The inbox as the phone has it: the server's last description of each exchange, with what this
 * phone has queued for it applied on top, so a reply sent offline shows at once.
 */
class Store(internal val database: SyncDatabase) {
    /** [name]'s inbox, again each time the copy or the queue changes. */
    fun inbox(name: String): Flow<Inbox> =
        database.copies().rows().map { rows -> Inbox(name, rows.map(Row::entry)) }

    /** Exchange [id] as the copy has it, or `null` while it has none. */
    fun exchange(id: String): Flow<InboxEntry?> = database.copies().row(id).map { it?.entry() }

    /** The messages written on this phone that the server does not have yet, the newest first. */
    internal fun unsent(): Flow<List<Unsent>> = database.unsent().all()

    /** The message written on this phone with [key], or `null` once it is dropped. */
    internal fun unsent(key: String): Flow<Unsent?> = database.unsent().one(key)

    /**
     * Forgets that this phone's reply to exchange [id] was not used, once the person has seen that
     * it was not: they left the exchange's screen, or dismissed the notification that said so.
     */
    suspend fun seen(id: String) {
        database.lost().forget(listOf(id))
    }

    /**
     * Forgets every exchange and contact, everything queued, every reply that was not used, and
     * every notification posted, as signing out does. The phone's device id is kept, so the next
     * sign-in registers the same device again rather than adding another.
     */
    suspend fun clear() {
        database.notified().clear()
        database.notified().clearSince()
        database.queue().clearReplies()
        database.queue().clearReads()
        database.queue().clearEnds()
        database.lost().clear()
        database.unsent().clear()
        database.contacts().clear()
        database.copies().clear()
    }
}

/**
 * [name]'s inbox at [now], sorted as the web's inbox sorts it, by the rules plans 18 and 29 record:
 * [waiting] holds the exchanges that wait on this person, [ongoing] the situations still going on
 * that do not, [unread] the rest of what they have not read, and [earlier] everything else from the
 * last week, 50 rows at most, with [older] past that. Each is newest first by the time of its
 * latest revision, which for an exchange that is not ongoing is when it arrived, or, while someone
 * else's answer to what this person sent is unread, by when that answer came. [ongoing] sorts as
 * [Ongoing] says.
 *
 * [entries] is every exchange in the copy, and the sections leave out each exchange that a later
 * one with the same key replaced, so a firing alert and its resolution are one row, and each
 * request from `@transom` that was answered or has an answer queued on this phone, since its
 * outcome is the sender's own message. An exchange that the copy has a replacement of is left out
 * even before its own `replaced` state arrives, since the feed may bring the two in either order.
 * In [unread] and [earlier], the exchanges one sender sent with the same key are one [Listing], so
 * the episodes of one situation that ended are one row, except that each unread answer is a row of
 * its own, since each says something else.
 *
 * [today] counts the episodes of a situation that started on this phone's day, in [zone].
 */
data class Inbox(
    val name: String,
    val entries: List<InboxEntry>,
    val now: Instant = Instant.now(),
    val zone: ZoneId = ZoneId.systemDefault(),
) {
    private val replaced = entries.mapNotNullTo(HashSet()) { it.exchange.replaces }

    private fun InboxEntry.isReplaced() =
        exchange.state == State.REPLACED || exchange.id in replaced

    // A queued answer counts as an answer: the exchange stays open until the server has it, and
    // without this the request drops out of Waiting on you into Earlier until then.
    private fun InboxEntry.isHidden() =
        isReplaced() ||
            (exchange.from == TRANSOM && (exchange.state != State.OPEN || sending != null))

    private val listed = entries.filterNot { it.isHidden() }.sortedByDescending { it.changed(name) }
    val waiting: List<InboxEntry> = listed.filter { it.isWaitingOn(name) }
    private val rest = listed.filterNot { it.isWaitingOn(name) }
    val ongoing: Ongoing = Ongoing(rest.filter { it.isGoingOn })

    // An ongoing exchange is in Ongoing while it goes on, and a history row once it ends, read or
    // not, so it never waits in Unread.
    private fun InboxEntry.isUnread() = read == false && !exchange.ongoing

    val unread: List<Listing> = collapse(name, rest.filter { it.isUnread() })
    private val read = collapse(name, rest.filter { !it.isGoingOn && !it.isUnread() })
    private val weekAgo = now.minus(Duration.ofDays(7))
    private val shown =
        read
            .asSequence()
            .take(EARLIER_ROWS)
            .takeWhile { !it.entry.exchange.updated.isBefore(weekAgo) }
            .count()
    val earlier: List<Listing> = read.take(shown)
    val older: List<Listing> = read.drop(shown)

    /** Whether there is nothing in the inbox at all. */
    val isEmpty: Boolean
        get() = listed.isEmpty()

    /**
     * What Mark all read marks: each exchange in [unread], each replaced one this person never
     * read, which the inbox no longer lists, and each ongoing one that ended unread, which is a
     * history row in [earlier].
     */
    val markable: List<String> =
        unread.flatMap { it.ids } +
            entries
                .filter { it.read == false && (it.isReplaced() || it.hasEnded()) }
                .map { it.exchange.id }

    private fun InboxEntry.hasEnded() = exchange.ongoing && !isGoingOn && !isWaitingOn(name)

    private val day = now.atZone(zone).toLocalDate()

    /** Whether [entry] is an episode of a situation that started on this phone's day. */
    fun startedToday(entry: InboxEntry): Boolean =
        entry.exchange.ongoing && entry.exchange.started.atZone(zone).toLocalDate() == day

    private val episodesToday: Map<Triple<String, String, String>, Int> =
        listed.filter(::startedToday).mapNotNull { it.episodeKey() }.groupingBy { it }.eachCount()

    private fun InboxEntry.episodeKey() =
        exchange.message.key?.let { Triple(exchange.from, exchange.to, it) }

    /**
     * How many episodes of [entry]'s situation started today: the ongoing exchanges in the inbox
     * that its sender sent its recipient with its key. An exchange without a key is its own only
     * episode.
     */
    fun today(entry: InboxEntry): Int = entry.episodeKey()?.let { episodesToday[it] ?: 0 } ?: 1
}

/** One row of the inbox: the newest of [entries], which repeat one alert under one key. */
data class Listing(val entries: List<InboxEntry>) {
    val entry: InboxEntry
        get() = entries.first()

    val ids: List<String>
        get() = entries.map { it.exchange.id }
}

/**
 * [entries] of [name]'s inbox as rows, the exchanges one sender sent one recipient with the same
 * key as one, and each unread answer on its own.
 */
private fun collapse(name: String, entries: List<InboxEntry>): List<Listing> =
    entries
        .groupBy { entry ->
            entry.exchange.message.key
                ?.takeIf { entry.news(name) == null }
                ?.let { Triple(entry.exchange.from, entry.exchange.to, it) } ?: entry.exchange.id
        }
        .values
        .map(::Listing)

private const val EARLIER_ROWS = 50

/** transom's own identity, which sends consent requests and invitations. */
private const val TRANSOM = "@transom"

/**
 * One exchange in the inbox. [read] is `null` when this person has no read state on it: they sent
 * it, and no one else has answered. [sending] is a reply this phone has queued and the server has
 * not answered yet. [lost] is a reply this phone sent after someone else's, which the server did
 * not use, kept until the person has seen that it was not used. [ending] says this phone has queued
 * an end of the exchange that the server has not answered yet.
 */
data class InboxEntry(
    val exchange: Exchange,
    val read: Boolean?,
    val sending: Sending?,
    val lost: Sending? = null,
    val ending: Boolean = false,
) {
    /**
     * Whether this is a situation still going on, as the Ongoing section lists it: an open ongoing
     * exchange this phone has not queued an end of.
     */
    val isGoingOn: Boolean
        get() = exchange.isGoingOn && !ending

    /**
     * Someone else's answer to what [name] sent, while they have not read it, or `null`. Whether
     * the answer is news to them is the server's to say, by giving them a read state on it: an
     * exchange answered before it told senders of answers has none.
     */
    fun answer(name: String): Reply? =
        exchange.reply?.takeIf {
            read == false && exchange.from == "@$name" && it.by != "@$name"
        }

    /**
     * The [answer] that this entry's row in [name]'s inbox is of, rather than of its message. An
     * ongoing exchange's row stays the situation's, and says beside it who answered.
     */
    fun news(name: String): Reply? = answer(name)?.takeUnless { exchange.ongoing }

    /** The time this entry's row in [name]'s inbox gives, and sorts by. */
    fun changed(name: String): Instant = news(name)?.at ?: exchange.updated

    /**
     * Whether [name] may end the exchange now: it is going on, and they sent it, or received it,
     * alone or as a member of a group, which anyone who did not send it has a read state by.
     */
    fun canEnd(name: String): Boolean = isGoingOn && (read != null || exchange.from == "@$name")

    /**
     * Whether this waits on [name]: the server says so, and [name] has not answered from this
     * phone. A server that does not say decides by the rule it used before it did: an open question
     * someone else asked, which asks for an answer rather than offering actions. A question with a
     * prompt asks for one, and so does one with only choices. One with choices and links, and no
     * prompt, is an alert whose choices are actions, such as Silence beside a dashboard: nothing
     * breaks if no one takes them.
     */
    fun isWaitingOn(name: String): Boolean {
        val waiting =
            exchange.waiting
                ?: (exchange.question &&
                    exchange.from != "@$name" &&
                    (exchange.message.prompt != null || exchange.message.links.isEmpty()))
        return waiting && exchange.state == State.OPEN && sending == null
    }

    /**
     * Whether this person may reply now: the server says they may, or, from a server that does not
     * say, they are a recipient, which only a recipient's read state shows, since such a server
     * gives a sender none. Either way, only once from this phone. The state is checked here too,
     * because the copy can say an exchange ended before the server's next word on whether it takes
     * a reply arrives.
     */
    val canReply: Boolean
        get() =
            (exchange.replyable ?: (read != null)) &&
                exchange.state == State.OPEN &&
                sending == null

    /**
     * The choices [name] may answer with from a row, without opening the exchange: those of a
     * question they may reply to and did not send, three at most, when no prompt asks for text.
     */
    fun rowChoices(name: String): List<Choice> {
        val message = exchange.message
        val answerable =
            canReply &&
                exchange.from != "@$name" &&
                message.prompt == null &&
                message.choices.size <= 3
        return if (answerable) message.choices else emptyList()
    }
}

/**
 * What a reply made on this phone said: one queued and not yet settled by the server, or one the
 * server did not use, [changed] when that was because its sender updated the exchange first.
 */
data class Sending(val choice: String?, val text: String?, val changed: Boolean = false)

/**
 * The entry a row makes. A queued read mark is what this person last decided, so it wins over the
 * copy, and a reply reads the exchange, as it does on the server.
 */
private fun Row.entry(): InboxEntry {
    val sending = if (sending) Sending(choice, text) else null
    val read = read?.let { marked ?: (sending != null || it) }
    val lost = if (lost) Sending(lostChoice, lostText, lostChanged == true) else null
    return InboxEntry(exchange, read, sending, lost, ending)
}

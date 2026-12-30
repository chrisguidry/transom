package sh.transom.notifications

import java.time.Instant
import sh.transom.exchange.Reply
import sh.transom.exchange.State
import sh.transom.exchange.Urgency
import sh.transom.sync.InboxEntry
import sh.transom.sync.Sending

/** What the notification of one exchange shows, if it has one. */
sealed interface Shown {
    val entry: InboxEntry

    /** The message, with Reply, Open, and its first link: an exchange waiting on this person. */
    data class Asking(override val entry: InboxEntry) : Shown

    /**
     * The message and the answer this person gave from the notification, [said], from "Me", with no
     * actions, while the outbox sends it.
     */
    data class Sent(override val entry: InboxEntry, val said: String) : Shown

    /**
     * The message, and that [mine], this person's answer, was not used, since [reply] came first.
     */
    data class Lost(override val entry: InboxEntry, val mine: Sending, val reply: Reply) : Shown

    /** The message and how its situation ended, with no actions: an ongoing exchange that ended. */
    data class Ended(override val entry: InboxEntry) : Shown

    /** What this person asked, and [reply], someone else's answer to it, from whoever gave it. */
    data class Answered(override val entry: InboxEntry, val reply: Reply) : Shown
}

/**
 * What [this] entry's notification shows for [name] [now], or `null` when it has none.
 *
 * A notification asks while the exchange is open and unread by a recipient other than its sender:
 * every such question, and each one-way notification whose latest revision was written [since]
 * notifying began, or that was [posted] before. Once the person answers from the notification, it
 * shows that answer until the server settles it. When the server did not use an answer this phone
 * sent, from the notification or from the app, the notification says so, and who answered first,
 * until the exchange is read. An ongoing exchange that ended while it was [posted] and unread shows
 * how it ended, until it is read.
 *
 * An exchange this person sent has one only while someone else's answer to it is unread, and only
 * for an answer given since [answers], when this phone began to notify of them, or [posted] before.
 * An answer to a very-low message has none.
 */
internal fun InboxEntry.shown(
    name: String,
    since: Instant,
    answers: Instant,
    posted: Notified?,
    now: Instant,
): Shown? {
    if (exchange.from == "@$name") {
        return answer(name)
            ?.takeIf { exchange.message.urgency != Urgency.VERY_LOW }
            ?.takeIf { posted != null || !it.at.isBefore(answers) }
            ?.let { Shown.Answered(this, it) }
    }
    if (read == null) return null
    val said = posted?.answer
    if (said != null && sending != null) return Shown.Sent(this, said)
    val reply = exchange.reply
    if (lost != null && reply != null && read == false) return Shown.Lost(this, lost, reply)
    if (said != null) return null
    if (exchange.state == State.ENDED && posted != null && read == false) return Shown.Ended(this)
    val open =
        exchange.state == State.OPEN &&
            sending == null &&
            read == false &&
            exchange.expires?.isAfter(now) != false
    val news = exchange.question || posted != null || !exchange.updated.isBefore(since)
    return if (open && news) Shown.Asking(this) else null
}

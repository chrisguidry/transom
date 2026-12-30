package sh.transom.sync

import java.io.IOException
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import sh.transom.writing.QueuedMessage
import sh.transom.writing.newKey
import sh.transom.writing.write

/**
 * Messages, replies, ends, and read marks this person made on the phone, kept until the server has
 * them. Each is applied to the [store]'s inbox the moment it is queued, and [wake] asks for
 * [deliver] to run once the phone is online. A reply the server did not use, because someone else's
 * came first, is kept after it is sent, until the person has seen that it was not used, and a
 * message the server refused is kept until the person changes it or drops it.
 */
class Outbox(private val store: Store, private val wake: () -> Unit) {
    private val queue = store.database.queue()
    private val lost = store.database.lost()
    private val messages = store.database.unsent()
    private val delivering = Mutex()

    /**
     * Queues a message to [recipient], a name without its `@`, that says [text], and [asks] for an
     * answer or just tells, and returns the [key] it is sent and kept under. Queueing it again
     * under the same key queues nothing. It takes the place of the refused message with the key
     * [instead], when it is that one changed.
     */
    suspend fun write(
        recipient: String,
        text: String,
        asks: Boolean,
        key: String = newKey(),
        instead: String? = null,
    ): String {
        messages.queue(QueuedMessage.written(recipient, text, asks, key), instead)
        wake()
        return key
    }

    /**
     * Drops the message with [key]: one the server refused, one a try to send failed for, or one
     * whose exchange has opened.
     */
    suspend fun drop(key: String) {
        messages.drop(key)
    }

    /**
     * Queues a reply to exchange [id]: [choice], a choice's key, and [text], at least one of them.
     * A reply to an ongoing exchange answers the revision the copy has, which is the one the person
     * saw.
     */
    suspend fun reply(id: String, choice: String? = null, text: String? = null) {
        val revision = store.database.copies().find(id)?.exchange?.takeIf { it.ongoing }?.revision
        queue.put(QueuedReply(id, choice, text, revision = revision))
        wake()
    }

    /**
     * Queues ending ongoing exchange [id], as its sender or a recipient, and marking it read. The
     * server cannot undo an end, so it is queued only once the person has confirmed it.
     */
    suspend fun end(id: String) {
        queue.put(QueuedEnd(id))
        // Ending it is having read it, so its notification, which would show the end, clears.
        queue.put(QueuedRead(id, read = true))
        wake()
    }

    /** Queues marking exchange [id] [read] or unread. */
    suspend fun mark(id: String, read: Boolean) {
        queue.put(QueuedRead(id, read))
        wake()
    }

    /**
     * Queues marking each of [ids] read, as a swipe on a row and Mark all read do. A row says when
     * this phone's reply to its exchange was not used, so marking it read forgets that reply.
     */
    suspend fun markAll(ids: List<String>) {
        queue.putReads(ids.map { QueuedRead(it, read = true) })
        ids.chunked(MOST_READS).forEach { lost.forget(it) }
        wake()
    }

    /** Whether anything is queued to send. */
    suspend fun waits(): Boolean =
        listOf(queue.replies(), queue.ends(), queue.reads(), messages.waiting()).any {
            it.isNotEmpty()
        }

    /**
     * Sends everything queued as [name], with [client], and settles each on the server's answer.
     * Returns `false` when something has to be sent again later, because the server could not be
     * reached or failed for now. Sending a reply twice is safe, since the server takes the same
     * reply from the same person again, and so is sending an end twice, since the server answers an
     * end of an exchange that ended with the exchange as it is, and so is sending a message twice,
     * since the server makes one exchange of each key. When the server has ended the session, it
     * throws [SignedOut] and leaves everything queued: signing out decides what becomes of the
     * queue.
     *
     * One delivery runs at a time, and one asked for meanwhile waits for it, then sends what is
     * left. After a message that has to be sent again, the later ones to the same recipient wait
     * for it, so they arrive in the order the person wrote them.
     */
    suspend fun deliver(client: Client, name: String): Boolean = delivering.withLock {
        var delivered = true
        for (reply in queue.replies()) {
            delivered =
                send({ queue.sentReply(reply.exchange, reply.token) }) {
                    settle(client, name, reply)
                } && delivered
        }
        for (end in queue.ends()) {
            delivered =
                send({ queue.sentEnd(end.exchange, end.token) }) {
                    val ended = client.end(end.exchange) ?: client.exchange(end.exchange)
                    store.database.copies().save(ended, name)
                } && delivered
        }
        val held = mutableSetOf<String>()
        for (message in messages.waiting()) {
            // The person may have dropped it while the ones before it were sent.
            if (message.recipient in held || messages.find(message.key) == null) continue
            if (!write(client, name, message)) held += message.recipient
        }
        delivered = held.isEmpty() && delivered
        // Every exchange marked read goes in one request, however many there are, as after Mark all
        // read, and the server wakes each of this person's devices once for all of them. Marking
        // one unread has a request of its own.
        val (reads, unreads) = queue.reads().partition { it.read }
        for (batch in reads.chunked(MOST_READS)) {
            delivered =
                send({ batch.forEach { queue.sentRead(it.exchange, it.token) } }) {
                    client.markRead(name, batch.map { it.exchange })
                    batch.forEach { store.database.copies().setRead(it.exchange, true) }
                } && delivered
        }
        for (mark in unreads) {
            delivered =
                send({ queue.sentRead(mark.exchange, mark.token) }) {
                    client.mark(mark.exchange, name, read = false)
                    store.database.copies().setRead(mark.exchange, false)
                } && delivered
        }
        delivered
    }

    /**
     * Sends [message], copies the exchange it made, and keeps which one that is for the message's
     * screen. One the server refuses for good stays, with the server's reason. A 410 is no refusal:
     * the server took the message once, and its exchange has been deleted since.
     */
    private suspend fun write(client: Client, name: String, message: QueuedMessage): Boolean =
        try {
            val exchange = client.write(message)
            store.database.copies().save(exchange, name)
            messages.sent(message.key, exchange.id)
            true
        } catch (_: IOException) {
            messages.failed(message.key)
            false
        } catch (refused: Refused) {
            if (refused.status == GONE) messages.drop(message.key)
            else if (refused.transient) messages.failed(message.key)
            else messages.refuse(message.key, refused.reason)
            !refused.transient
        }

    /**
     * Copies the server's answer to [reply]: the exchange with it, or, when someone else replied
     * first or its sender changed it first, the exchange as it is now, and [reply] as the one that
     * was not used.
     */
    private suspend fun settle(client: Client, name: String, reply: QueuedReply) {
        val copies = store.database.copies()
        when (
            val replied = client.reply(reply.exchange, reply.choice, reply.text, reply.revision)
        ) {
            is Replied.Accepted -> copies.save(replied.exchange, name)
            is Replied.Lost -> {
                copies.save(client.exchange(reply.exchange), name)
                lost.put(LostReply(reply.exchange, reply.choice, reply.text))
            }
            Replied.Changed -> {
                copies.save(client.exchange(reply.exchange), name)
                lost.put(LostReply(reply.exchange, reply.choice, reply.text, changed = true))
            }
        }
    }

    /**
     * Runs [request], and dequeues what it sent unless it must be sent again. A refusal that would
     * come again, such as a reply to an exchange that expired, is dequeued too: the copy then shows
     * the exchange as the server last described it, and the feed brings what changed.
     */
    private suspend fun send(dequeue: suspend () -> Unit, request: suspend () -> Unit): Boolean =
        try {
            request()
            dequeue()
            true
        } catch (_: IOException) {
            false
        } catch (refused: Refused) {
            if (!refused.transient) dequeue()
            !refused.transient
        }
}

/**
 * How many exchanges one request marks read at most, so a request stays a few kilobytes. Replies
 * that were not used are forgotten as many at a time, under the 999 values that Android 10's SQLite
 * takes in one statement.
 */
private const val MOST_READS = 200

/** The status of a message whose key the server knows, and whose exchange it has deleted. */
private const val GONE = 410

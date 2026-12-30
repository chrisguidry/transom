package sh.transom.writing

import androidx.room.Dao
import androidx.room.Entity
import androidx.room.Insert
import androidx.room.PrimaryKey
import androidx.room.Query
import androidx.room.Transaction
import java.util.UUID
import kotlinx.coroutines.flow.Flow
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import okhttp3.RequestBody.Companion.toRequestBody
import sh.transom.Place
import sh.transom.exchange.Exchange
import sh.transom.exchange.Message
import sh.transom.sync.Client
import sh.transom.sync.JSON

/**
 * A message this person wrote on the phone, [text] to [recipient], a name without its `@`, kept
 * until the server has it. It [asks] for an answer, or just tells.
 *
 * [key] is its `Idempotency-Key`, drawn once as the person writes it, so however often they send it
 * or the outbox does, before or after a restart, the server makes one exchange of it. A message the
 * person changes is another message, with a key of its own, and one they send again as it was is
 * not.
 *
 * [refused] is the server's reason when it will never take the message as it is, which then stands
 * for the person to change or drop. [exchange] is the id of the exchange the server made of it, for
 * the message's screen to open, and the message is then no longer unsent. [tried] says that a try
 * to send it failed, which may have been after the server took it.
 */
@Entity(tableName = "queued_messages")
internal data class QueuedMessage(
    @PrimaryKey val key: String,
    val recipient: String,
    val text: String,
    val asks: Boolean,
    val created: Long,
    val refused: String? = null,
    val exchange: String? = null,
    val tried: Boolean = false,
) {
    companion object {
        /** What the person sends now, under [key]. */
        fun written(recipient: String, text: String, asks: Boolean, key: String = newKey()) =
            QueuedMessage(key, recipient, text, asks, System.currentTimeMillis())
    }
}

/** A key no other message has. */
internal fun newKey(): String = UUID.randomUUID().toString()

/** A message not sent yet, with how the phone's contacts show whom it is to. */
internal data class Unsent(
    val key: String,
    val recipient: String,
    val text: String,
    val asks: Boolean,
    val refused: String?,
    val exchange: String?,
    val tried: Boolean,
    val displayName: String?,
    val picture: String?,
) {
    /** The message as the server will describe it. */
    val message: Message
        get() = Message(body = text)

    /** What the person is shown of whom it is to. */
    val to: String
        get() = displayName ?: "@$recipient"

    /** The new message that changes this one, which begins as it is and takes its place. */
    val change: Place.NewMessage
        get() = Place.NewMessage(recipient, text, asks, instead = key)
}

private const val UNSENT =
    """
    SELECT m.key, m.recipient, m.text, m.asks, m.refused, m.exchange, m.tried,
        c.displayName, c.picture
    FROM queued_messages m LEFT JOIN contacts c ON c.name = m.recipient
    """

@Dao
internal abstract class UnsentDao {
    /** Every message the server does not have yet, the newest first, as the inbox lists them. */
    @Query("$UNSENT WHERE m.exchange IS NULL ORDER BY m.created DESC")
    abstract fun all(): Flow<List<Unsent>>

    @Query("$UNSENT WHERE m.key = :key") abstract fun one(key: String): Flow<Unsent?>

    @Query("SELECT * FROM queued_messages WHERE key = :key")
    abstract suspend fun find(key: String): QueuedMessage?

    /** The messages to send, in the order the person wrote them. */
    @Query(
        """
        SELECT * FROM queued_messages WHERE exchange IS NULL AND refused IS NULL
        ORDER BY created, rowid
        """,
    )
    abstract suspend fun waiting(): List<QueuedMessage>

    @Insert abstract suspend fun add(message: QueuedMessage)

    @Query("UPDATE queued_messages SET exchange = :exchange WHERE key = :key")
    abstract suspend fun sent(key: String, exchange: String)

    @Query("UPDATE queued_messages SET refused = :reason WHERE key = :key")
    abstract suspend fun refuse(key: String, reason: String)

    /** Keeps that a try to send the message failed. */
    @Query("UPDATE queued_messages SET tried = 1 WHERE key = :key")
    abstract suspend fun failed(key: String)

    @Query("DELETE FROM queued_messages WHERE key = :key") abstract suspend fun drop(key: String)

    @Query("DELETE FROM queued_messages WHERE exchange IS NOT NULL") abstract suspend fun dropSent()

    @Query("DELETE FROM queued_messages") abstract suspend fun clear()

    /**
     * Queues [message], in place of the refused one with the key [instead] when it is a change of
     * that, and forgets the ones sent before it, whose screens have closed. A message queued
     * already stays as it is, so sending it again, as after the phone turned, queues nothing. One
     * that was refused is queued again under its key.
     */
    @Transaction
    open suspend fun queue(message: QueuedMessage, instead: String?) {
        val queued = find(message.key)
        if (queued != null && queued.refused == null) return
        drop(message.key)
        instead?.let { drop(it) }
        dropSent()
        add(message)
    }
}

/**
 * Sends [message] and returns the exchange it made. The server answers another send with the same
 * key with that same exchange. A message that asks carries an empty prompt, which makes it a
 * question with a text box and no label.
 */
internal suspend fun Client.write(message: QueuedMessage): Exchange {
    val body = buildJsonObject {
        put("body", message.text)
        if (message.asks) put("prompt", "")
    }
    val request =
        request(url("@${message.recipient}"))
            .header("Idempotency-Key", message.key)
            .post(body.toString().toRequestBody(JSON))
    return receive(request)
}

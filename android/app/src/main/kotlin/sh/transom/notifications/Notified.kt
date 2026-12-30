package sh.transom.notifications

import androidx.room.ColumnInfo
import androidx.room.Dao
import androidx.room.Entity
import androidx.room.Insert
import androidx.room.OnConflictStrategy
import androidx.room.PrimaryKey
import androidx.room.Query
import androidx.room.Transaction
import androidx.room.Upsert

/**
 * An exchange this phone has posted a notification for, kept while the phone has the exchange, so a
 * notification posted again makes no sound a second time: after the process or the phone restarts,
 * or, once it was [cleared], after the person marks the exchange unread again. [answer] is what the
 * person replied from the notification, which it shows from "Me" until the server settles the
 * reply.
 *
 * [tag] is the notification's tag when it is not the exchange's own id: a message that replaced an
 * earlier one with the same key took over the earlier one's notification. [repeats] is how many of
 * an urgent exchange's repeats the notification has alerted for, so a repeat that arrives sounds
 * once, and one heard before a restart does not sound again.
 *
 * [alerted] is the latest revision of the exchange the phone sounded for, and [revision] the latest
 * it drew. A revision that sounds again, as an ongoing exchange that rose to urgent does, is one
 * whose `alerted` is higher than [alerted]; any other later revision redraws the notification only
 * while Android still shows it. A row kept from before either was recorded counts as revision 1,
 * which every exchange from then was at.
 *
 * [answered] is when the answer the notification shows was given, in epoch milliseconds, for an
 * exchange this person sent. A situation asked about again can be answered again, and an answer
 * from another time sounds again.
 */
@Entity(tableName = "notified")
internal data class Notified(
    @PrimaryKey val exchange: String,
    val answer: String? = null,
    val tag: String? = null,
    @ColumnInfo(defaultValue = "0") val repeats: Int = 0,
    @ColumnInfo(defaultValue = "1") val alerted: Int = 1,
    @ColumnInfo(defaultValue = "1") val revision: Int = 1,
    val answered: Long? = null,
    @ColumnInfo(defaultValue = "0") val cleared: Boolean = false,
)

/** What the phone keeps once the person has heard of what [this] shows. */
internal fun Shown.heard(): Notified =
    Notified(
        entry.exchange.id,
        repeats = entry.exchange.repeats,
        alerted = entry.exchange.alerted,
        revision = entry.exchange.revision,
        answered = (this as? Shown.Answered)?.reply?.at?.toEpochMilli(),
    )

/** The tag the notification is posted under. */
internal val Notified.posted: String
    get() = tag ?: exchange

/**
 * When this phone began notifying for the session it is signed in with, in epoch milliseconds. A
 * one-way notification that arrived before then is no news, so only one that arrived since is
 * posted. The table has one row at most.
 *
 * [answers] is when it began notifying of answers to what this person sent, which for a session
 * from before the app did is when the app was updated, so no answer from before then is news. A row
 * kept from then has none until it is next asked for.
 */
@Entity(tableName = "notifying")
internal data class Notifying(
    @PrimaryKey val row: Int = 0,
    val since: Long,
    val answers: Long? = null,
)

@Dao
internal abstract class NotifiedDao {
    @Query("SELECT * FROM notified") abstract suspend fun all(): List<Notified>

    @Query("SELECT * FROM notified WHERE exchange = :exchange")
    abstract suspend fun find(exchange: String): Notified?

    @Upsert abstract suspend fun put(notified: Notified)

    @Query("DELETE FROM notified WHERE exchange = :exchange")
    abstract suspend fun drop(exchange: String)

    @Query("DELETE FROM notified") abstract suspend fun clear()

    @Insert(onConflict = OnConflictStrategy.IGNORE) abstract suspend fun keep(since: Notifying)

    @Query("SELECT since FROM notifying") abstract suspend fun kept(): Long

    @Query("UPDATE notifying SET answers = :now WHERE answers IS NULL")
    abstract suspend fun keepAnswers(now: Long)

    @Query("SELECT answers FROM notifying") abstract suspend fun keptAnswers(): Long

    @Query("DELETE FROM notifying") abstract suspend fun clearSince()

    /**
     * When notifying began, and when it began for answers, each [now] the first time it is asked
     * for.
     */
    @Transaction
    open suspend fun since(now: Long): Pair<Long, Long> {
        keep(Notifying(since = now))
        keepAnswers(now)
        return kept() to keptAnswers()
    }
}

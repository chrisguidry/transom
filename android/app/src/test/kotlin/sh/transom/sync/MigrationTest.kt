package sh.transom.sync

import android.content.Context
import android.database.sqlite.SQLiteDatabase
import androidx.test.core.app.ApplicationProvider
import java.io.File
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import sh.transom.notifications.Notified
import sh.transom.writing.Contact

/** A phone that has the database of the version before opens it as this one. */
@RunWith(RobolectricTestRunner::class)
class MigrationTest {
    private val context: Context = ApplicationProvider.getApplicationContext()

    /**
     * Makes the phone's database as [version] of the app made it, from the schema Room wrote for
     * that version, holding a reply to the exchange `asked` that waits to be sent, and the rows of
     * [more], each an `INSERT`.
     */
    private fun databaseOf(version: Int, vararg more: String) {
        val schema =
            Json.parseToJsonElement(File(SCHEMAS, "$version.json").readText())
                .jsonObject
                .getValue("database")
                .jsonObject
        val file = context.getDatabasePath("sync.db")
        checkNotNull(file.parentFile).mkdirs()
        SQLiteDatabase.openOrCreateDatabase(file, null).use { database ->
            for (entity in schema.getValue("entities").jsonArray) {
                val table = entity.jsonObject.getValue("tableName").jsonPrimitive.content
                val create = entity.jsonObject.getValue("createSql").jsonPrimitive.content
                database.execSQL(create.replace("\${TABLE_NAME}", table))
            }
            for (query in schema.getValue("setupQueries").jsonArray) {
                database.execSQL(query.jsonPrimitive.content)
            }
            database.execSQL(
                "INSERT INTO queued_replies (exchange, choice, token) VALUES ('asked', 'hold', 'token')",
            )
            more.forEach(database::execSQL)
            database.version = version
        }
    }

    @Test
    fun version3KeepsWhatItQueuedAndTakesAReplyThatWasNotUsed() = runBlocking {
        databaseOf(3)
        val database = SyncDatabase.open(context)
        database.copies().replace(listOf(exchange("asked")))
        database.lost().put(LostReply("asked", "deploy", null))
        val entry = Store(database).exchange("asked").first()
        assertEquals(
            listOf(Sending("hold", null), Sending("deploy", null)),
            listOf(entry?.sending, entry?.lost),
        )
        database.close()
    }

    @Test
    fun version4KeepsItsNotificationsAtTheFirstRevisionAndTakesAnEnd() = runBlocking {
        databaseOf(4, "INSERT INTO notified (exchange, repeats) VALUES ('asked', 2)")
        val database = SyncDatabase.open(context)
        database.copies().replace(listOf(exchange("asked")))
        Outbox(Store(database)) {}.end("asked")
        val entry = Store(database).exchange("asked").first()
        assertEquals(
            listOf<Any?>(Sending("hold", null), true),
            listOf(entry?.sending, entry?.ending),
        )
        assertEquals(
            Notified("asked", repeats = 2, alerted = 1, revision = 1),
            database.notified().find("asked"),
        )
        assertEquals(listOf<Int?>(null), database.queue().replies().map { it.revision })
        database.close()
    }

    @Test
    fun version5KeepsWhatItQueuedAndNotifiesOfAnswersFromNowOn() = runBlocking {
        databaseOf(
            5,
            "INSERT INTO notified (exchange, repeats) VALUES ('asked', 2)",
            "INSERT INTO notifying VALUES (0, 7)",
        )
        val database = SyncDatabase.open(context)
        val since = List(2) { database.notified().since(100L + it) }
        val outbox = Outbox(Store(database)) {}
        val key = outbox.write("review-bot", "What changed?", asks = true)
        database.contacts().replace(listOf(Contact("review-bot", "Review bot", null)))
        val unsent = Store(database).unsent(key).first()
        assertEquals(
            listOf(7L to 100L, 7L to 100L, "hold", Notified("asked", repeats = 2), "Review bot"),
            since +
                listOf(
                    database.queue().replies().single().choice,
                    database.notified().find("asked"),
                    unsent?.displayName,
                ),
        )
        database.close()
    }

    private companion object {
        val SCHEMAS = File(System.getProperty("transom.schemas")!!)
    }
}

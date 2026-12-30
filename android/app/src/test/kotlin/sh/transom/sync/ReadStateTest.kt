package sh.transom.sync

import java.time.Instant
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.ParameterizedRobolectricTestRunner
import sh.transom.exchange.Exchange
import sh.transom.exchange.Reply

/**
 * Whether Bob has a read state on an exchange the server described outside the list: the feed gives
 * `read` to each recipient, and to the sender once someone else answers, a server from before
 * answers were news gives it to everyone, and `GET /exchanges/{id}` gives it to no one.
 */
@RunWith(ParameterizedRobolectricTestRunner::class)
class ReadStateTest(
    private val case: String,
    private val listed: Exchange?,
    private val described: Exchange,
    private val read: Boolean?,
) {
    @get:Rule val memory = MemoryStore()

    @Test
    fun keepsAReadStateOnlyWhereBobHasOne() = runBlocking {
        val copies = memory.store.database.copies()
        listed?.let { copies.replace(listOf(it)) }
        copies.save(described, "bob")
        assertEquals(read, memory.store.inbox("bob").first().entries.single().read)
    }

    companion object {
        /** What Bob asked, answered by [by] when it names someone. */
        private fun sent(read: Boolean?, by: String? = null, to: String = "@alice", at: Int = 1) =
            exchange("x", from = "@bob", to = to, read = read)
                .copy(
                    ongoing = true,
                    revision = at,
                    toGroup = to == "@team",
                    reply = by?.let { Reply(text = "Done", by = it, at = Instant.EPOCH) },
                )

        @JvmStatic
        @ParameterizedRobolectricTestRunner.Parameters(name = "{0}")
        fun cases() =
            listOf(
                arrayOf<Any?>("sent to him", null, exchange("x", read = false), false),
                arrayOf<Any?>(
                    "sent by him",
                    null,
                    exchange("x", from = "@bob", to = "@alice"),
                    null,
                ),
                arrayOf<Any?>(
                    "sent to himself",
                    null,
                    exchange("x", from = "@bob", to = "@bob"),
                    false,
                ),
                arrayOf<Any?>("listed as sent", exchange("x", read = null), exchange("x"), null),
                arrayOf<Any?>(
                    "read, then got",
                    exchange("x", read = true),
                    exchange("x", read = null),
                    true,
                ),
                arrayOf<Any?>(
                    "then read",
                    exchange("x", read = false),
                    exchange("x", read = true),
                    true,
                ),
                arrayOf<Any?>("sent, then answered", sent(null), sent(false, "@alice"), false),
                arrayOf<Any?>("first heard of answered", null, sent(false, "@alice"), false),
                arrayOf<Any?>(
                    "answered before that was news",
                    sent(null),
                    sent(null, "@alice"),
                    null,
                ),
                arrayOf<Any?>(
                    "answered, then got",
                    sent(false, "@alice"),
                    sent(null, "@alice"),
                    false,
                ),
                arrayOf<Any?>(
                    "answered, then asked again",
                    sent(false, "@alice"),
                    sent(null, at = 2),
                    null,
                ),
                arrayOf<Any?>(
                    "asked again of his group",
                    sent(false, "@alice", to = "@team"),
                    sent(true, to = "@team", at = 2),
                    true,
                ),
                arrayOf<Any?>("answered by himself", sent(null), sent(false, "@bob"), null),
            )
    }
}

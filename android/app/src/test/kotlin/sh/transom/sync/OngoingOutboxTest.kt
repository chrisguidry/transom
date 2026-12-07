package sh.transom.sync

import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import sh.transom.exchange.State
import sh.transom.testserver.NOWHERE
import sh.transom.testserver.TestServer
import sh.transom.testserver.accept
import sh.transom.testserver.call
import sh.transom.testserver.field
import sh.transom.testserver.send
import sh.transom.testserver.update

/** @bob's phone ends an ongoing exchange, and answers one revision of it, through the outbox. */
@RunWith(RobolectricTestRunner::class)
class OngoingOutboxTest {
    @get:Rule val server = TestServer()
    @get:Rule val memory = MemoryStore()

    private lateinit var alice: String
    private lateinit var bob: String
    private val outbox by lazy { Outbox(memory.store) {} }

    @Before
    fun people() {
        alice = server.tokenFor("alice")
        bob = server.tokenFor("bob")
        server.accept("bob", bob, alice)
    }

    /** Alice tells Bob a disk is hot, offering Silence, and Bob's copy has it. */
    private suspend fun hot(): String {
        val id = server.send(alice, "bob", HOT)
        refresh()
        return id
    }

    private suspend fun refresh() = Sync(Client(server.url, bob), memory.store, "bob").refresh()

    private suspend fun entry(id: String) = memory.store.exchange(id).first()!!

    private suspend fun deliver(server: String = this.server.url) =
        outbox.deliver(Client(server, bob), "bob")

    @Test
    fun aQueuedEndShowsAtOnceAndTheServerEndsIt() = runBlocking {
        val id = hot()
        outbox.end(id)
        val queued = entry(id)
        assertEquals(
            listOf(true, false, true),
            listOf(queued.ending, queued.isGoingOn, queued.read),
        )
        assertEquals(true, deliver())
        val ended = entry(id)
        assertEquals(
            listOf<Any?>(State.ENDED, "@bob", false),
            listOf(ended.exchange.state, ended.exchange.endedBy, ended.ending),
        )
        assertEquals("@bob", field(server.call("GET", "/exchanges/$id", alice), "ended_by"))
    }

    @Test
    fun anEndOfAnExchangeThatEndedAlreadyTakesTheServersWord() = runBlocking {
        val id = hot()
        outbox.end(id)
        server.call("POST", "/exchanges/$id/end", alice)
        assertEquals(true, deliver())
        assertEquals("sender", entry(id).exchange.endedBy)
    }

    @Test
    fun anEndStaysQueuedWhileTheServerCannotBeReached() = runBlocking {
        val id = hot()
        outbox.end(id)
        assertEquals(false, deliver(server = NOWHERE))
        assertEquals(true, entry(id).ending)
    }

    @Test
    fun aReplyAnswersTheRevisionBobSaw() = runBlocking {
        val id = hot()
        outbox.reply(id, choice = "silence")
        assertEquals(true, deliver())
        assertEquals("silence", entry(id).exchange.reply?.choice)
    }

    @Test
    fun aReplyToARevisionThatWasReplacedIsNotUsedAndSaysSo() = runBlocking {
        val id = hot()
        server.update(alice, "bob", HOT.replace("Disk hot", "Disk hotter"))
        outbox.reply(id, choice = "silence")
        assertEquals(true, deliver())
        val settled = entry(id)
        assertEquals(
            listOf<Any?>(null, null, 2, Sending("silence", null, changed = true), true),
            listOf(
                settled.exchange.reply,
                settled.sending,
                settled.exchange.revision,
                settled.lost,
                settled.canReply,
            ),
        )
    }

    @Test
    fun aListingReadBeforeAReplyDoesNotWipeIt() = runBlocking {
        val id = hot()
        val before = Client(server.url, bob).exchanges("bob")
        outbox.reply(id, choice = "silence")
        deliver()
        memory.store.database.copies().replace(before)
        assertEquals("silence", entry(id).exchange.reply?.choice)
    }

    @Test
    fun anEarlierRevisionNeverReplacesALaterOne() = runBlocking {
        val id = hot()
        val first = Client(server.url, bob).exchange(id)
        server.update(alice, "bob", HOT.replace("Disk hot", "Disk hotter"))
        refresh()
        memory.store.database.copies().save(first, "bob")
        memory.store.database.copies().replace(listOf(first))
        assertEquals("Disk hotter", entry(id).exchange.message.summary)
    }

    @Test
    fun signingOutForgetsTheQueuedEnd() = runBlocking {
        val id = hot()
        outbox.end(id)
        memory.store.clear()
        assertEquals(0, memory.store.database.queue().ends().size)
        refresh()
        assertEquals(false, entry(id).ending)
    }

    private companion object {
        const val HOT =
            """{"summary": "Disk hot", "ongoing": true, "key": "disk", "disposition": "problem",
                "choices": [{"label": "Silence 1h", "id": "silence"}]}"""
    }
}

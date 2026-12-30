package sh.transom.writing

import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.Interceptor
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import sh.transom.exchange.State
import sh.transom.sync.Client
import sh.transom.sync.MemoryStore
import sh.transom.sync.Outbox
import sh.transom.sync.SignedOut
import sh.transom.sync.Sync
import sh.transom.testserver.ENDED
import sh.transom.testserver.NOWHERE
import sh.transom.testserver.TestServer
import sh.transom.testserver.accept
import sh.transom.testserver.call

/** What @bob writes on the phone reaches a real server once, through the outbox. */
@RunWith(RobolectricTestRunner::class)
class SendingTest {
    @get:Rule val server = TestServer()
    @get:Rule val memory = MemoryStore()

    private lateinit var bot: String
    private lateinit var bob: String
    private var wakes = 0
    private val outbox by lazy { Outbox(memory.store) { wakes++ } }

    @Before
    fun people() {
        bot = server.tokenFor("review-bot")
        bob = server.tokenFor("bob")
        server.accept("bob", bob, bot)
    }

    private suspend fun deliver(token: String = bob, server: String = this.server.url) =
        outbox.deliver(Client(server, token), "bob")

    private suspend fun unsent() = memory.store.unsent().first()

    /** What the bot has received from Bob, as the server lists it to the bot. */
    private fun received(): List<JsonObject> =
        Json.parseToJsonElement(server.call("GET", "/@review-bot/exchanges", bot))
            .jsonObject
            .getValue("exchanges")
            .jsonArray
            .map { it.jsonObject }
            .filter { it.getValue("from") == Json.parseToJsonElement("\"@bob\"") }

    @Test
    fun aMessageThatAsksWaitsForAnAnswer() = runBlocking {
        val key = outbox.write("review-bot", "What changed overnight?", asks = true)
        assertEquals(true, deliver())
        val sent = memory.store.unsent(key).first()!!.exchange!!
        val exchange = memory.store.exchange(sent).first()!!.exchange
        assertEquals(
            listOf("@review-bot", State.OPEN, "What changed overnight?", true, 1),
            with(exchange) { listOf(to, state, message.body, question, received().size) },
        )
    }

    @Test
    fun aMessageThatTellsDoesNot() = runBlocking {
        val key = outbox.write("review-bot", "I merged it.", asks = false)
        deliver()
        val sent = memory.store.unsent(key).first()!!.exchange!!
        assertEquals(false, memory.store.exchange(sent).first()!!.exchange.question)
    }

    @Test
    fun aMessageIsUnsentUntilTheServerHasIt() = runBlocking {
        outbox.write("review-bot", "What changed?", asks = true)
        val offline = deliver(server = NOWHERE)
        val before = unsent().map { it.text to it.refused }
        val online = deliver()
        assertEquals(
            listOf(false, listOf("What changed?" to null), true, emptyList<Unsent>(), 1),
            listOf(offline, before, online, unsent(), wakes),
        )
    }

    @Test
    fun aMessageWhoseAnswerWasLostIsSentOnce() = runBlocking {
        outbox.write("review-bot", "What changed?", asks = true)
        // The server takes it, and the phone's process ends before it hears so.
        Client(server.url, bob).write(memory.store.database.unsent().waiting().single())
        Outbox(memory.store) {}.deliver(Client(server.url, bob), "bob")
        assertEquals(1 to emptyList<Unsent>(), received().size to unsent())
    }

    @Test
    fun theSameWordsTwiceAreTwoMessages() = runBlocking {
        val keys = List(2) { outbox.write("review-bot", "Again?", asks = true) }
        deliver()
        assertNotEquals(keys[0], keys[1])
        assertEquals(2, received().size)
    }

    @Test
    fun aRefusedMessageStandsWithTheReasonAndIsNotSentAgain() = runBlocking {
        val key = outbox.write("nobody", "Hello?", asks = true)
        val delivered = deliver()
        val refused = memory.store.unsent(key).first()!!
        assertEquals(
            listOf(true, "Hello?", true, emptyList<QueuedMessage>()),
            listOf(
                delivered,
                refused.text,
                "nobody" in refused.refused!!,
                memory.store.database.unsent().waiting(),
            ),
        )
    }

    @Test
    fun aMessageToOneThatOnlySendsStandsWithTheServersReason() = runBlocking {
        server.call("PATCH", "/@review-bot", bot, """{"replies": false}""")
        val key = outbox.write("review-bot", "Hello?", asks = true)
        deliver()
        val refused = memory.store.unsent(key).first()!!
        assertEquals(
            "Hello?" to "@review-bot only sends; nobody reads messages to it",
            refused.text to refused.refused,
        )
    }

    @Test
    fun aChangedMessageTakesTheRefusedOnesPlace() = runBlocking {
        val key = outbox.write("nobody", "Hello?", asks = true)
        deliver()
        outbox.write("review-bot", "Hello?", asks = true, instead = key)
        assertEquals(listOf("review-bot" to null), unsent().map { it.recipient to it.refused })
    }

    @Test
    fun aMessageQueuedAgainUnderItsKeyIsOneMessage() = runBlocking {
        val key = outbox.write("review-bot", "Hello?", asks = true)
        outbox.write("review-bot", "Hello?", asks = true, key = key)
        deliver()
        // The screen may ask once more after the server took it.
        outbox.write("review-bot", "Hello?", asks = true, key = key)
        deliver()
        assertEquals(emptyList<Unsent>() to 1, unsent() to received().size)
    }

    @Test
    fun aRefusedMessageSentAgainWaitsAgain() = runBlocking {
        val key = outbox.write("nobody", "Hello?", asks = true)
        deliver()
        outbox.write("nobody", "Hello?", asks = true, key = key, instead = key)
        assertEquals(listOf(key to null), unsent().map { it.key to it.refused })
    }

    @Test
    fun aMessageToAFormerNameReachesItsOwner() = runBlocking {
        server.call("PATCH", "/@review-bot", bot, """{"name": "reviewer"}""")
        val key = outbox.write("review-bot", "Hello?", asks = true)
        deliver()
        val sent = memory.store.unsent(key).first()!!.exchange!!
        assertEquals("@reviewer", memory.store.exchange(sent).first()!!.exchange.to)
    }

    /** Bob's client, whose first request [first] answers in place of the server. */
    private fun client(first: (Interceptor.Chain) -> Response): Client {
        val seen = AtomicInteger()
        val http =
            OkHttpClient.Builder().addInterceptor { chain ->
                if (seen.getAndIncrement() == 0) first(chain) else chain.proceed(chain.request())
            }
        return Client(server.url, bob, http.build())
    }

    private fun Interceptor.Chain.busy() =
        Response.Builder()
            .request(request())
            .protocol(Protocol.HTTP_1_1)
            .code(503)
            .message("Service Unavailable")
            .body("busy".toResponseBody())
            .build()

    private fun bodies() =
        received().reversed().map {
            it.getValue("message").jsonObject.getValue("body").jsonPrimitive.content
        }

    @Test
    fun messagesToOnePersonArriveInOrder() = runBlocking {
        server.accept("bob", bob, server.tokenFor("build-bot"))
        outbox.write("review-bot", "One", asks = true)
        outbox.write("review-bot", "Two", asks = false)
        outbox.write("build-bot", "Three", asks = false)
        val client = client { it.busy() }
        val first = outbox.deliver(client, "bob")
        // Only the messages to whoever the first one is to wait for it.
        val waiting = unsent().map { it.text }.toSet()
        val second = outbox.deliver(client, "bob")
        assertEquals(
            listOf(false, setOf("One", "Two"), true, listOf("One", "Two")),
            listOf(first, waiting, second, bodies()),
        )
    }

    @Test
    fun aMessageDroppedWhileAnotherIsSentIsNotSent() = runBlocking {
        outbox.write("review-bot", "One", asks = true)
        val dropped = outbox.write("review-bot", "Two", asks = true)
        val client = client {
            runBlocking { outbox.drop(dropped) }
            it.proceed(it.request())
        }
        outbox.deliver(client, "bob")
        assertEquals(listOf("One"), bodies())
    }

    @Test
    fun aListReadBeforeAMessageWasSentKeepsIt() = runBlocking {
        val key = outbox.write("review-bot", "Hello?", asks = true)
        val slow = client { chain ->
            val listed = chain.proceed(chain.request())
            val body = listed.body.string()
            runBlocking { deliver() }
            listed.newBuilder().body(body.toResponseBody()).build()
        }
        Sync(slow, memory.store, "bob").refresh()
        val sent = memory.store.unsent(key).first()!!.exchange!!
        assertEquals("Hello?", memory.store.exchange(sent).first()?.exchange?.message?.body)
    }

    @Test
    fun aDroppedMessageIsGone() = runBlocking {
        outbox.drop(outbox.write("nobody", "Hello?", asks = true))
        assertEquals(emptyList<Unsent>(), unsent())
    }

    @Test
    fun aSentMessageIsForgottenWithTheNext() = runBlocking {
        val sent = outbox.write("review-bot", "One", asks = true)
        deliver()
        outbox.write("review-bot", "Two", asks = true)
        assertNull(memory.store.unsent(sent).first())
    }

    @Test
    fun aSessionTheServerEndedLeavesTheMessage() = runBlocking {
        outbox.write("review-bot", "Hello?", asks = true)
        assertThrows(SignedOut::class.java) { runBlocking { deliver(token = ENDED) } }
        assertEquals(1, unsent().size)
    }

    @Test
    fun signingOutForgetsMessagesAndContacts() = runBlocking {
        outbox.write("review-bot", "Hello?", asks = true)
        val contacts = Contacts(Client(server.url, bob), memory.store, "bob")
        contacts.refresh()
        memory.store.clear()
        assertEquals(
            emptyList<Unsent>() to emptyList<Contact>(),
            unsent() to contacts.all.first(),
        )
    }
}

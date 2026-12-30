package sh.transom.writing

import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import sh.transom.exchange.png
import sh.transom.signin.OtherServer
import sh.transom.sync.Client
import sh.transom.sync.MemoryStore
import sh.transom.testserver.NOWHERE
import sh.transom.testserver.TestServer
import sh.transom.testserver.accept
import sh.transom.testserver.portray
import sh.transom.testserver.send

/** Whom @bob can write to, as a real server says, kept for when it cannot be reached. */
@RunWith(RobolectricTestRunner::class)
class ContactsTest {
    @get:Rule val server = TestServer()
    @get:Rule val memory = MemoryStore()
    @get:Rule val other = OtherServer()

    private lateinit var bob: String

    @Before
    fun people() {
        bob = server.tokenFor("bob")
        for (name in listOf("build-bot", "review-bot")) {
            server.accept("bob", bob, server.tokenFor(name))
        }
    }

    private fun contacts(url: String = server.url) = Contacts(Client(url, bob), memory.store, "bob")

    @Test
    fun theOneWrittenToLastComesFirst() = runBlocking {
        server.send(bob, "review-bot", """{"body": "Hello"}""")
        val said = contacts().refresh()
        assertEquals(
            true to listOf("review-bot", "build-bot"),
            said to contacts().all.first().map { it.name },
        )
    }

    @Test
    fun aContactHasItsDisplayNameAndPicture() = runBlocking {
        server.portray(server.tokenFor("review-bot"), "review-bot", "Review bot", png(8, 8))
        contacts().refresh()
        val (plain, portrayed) = contacts().all.first()
        assertEquals(
            listOf("@build-bot", null, "Review bot", true),
            listOf(
                plain.shown,
                plain.picture,
                portrayed.shown,
                "/@review-bot/picture" in portrayed.picture!!,
            ),
        )
    }

    @Test
    fun thePhoneKeepsThemWhenTheServerCannotBeReached() = runBlocking {
        contacts().refresh()
        val said = contacts(NOWHERE).refresh()
        assertEquals(false to 2, said to contacts(NOWHERE).all.first().size)
    }

    @Test
    fun thePhoneKeepsThemWhenSomethingElseAnswers() = runBlocking {
        contacts().refresh()
        val said = contacts(other.url).refresh()
        assertEquals(false to 2, said to contacts().all.first().size)
    }
}

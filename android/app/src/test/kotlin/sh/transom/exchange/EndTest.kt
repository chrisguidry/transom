package sh.transom.exchange

import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isHeading
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import sh.transom.LaunchedApp
import sh.transom.awaitOnline
import sh.transom.signin.Session
import sh.transom.signin.app
import sh.transom.signin.awaitMain
import sh.transom.signin.awaitText
import sh.transom.sync.Client
import sh.transom.sync.LostReply
import sh.transom.testserver.NOWHERE
import sh.transom.testserver.TestServer
import sh.transom.testserver.accept
import sh.transom.testserver.call
import sh.transom.testserver.field
import sh.transom.testserver.group
import sh.transom.testserver.send
import sh.transom.testserver.update

/** An ongoing exchange's screen, which draws its latest revision and ends it, on a real server. */
@RunWith(RobolectricTestRunner::class)
class EndTest {
    @get:Rule val compose = createEmptyComposeRule()
    @get:Rule val server = TestServer()
    @get:Rule val launched = LaunchedApp()

    private lateinit var alice: String
    private lateinit var bob: String

    @Before
    fun people() {
        alice = server.tokenFor("alice")
        bob = server.tokenFor("bob")
    }

    /** Alice tells [to] that a disk is hot, until she or they end it, and returns its id. */
    private fun hot(to: String = "bob"): String {
        if (to == "bob") server.accept("bob", bob, alice)
        return server.send(alice, to, HOT)
    }

    /** The exchange titled [title], opened from the inbox of the app signed in as [session]. */
    private fun open(session: Session, title: String = "Disk hot") {
        launched.signedIn(session)
        compose.awaitText(title)
        compose.onNodeWithText(title).performClick()
        compose.awaitMain {
            compose.onAllNodes(hasText(title) and isHeading()).fetchSemanticsNodes().isNotEmpty()
        }
    }

    @Test
    fun theRecipientEndsItOnceTheyConfirm() {
        val id = hot()
        open(Session(server.url, bob, "bob"))
        compose.onNodeWithText("End").performClick()
        compose.onNodeWithText("End for @bob?").assertExists()
        compose.onNodeWithText("End").performClick()
        compose.awaitText("Ending, not sent yet", substring = true)
        compose.awaitOnline {
            field(server.call("GET", "/exchanges/$id", bob), "ended_by") == "@bob"
        }
        compose.awaitText("Resolved after 1m", substring = true)
    }

    @Test
    fun cancellingLeavesItGoingOn() {
        val id = hot()
        open(Session(server.url, bob, "bob"))
        compose.onNodeWithText("End").performClick()
        compose.onNodeWithText("Cancel").performClick()
        compose.onNodeWithText("End for @bob?").assertDoesNotExist()
        compose.onNodeWithText("End").assertExists()
        assertEquals("open", field(server.call("GET", "/exchanges/$id", bob), "state"))
    }

    @Test
    fun aMemberOfTheGroupEndsItForEveryone() {
        server.group("homelab", alice, "bob" to bob)
        hot("homelab")
        open(Session(server.url, bob, "bob"))
        compose.onNodeWithText("End").performClick()
        compose.onNodeWithText("End for everyone in @homelab?").assertExists()
    }

    /**
     * Alice's phone, offline, has her exchange to the group as the server describes it, naming the
     * group, so her confirmation names everyone in it.
     */
    @Test
    fun theSenderOfAGroupsExchangeEndsItForEveryone() {
        server.group("homelab", alice, "bob" to bob)
        val id = hot("homelab")
        val exchange = runBlocking { Client(server.url, alice).exchange(id) }.copy(toGroup = true)
        runBlocking { app.database.copies().save(exchange, "alice") }
        open(Session(NOWHERE, alice, "alice"))
        compose.onNodeWithText("End").performClick()
        compose.onNodeWithText("End for everyone in @homelab?").assertExists()
    }

    @Test
    fun theSenderCanWithdrawItOrEndIt() {
        hot()
        open(Session(server.url, alice, "alice"))
        compose.onNodeWithText("Withdraw").assertExists()
        compose.onNodeWithText("End").assertExists()
    }

    @Test
    fun aMessageThatIsNotOngoingHasNoEnd() {
        server.accept("bob", bob, alice)
        server.send(alice, "bob", """{"summary": "Backup done"}""")
        open(Session(server.url, bob, "bob"), "Backup done")
        assertEquals(0, compose.onAllNodesWithText("End").fetchSemanticsNodes().size)
    }

    @Test
    fun anUpdateRedrawsTheScreenInPlace() {
        hot()
        open(Session(server.url, bob, "bob"))
        compose.awaitText("for 1m", substring = true)
        server.update(alice, "bob", """{"summary": "Disk hotter", "key": "disk"}""")
        compose.awaitMain {
            compose
                .onAllNodes(hasText("Disk hotter") and isHeading())
                .fetchSemanticsNodes()
                .isNotEmpty()
        }
    }

    /**
     * Bob's phone, offline, kept his answer to a revision Alice replaced before it arrived, so the
     * exchange and its row say so and ask again.
     */
    @Test
    fun anAnswerToARevisionThatChangedSaysToAnswerAgain() {
        val id = hot()
        val exchange = runBlocking { Client(server.url, bob).exchange(id) }
        runBlocking {
            app.database.copies().save(exchange, "bob")
            app.database.lost().put(LostReply(id, null, "on it", changed = true))
        }
        launched.signedIn(Session(NOWHERE, bob, "bob"))
        compose.awaitText("the message changed first; answer again", substring = true)
        compose.onNodeWithText("Disk hot").performClick()
        compose.awaitMain {
            compose
                .onAllNodes(hasText("Your answer, on it, was not used", substring = true))
                .fetchSemanticsNodes()
                .size == 1
        }
    }

    @Test
    fun howLongItHasGoneOnKeepsUpEachMinute() {
        hot()
        open(Session(server.url, bob, "bob"))
        compose.awaitText("for 1m", substring = true)
        compose.mainClock.advanceTimeBy(61_000)
        compose.awaitText("for 1m", substring = true)
    }

    @Test
    fun aMessageThatAsksNothingTakesNoAnswer() {
        hot()
        open(Session(server.url, bob, "bob"))
        assertEquals(0, compose.onAllNodesWithText("Reply").fetchSemanticsNodes().size)
    }

    private companion object {
        const val HOT =
            """{"summary": "Disk hot", "ongoing": true, "key": "disk", "disposition": "problem"}"""
    }
}

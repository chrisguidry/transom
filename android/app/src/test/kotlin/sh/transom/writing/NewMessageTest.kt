package sh.transom.writing

import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isSelectable
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.android.controller.ActivityController
import sh.transom.LaunchedApp
import sh.transom.MainActivity
import sh.transom.awaitOnline
import sh.transom.exchange.png
import sh.transom.settings.press
import sh.transom.signin.Session
import sh.transom.signin.app
import sh.transom.signin.awaitHeading
import sh.transom.signin.awaitMain
import sh.transom.signin.awaitText
import sh.transom.sync.Client
import sh.transom.testserver.NOWHERE
import sh.transom.testserver.TestServer
import sh.transom.testserver.accept
import sh.transom.testserver.call
import sh.transom.testserver.portray
import sh.transom.testserver.send
import sh.transom.theme.typed

/** @bob writes a message to an agent from the app, on a real server. */
@RunWith(RobolectricTestRunner::class)
class NewMessageTest {
    @get:Rule val compose = createEmptyComposeRule()
    @get:Rule val server = TestServer()
    @get:Rule val launched = LaunchedApp()

    private lateinit var bot: String
    private lateinit var bob: String
    private lateinit var activity: ActivityController<MainActivity>

    @Before
    fun people() {
        bot = server.tokenFor("review-bot")
        bob = server.tokenFor("bob")
        server.accept("bob", bob, bot)
        server.portray(bot, "review-bot", "Review bot", png(8, 8))
    }

    /** Bob opens a new message from his inbox. */
    private fun opened(session: Session = Session(server.url, bob, "bob")) {
        activity = launched.signedIn(session)
        compose.awaitText("New message")
        compose.press("New message")
        compose.awaitHeading("New message")
    }

    /** Bob writes [text] to [name], and sends it. */
    private fun sent(name: String, text: String) {
        opened()
        compose.to.performTextInput(name)
        compose.message.performTextInput(text)
        compose.press("Send")
    }

    @Test
    fun aMessageToAContactOpensTheExchangeItMade() {
        opened()
        compose.awaitText("Review bot")
        compose.press("Review bot")
        assertEquals("review-bot", compose.to.typed())
        compose.message.assertIsFocused()
        compose.message.performTextInput("What changed overnight?")
        compose.press("Send")
        compose.awaitOnline {
            compose
                .onAllNodes(hasText("to Review bot (@review-bot)", substring = true))
                .fetchSemanticsNodes()
                .isNotEmpty()
        }
        compose.onNodeWithText("Withdraw").assertExists()
    }

    @Test
    fun aMessageShowsAsNotSentYetUntilItIs() {
        sent("review-bot", "What changed overnight?")
        compose.awaitText(NOT_YET)
        activity.get().onBackPressedDispatcher.onBackPressed()
        compose.awaitHeading("@bob")
        compose.onNodeWithText("NOT SENT · 1").assertExists()
        compose.onNodeWithText("To @review-bot · Not sent yet").assertExists()
        compose.onNodeWithText("What changed overnight?").performClick()
        compose.awaitText(NOT_YET)
    }

    @Test
    fun askIsChosenUntilTheyJustTell() {
        opened()
        compose.onNode(hasText("Ask") and isSelectable()).assertIsSelected()
        compose.press("Just tell")
        compose.onNode(hasText("Just tell") and isSelectable()).assertIsSelected()
        compose.press("Ask")
        compose.onNode(hasText("Ask") and isSelectable()).assertIsSelected()
    }

    @Test
    fun sendWaitsForSomeoneAndSomethingToSay() {
        opened()
        val send = compose.onNode(hasText("Send") and hasClickAction())
        send.assertIsNotEnabled()
        compose.to.performTextInput("review-bot")
        compose.message.performTextInput("  ")
        send.assertIsNotEnabled()
    }

    @Test
    fun theKeyboardsGoKeyGoesOnToTheMessage() {
        opened()
        compose.to.performTextInput("review-bot")
        compose.to.performImeAction()
        compose.message.assertIsFocused()
    }

    @Test
    fun aMessageToAStrangerSaysItWaitsForThem() {
        server.tokenFor("sam")
        opened()
        compose.awaitText("Review bot")
        compose.to.performTextInput("@sam")
        compose.awaitText("If @sam has not allowed you, your message waits until they do.")
        compose.message.performTextInput("Lunch?")
        compose.press("Send")
        compose.awaitOnline {
            compose
                .onAllNodes(hasText("Your message waits until @sam allows you."))
                .fetchSemanticsNodes()
                .isNotEmpty()
        }
    }

    @Test
    fun aNameThatStartsAContactsIsAStrangersOnceTheyWriteTheMessage() {
        opened()
        compose.awaitText("Review bot")
        compose.to.performTextInput("Review")
        val note = "If @review has not allowed you, your message waits until they do."
        compose.onNodeWithText(note).assertDoesNotExist()
        compose.to.performImeAction()
        compose.awaitText(note)
    }

    @Test
    fun turningThePhoneKeepsTheDraft() {
        opened()
        compose.to.performTextInput("review-bot")
        compose.message.performTextInput("What changed")
        compose.press("Just tell")
        activity.recreate()
        compose.awaitHeading("New message")
        assertEquals("review-bot" to "What changed", compose.to.typed() to compose.message.typed())
        compose.onNode(hasText("Just tell") and isSelectable()).assertIsSelected()
    }

    @Test
    fun goingBackKeepsTheDraftAndSendingClearsIt() {
        opened()
        compose.message.performTextInput("What changed")
        activity.get().onBackPressedDispatcher.onBackPressed()
        compose.awaitHeading("@bob")
        compose.press("New message")
        compose.awaitHeading("New message")
        assertEquals("What changed", compose.message.typed())
        compose.to.performTextInput("review-bot")
        compose.press("Send")
        compose.awaitText(NOT_YET)
        activity.get().onBackPressedDispatcher.onBackPressed()
        compose.awaitHeading("@bob")
        compose.press("New message")
        compose.awaitHeading("New message")
        assertEquals("" to "", compose.to.typed() to compose.message.typed())
    }

    /** Bob's message to no one, refused. */
    private fun refused() {
        sent("nobody", "Hello?")
        compose.awaitOnline {
            compose
                .onAllNodes(hasText("Not sent: no one is named nobody"))
                .fetchSemanticsNodes()
                .isNotEmpty()
        }
    }

    @Test
    fun aRefusedMessageCanBeChanged() {
        refused()
        compose.press("Change")
        compose.awaitHeading("New message")
        assertEquals("nobody" to "Hello?", compose.to.typed() to compose.message.typed())
        compose.to.performTextReplacement("review-bot")
        compose.press("Send")
        compose.awaitOnline {
            compose
                .onAllNodes(hasText("to Review bot (@review-bot)", substring = true))
                .fetchSemanticsNodes()
                .isNotEmpty()
        }
        assertEquals(0, runBlocking { app.database.unsent().waiting().size })
    }

    /** Bob goes back from a refused message to his inbox, which says why it was refused. */
    private fun refusedInTheInbox() {
        refused()
        activity.get().onBackPressedDispatcher.onBackPressed()
        compose.awaitText("To @nobody · Not sent: no one is named nobody")
    }

    @Test
    fun aRefusedMessageCanBeDropped() {
        refusedInTheInbox()
        compose.onNodeWithText("Hello?").performClick()
        compose.awaitText("Not sent: no one is named nobody")
        compose.press("Drop")
        compose.awaitHeading("@bob")
        compose.onNodeWithText("Hello?").assertDoesNotExist()
    }

    @Test
    fun theInboxDropsARefusedMessage() {
        refusedInTheInbox()
        compose.press("Drop")
        compose.awaitMain {
            compose.onAllNodes(hasText("Hello?")).fetchSemanticsNodes().isEmpty()
        }
    }

    @Test
    fun theInboxChangesARefusedMessage() {
        refusedInTheInbox()
        compose.press("Change")
        compose.awaitHeading("New message")
        assertEquals("nobody" to "Hello?", compose.to.typed() to compose.message.typed())
    }

    @Test
    fun theContactsAreThereOffline() {
        runBlocking {
            app.database.contacts().replace(listOf(Contact("review-bot", "Review bot", null)))
        }
        opened(Session(NOWHERE, bob, "bob"))
        compose.awaitText("Review bot")
        compose.to.performTextInput("rev")
        compose.onNodeWithText("Review bot").assertExists()
        compose.to.performTextReplacement("sam")
        compose.awaitText("If @sam has not allowed you, your message waits until they do.")
        compose.onNodeWithText("Review bot").assertDoesNotExist()
    }

    /** Bob opens [summary] from his inbox. */
    private fun open(summary: String) {
        activity = launched.signedIn(server, "bob")
        compose.awaitText(summary)
        compose.onNodeWithText(summary).performClick()
        compose.awaitHeading(summary)
    }

    @Test
    fun anExchangeOffersANewMessageToItsOtherParty() {
        server.send(bot, "bob", """{"summary": "Reviewed"}""")
        open("Reviewed")
        compose.awaitText("New message")
        compose.onNodeWithContentDescription("New message to @review-bot").performClick()
        compose.awaitHeading("New message")
        assertEquals("review-bot", compose.to.typed())
    }

    @Test
    fun anExchangeHeSentOffersOneToWhomeverHeWrote() {
        server.send(bob, "review-bot", """{"summary": "Hello"}""")
        activity = launched.signedIn(server, "bob")
        compose.awaitText("To Review bot", substring = true)
        compose.onNodeWithText("To Review bot", substring = true).performClick()
        compose.awaitText("New message")
    }

    /** The names of the contacts the phone keeps. */
    private fun kept(): List<String> = runBlocking {
        app.database.contacts().all().first().map { it.name }
    }

    @Test
    fun anExchangeOffersNoneOnceItsOtherPartyStopsListening() {
        server.send(bot, "bob", """{"summary": "Reviewed"}""")
        activity = launched.signedIn(server, "bob")
        compose.awaitText("Reviewed")
        compose.awaitMain { kept() == listOf("review-bot") }
        server.call("PATCH", "/@review-bot", bot, """{"replies": false}""")
        compose.onNodeWithText("Reviewed").performClick()
        compose.awaitHeading("Reviewed")
        compose.awaitMain {
            kept().isEmpty() &&
                compose.onAllNodes(hasText("New message")).fetchSemanticsNodes().isEmpty()
        }
    }

    @Test
    fun anExchangeOffersOneToAKeptContactOffline() {
        val id = server.send(bot, "bob", """{"summary": "Reviewed"}""")
        runBlocking {
            app.database.copies().save(Client(server.url, bob).exchange(id), "bob")
            app.database.contacts().replace(listOf(Contact("review-bot", "Review bot", null)))
        }
        activity = launched.signedIn(Session(NOWHERE, bob, "bob"))
        compose.awaitText("Reviewed")
        compose.onNodeWithText("Reviewed").performClick()
        compose.awaitHeading("Reviewed")
        compose.awaitText("New message")
    }

    @Test
    fun transomIsNoOneToWriteTo() {
        server.send(server.tokenFor("sam"), "bob", """{"summary": "Hi"}""")
        open("@sam wants to send you messages")
        compose.awaitMain { runBlocking { app.account()!!.contacts.refresh() } }
        compose.onNodeWithText("New message").assertDoesNotExist()
    }

    @Test
    fun aLongListOfContactsIsCutUntilTheyType() {
        runBlocking {
            app.database
                .contacts()
                .replace((1..12).map { Contact("bot-$it", "Bot $it", null, place = it) })
        }
        opened(Session(NOWHERE, bob, "bob"))
        compose.awaitText("Bot 8")
        compose.onNodeWithText("Bot 9").assertDoesNotExist()
        compose.to.performTextInput("bot-9")
        compose.awaitText("Bot 9")
    }

    @Test
    fun theChosenContactIsSelected() {
        opened()
        compose.awaitText("Review bot")
        compose.press("Review bot")
        compose.onNode(hasText("Review bot") and isSelectable()).assertIsSelected()
    }

    @Test
    fun aMessageThatFailedToSendCanBeDropped() {
        activity = launched.signedIn(Session(NOWHERE, bob, "bob"))
        compose.awaitText("New message")
        compose.press("New message")
        compose.to.performTextInput("review-bot")
        compose.message.performTextInput("Hello?")
        compose.press("Send")
        compose.awaitText(NOT_YET)
        // Until a try has failed, the message is about to be sent.
        compose.onNodeWithText("Drop").assertDoesNotExist()
        compose.awaitOnline {
            compose.onAllNodes(hasText("Drop")).fetchSemanticsNodes().isNotEmpty()
        }
        compose.press("Drop")
        compose.awaitHeading("@bob")
        assertEquals(0, runBlocking { app.database.unsent().waiting().size })
    }
}

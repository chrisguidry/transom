package sh.transom.writing

import android.os.Bundle
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import java.util.concurrent.CountDownLatch
import kotlin.concurrent.thread
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ActivityController
import sh.transom.LaunchedApp
import sh.transom.MainActivity
import sh.transom.awaitOnline
import sh.transom.settings.press
import sh.transom.signin.app
import sh.transom.signin.awaitHeading
import sh.transom.signin.awaitText
import sh.transom.signin.callback
import sh.transom.signin.challengeSent
import sh.transom.testserver.TestServer

/** What @bob wrote is sent once, as him, whatever becomes of the screen or his session. */
@RunWith(RobolectricTestRunner::class)
class DraftTest {
    @get:Rule val compose = createEmptyComposeRule()
    @get:Rule val server = TestServer()
    @get:Rule val launched = LaunchedApp()

    private lateinit var activity: ActivityController<MainActivity>

    /** Bob has written [text] to [name], and not sent it. */
    private fun written(name: String, text: String) {
        activity = launched.signedIn(server, "bob")
        compose.awaitText("New message")
        compose.press("New message")
        compose.awaitHeading("New message")
        compose.to.performTextInput(name)
        compose.message.performTextInput(text)
    }

    /** Runs [block] while the phone's database is busy, so nothing is kept until it is done. */
    private fun whileNothingIsKept(block: () -> Unit) {
        val busy = CountDownLatch(1)
        val done = CountDownLatch(1)
        val holding = thread {
            app.database.runInTransaction {
                busy.countDown()
                done.await()
            }
        }
        busy.await()
        try {
            block()
        } finally {
            done.countDown()
            holding.join()
        }
    }

    private fun queued() = runBlocking { app.database.unsent().waiting().map { it.text } }

    @Test
    fun turningThePhoneJustAfterSendSendsOnce() {
        written("review-bot", "Only once")
        whileNothingIsKept {
            compose.press("Send")
            activity.recreate()
        }
        compose.awaitText(NOT_YET)
        assertEquals(listOf("Only once"), queued())
    }

    @Test
    fun goingBackJustAfterSendSendsIt() {
        written("review-bot", "Hello?")
        whileNothingIsKept {
            compose.press("Send")
            activity.get().onBackPressedDispatcher.onBackPressed()
        }
        compose.awaitText("To @review-bot · Not sent yet")
        assertEquals(listOf("Hello?"), queued())
    }

    /** Signing out clears what is queued, and a message sent after that would be the next one's. */
    @Test
    fun aMessageSentAsTheAppSignsOutIsDropped() {
        written("review-bot", "Hello?")
        runBlocking { app.signedOut() }
        compose.press("Send")
        compose.awaitHeading("@bob")
        assertEquals(emptyList<String>(), queued())
    }

    private fun theServerEndsTheSession() = runBlocking {
        app.endedBy(app.sessions.session()!!, "session_ended")
    }

    /** Sam signs in on the phone Bob was signed out of, and sees their own inbox. */
    private fun samSignsIn() {
        compose.awaitText("Continue")
        // What the app started before, such as the background connection's own screen.
        while (shadowOf(app).nextStartedActivity != null) compose.waitForIdle()
        compose.onNodeWithText("Continue").performClick()
        activity.newIntent(callback(server.signInApp("sam", compose.challengeSent())))
        compose.awaitHeading("@sam")
    }

    /** The server refused what Bob wrote, and he is changing it. */
    private fun changing() {
        written("nobody", "Hello?")
        compose.press("Send")
        compose.awaitOnline {
            compose.onAllNodes(hasText("Change")).fetchSemanticsNodes().isNotEmpty()
        }
        compose.press("Change")
        compose.awaitHeading("New message")
    }

    private fun keys() = runBlocking { app.database.unsent().all().first().map { it.key } }

    @Test
    fun aRefusedMessageSentAgainAsItWasKeepsItsKey() {
        changing()
        val refused = keys()
        compose.press("Send")
        compose.awaitText(NOT_YET)
        assertEquals(refused, keys())
    }

    @Test
    fun aChangedMessageHasAKeyOfItsOwn() {
        changing()
        val refused = keys().single()
        compose.message.performTextInput(" Anyone?")
        compose.press("Send")
        compose.awaitText(NOT_YET)
        assertNotEquals(refused, keys().single())
    }

    @Test
    fun theNextPersonDoesNotSeeAMessageBeingChanged() {
        changing()
        theServerEndsTheSession()
        samSignsIn()
    }

    @Test
    fun theNextPersonDoesNotSeeADraftSavedWithTheActivity() {
        written("review-bot", "Hello?")
        val saved = Bundle()
        activity.pause().stop().saveInstanceState(saved).destroy()
        theServerEndsTheSession()
        activity = Robolectric.buildActivity(MainActivity::class.java).setup(saved)
        samSignsIn()
    }
}

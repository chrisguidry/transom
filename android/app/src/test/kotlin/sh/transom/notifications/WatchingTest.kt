package sh.transom.notifications

import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.android.controller.ActivityController
import sh.transom.LaunchedApp
import sh.transom.MainActivity
import sh.transom.signin.Session
import sh.transom.signin.app
import sh.transom.signin.awaitHeading
import sh.transom.signin.awaitMain
import sh.transom.signin.awaitText
import sh.transom.testserver.TestServer
import sh.transom.testserver.accept
import sh.transom.testserver.call
import sh.transom.testserver.send

/** @bob has what he asked open on screen when @review-bot answers it. */
@RunWith(RobolectricTestRunner::class)
class WatchingTest {
    @get:Rule val compose = createEmptyComposeRule()
    @get:Rule val server = TestServer()
    @get:Rule val launched = LaunchedApp()

    private lateinit var bot: String
    private lateinit var bob: String
    private lateinit var id: String
    private lateinit var activity: ActivityController<MainActivity>

    @Before
    fun open() {
        bot = server.tokenFor("review-bot")
        bob = server.tokenFor("bob")
        server.accept("bob", bob, bot)
        id = server.send(bob, "review-bot", """{"summary": "What changed?", "prompt": ""}""")
        activity = launched.signedIn(Session(server.url, bob, "bob"))
        compose.awaitText("What changed?")
        compose.onNodeWithText("What changed?").performClick()
        compose.awaitHeading("What changed?")
        catchUp()
    }

    /**
     * The phone hears what the server has and posts its notifications. The main thread waits for
     * it, so the screen has not yet drawn what came, and has not read it.
     */
    private fun catchUp() {
        val account = app.account()!!
        runBlocking { account.background { account.catchUp() }.join() }
    }

    private fun answer() {
        server.call("PUT", "/exchanges/$id/reply", bot, """{"text": "Two fixes."}""")
    }

    @Test
    fun anAnswerBobIsWatchingForIsReadWithoutANotification() {
        answer()
        catchUp()
        assertNull(posted(id))
        compose.awaitText("Two fixes.")
        compose.awaitMain {
            runBlocking { app.database.queue().reads().map { it.exchange } } == listOf(id)
        }
    }

    @Test
    fun markingAnAnswerHeWatchedUnreadMakesNoSound() {
        answer()
        catchUp()
        compose.awaitText("Two fixes.")
        activity.get().onBackPressedDispatcher.onBackPressed()
        compose.awaitHeading("@bob")
        val account = app.account()!!
        runBlocking {
            account.background { account.outbox.mark(id, read = false) }.join()
            account.background { account.notifier.post() }.join()
        }
        assertEquals(true, awaitPosted(id).silent)
    }

    @Test
    fun anAnswerAfterHeLeftTheScreenIsNews() {
        activity.get().onBackPressedDispatcher.onBackPressed()
        compose.awaitHeading("@bob")
        answer()
        catchUp()
        assertEquals(false, awaitPosted(id).silent)
    }

    @Test
    fun anAnswerWithTheAppOffScreenIsNews() {
        activity.pause()
        answer()
        catchUp()
        assertEquals(false, awaitPosted(id).silent)
    }
}

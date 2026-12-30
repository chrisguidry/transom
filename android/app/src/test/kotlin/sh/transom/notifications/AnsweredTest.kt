package sh.transom.notifications

import android.app.Notification
import android.content.Intent
import androidx.core.app.NotificationCompat
import androidx.core.content.pm.ShortcutManagerCompat
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import sh.transom.delivery.Push
import sh.transom.exchange.png
import sh.transom.signin.Session
import sh.transom.signin.app
import sh.transom.testApp
import sh.transom.testserver.TestServer
import sh.transom.testserver.accept
import sh.transom.testserver.call
import sh.transom.testserver.group
import sh.transom.testserver.portray
import sh.transom.testserver.send
import sh.transom.testserver.update

/** What @review-bot answers to what @bob asked reaches @bob's notifications. */
@RunWith(RobolectricTestRunner::class)
class AnsweredTest {
    @get:Rule val server = TestServer()
    @get:Rule val connected = Connected()

    private lateinit var bot: String
    private lateinit var bob: String

    @Before
    fun people() {
        bot = server.tokenFor("review-bot")
        bob = server.tokenFor("bob")
        server.accept("bob", bob, bot)
    }

    private fun ask(json: String = """{"body": "What changed overnight?", "prompt": ""}""") =
        server.send(bob, "review-bot", json)

    private fun answer(id: String, json: String, token: String = bot) {
        server.call("PUT", "/exchanges/$id/reply", token, json)
    }

    /** Bob's question, with [reply] from the bot, once his phone notifies. */
    private fun answered(reply: String = """{"text": "Two **fixes**.\nNo releases."}"""): String {
        connected.signedIn(server, "bob")
        val id = ask()
        answer(id, reply)
        return id
    }

    @Test
    fun anAnswerIsAConversationWithWhoeverAnswered() {
        server.portray(bot, "review-bot", "Review bot", png(8, 8))
        val posted = awaitPosted(answered())
        assertEquals(
            listOf("Me: What changed overnight?", "Review bot: Two fixes.\nNo releases."),
            posted.messages,
        )
        assertEquals("@review-bot", posted.shortcutId)
        assertEquals(
            "@review-bot",
            ShortcutManagerCompat.getDynamicShortcuts(app).single().id,
        )
    }

    @Test
    fun aChoiceIsSaidByItsLabel() {
        connected.signedIn(server, "bob")
        val id = ask("""{"summary": "Merge?", "choices": [{"label": "Merge it", "id": "m"}]}""")
        answer(id, """{"choice": "m", "text": "Tests pass."}""")
        assertEquals(
            listOf("Me: Merge?", "@review-bot: Merge it\nTests pass."),
            awaitPosted(id).messages,
        )
    }

    @Test
    fun anAnswerSoundsAsAnArrivalDoes() {
        val posted = awaitPosted(answered())
        assertEquals(
            listOf("normal", false, NotificationCompat.CATEGORY_MESSAGE),
            listOf(posted.channelId, posted.silent, posted.category),
        )
    }

    @Test
    fun anAnswerToAnUrgentMessageRingsNoAlarm() {
        connected.signedIn(server, "bob")
        val id = ask("""{"summary": "Stop?", "prompt": "", "urgency": "urgent"}""")
        answer(id, """{"text": "Stopped."}""")
        val posted = awaitPosted(id)
        assertEquals(
            listOf("high", NotificationCompat.CATEGORY_MESSAGE, null),
            listOf(posted.channelId, posted.category, posted.fullScreenIntent),
        )
    }

    @Test
    fun anAnswerOpensTheExchangeAndOffersNothingToAnswer() {
        val id = answered()
        val posted = awaitPosted(id)
        val opened = shadowOf(posted.contentIntent).savedIntent.getStringExtra(OPEN_EXCHANGE)
        assertEquals(id to emptyList<String>(), opened to posted.actionTitles)
    }

    @Test
    fun anAnswerOutlivesTheQuestionsDeadline() {
        connected.signedIn(server, "bob")
        val id = ask("""{"summary": "Now?", "prompt": "", "ttl": 60}""")
        answer(id, """{"text": "Yes."}""")
        assertEquals(0, awaitPosted(id).timeoutAfter)
    }

    @Test
    fun itClearsWhenBobReadsItElsewhere() {
        val id = answered()
        awaitPosted(id)
        server.call("PUT", "/exchanges/$id/@bob", bob)
        awaitCleared(id)
    }

    @Test
    fun itClearsWhenBobReadsItHere() {
        val id = answered()
        awaitPosted(id)
        app.account()!!.let { it.background { it.outbox.mark(id, read = true) } }
        awaitCleared(id)
    }

    @Test
    fun swipingItAwayReadsIt() {
        val id = answered()
        awaitPosted(id).swipe()
        awaitCleared(id)
        assertEquals(listOf(id), runBlocking { app.database.queue().reads().map { it.exchange } })
    }

    @Test
    fun bobsOwnAnswerIsNoNews() {
        server.group("team", bob, "review-bot" to bot)
        connected.signedIn(server, "bob")
        val own = server.send(bob, "team", """{"summary": "Lunch?", "prompt": ""}""")
        answer(own, """{"text": "Never mind."}""", token = bob)
        awaitPosted(ask().also { answer(it, """{"text": "Nothing."}""") })
        assertNull(posted(own))
    }

    @Test
    fun anAnswerFromBeforeNotifyingBeganIsNotShown() {
        val before = ask().also { answer(it, """{"text": "Nothing."}""") }
        awaitPosted(answered())
        assertNull(posted(before))
    }

    /** A phone that FCM wakes, with the situation Bob asked about answered and notified of. */
    private inner class Woken {
        private val account = run {
            app.sessions.keep(Session(server.url, bob, "bob"))
            app.account()!!
        }

        init {
            wake()
        }

        val id = ask(SITUATION)

        init {
            answer(id, """{"choice": "Ok"}""")
            wake()
            awaitPosted(id)
        }

        fun wake() = runBlocking { account.background { account.catchUp() }.join() }

        fun askAgain() =
            server.update(bob, "review-bot", SITUATION.replace("Moving", "Moving house"))
    }

    @Test
    fun askingAgainClearsTheAnswer() {
        val phone = Woken()
        phone.askAgain()
        phone.wake()
        awaitCleared(phone.id)
    }

    @Test
    fun theNextAnswerToASituationSoundsAgain() {
        val phone = Woken()
        phone.askAgain()
        answer(phone.id, """{"choice": "Ok", "text": "Again."}""")
        // The phone hears of the question asked again and of its next answer at once.
        phone.wake()
        val again = awaitPosted(phone.id) { it.messages.last().endsWith("Again.") }
        assertEquals(
            false to 0,
            again.silent to (again.flags and Notification.FLAG_ONLY_ALERT_ONCE),
        )
    }

    @Test
    fun markingAnAnswerUnreadAgainMakesNoSound() {
        val id = answered()
        awaitPosted(id)
        val account = app.account()!!
        account.background { account.outbox.markAll(listOf(id)) }
        awaitCleared(id)
        account.background { account.outbox.mark(id, read = false) }
        assertEquals(true, awaitPosted(id).silent)
    }

    @Test
    fun renamingHimselfMakesNoSoundForAnAnswerHeHasHeard() {
        val phone = Woken()
        val id = ask()
        answer(id, """{"text": "Two."}""")
        phone.wake()
        awaitPosted(id)
        server.call("PATCH", "/@bob", bob, """{"name": "robert"}""")
        app.sessions.keep(Session(server.url, bob, "robert"))
        app.restarted()
        val renamed = app.account()!!
        // The background connection posts from the copy before its feed's first list, and the copy
        // still says the old name.
        runBlocking { renamed.background { renamed.notifier.post() }.join() }
        runBlocking { renamed.background { renamed.catchUp() }.join() }
        assertEquals(true, awaitPosted(id).silent)
    }

    /** The app was updated on a phone FCM wakes, and Bob has not opened it since. */
    @Test
    fun theFirstAnswerAfterAnUpdateIsNews() {
        testApp.fcm(Push { "token-1" })
        app.sessions.keep(Session(server.url, bob, "bob"))
        // What the version before kept: when notifying began, and nothing about answers.
        runBlocking { app.database.notified().keep(Notifying(since = 7)) }
        boot(Intent.ACTION_MY_PACKAGE_REPLACED)
        await { runBlocking { app.database.notified().keptAnswers() } > 0 }
        val id = ask()
        answer(id, """{"text": "Two."}""")
        val account = app.account()!!
        runBlocking { account.background { account.catchUp() }.join() }
        assertEquals(false, awaitPosted(id).silent)
    }

    private companion object {
        const val SITUATION =
            """{"summary": "Moving", "ongoing": true, "key": "move", "choices": ["Ok"]}"""
    }
}

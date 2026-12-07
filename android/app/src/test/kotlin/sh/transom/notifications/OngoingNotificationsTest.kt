package sh.transom.notifications

import android.content.Intent
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import java.util.Base64
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import sh.transom.exchange.png
import sh.transom.online
import sh.transom.signin.app
import sh.transom.signin.awaitMain
import sh.transom.signin.awaitText
import sh.transom.testserver.TestServer
import sh.transom.testserver.accept
import sh.transom.testserver.call
import sh.transom.testserver.send
import sh.transom.testserver.update

/**
 * How @bob's notification of an ongoing situation follows it: it sounds only when the server says a
 * revision does, redraws only while it shows, and shows how the situation ended.
 */
@RunWith(RobolectricTestRunner::class)
class OngoingNotificationsTest {
    @get:Rule val compose = createEmptyComposeRule()
    @get:Rule val server = TestServer()
    @get:Rule val connected = Connected()

    private lateinit var alice: String
    private lateinit var bob: String

    @Before
    fun people() {
        alice = server.tokenFor("alice")
        bob = server.tokenFor("bob")
        server.accept("bob", bob, alice)
        connected.signedIn(server, "bob")
    }

    /** Alice tells Bob a disk is hot, with [fields] more of the message as JSON. */
    private fun hot(fields: String = ""): String =
        server.send(alice, "bob", situation("Disk hot", fields))

    /** Alice updates the situation, with [fields] more of the message as JSON. */
    private fun update(summary: String, fields: String = "") {
        server.update(alice, "bob", situation(summary, fields))
    }

    private fun situation(summary: String, fields: String) =
        """{"summary": "$summary", "ongoing": true, "key": "disk", "disposition": "problem"$fields}"""

    /**
     * Waits until the phone has decided what exchange [id]'s [revision] does to its notification.
     */
    private fun awaitDecided(id: String, revision: Int) = await {
        runBlocking { app.database.notified().find(id) }?.revision == revision
    }

    /**
     * Takes exchange [id]'s notification away without reading it, as a restart of the phone does.
     */
    private fun hide(id: String) {
        NotificationManagerCompat.from(app).cancel(id, Notifier.ID)
    }

    @Test
    fun aSituationStaysUntilItEndsAndIsTimedFromItsLatestRevision() {
        val id = hot()
        val posted = awaitPosted(id)
        assertEquals(0L, posted.timeoutAfter)
        update("Disk hotter")
        val updated = awaitPosted(id) { "Disk hotter" in it.messages.single() }
        val listed = server.call("GET", "/exchanges/$id", bob)
        assertEquals(
            java.time.Instant.parse(sh.transom.testserver.field(listed, "updated")).toEpochMilli(),
            updated.`when`,
        )
    }

    @Test
    fun aQuietUpdateRedrawsTheNotificationWithoutASound() {
        val id = hot()
        assertFalse(awaitPosted(id).silent)
        update("Disk hotter")
        assertTrue(awaitPosted(id) { "Disk hotter" in it.messages.single() }.silent)
    }

    @Test
    fun aQuietUpdateDoesNotBringBackANotificationThatIsGone() {
        val id = hot()
        awaitPosted(id)
        hide(id)
        update("Disk hotter")
        awaitDecided(id, 2)
        assertNull(posted(id))
    }

    @Test
    fun aQuietUpdateAfterThePhoneRestartsPostsItAgainWithoutASound() {
        val id = hot()
        awaitPosted(id)
        // A restarted phone shows none of the notifications it had, and a new process remembers
        // nothing it posted but what is in the database.
        NotificationManagerCompat.from(app).cancelAll()
        val account = app.account()!!
        val restarted = Notifier(app, account.store, account.outbox, "bob", account.client)
        account.background { restarted.follow() }
        update("Disk hotter")
        assertTrue(awaitPosted(id) { "Disk hotter" in it.messages.single() }.silent)
    }

    @Test
    fun anUpdateThatRisesToUrgentSoundsAgainAfterBobSwipedItAway() {
        val id = hot()
        awaitPosted(id).swipe()
        awaitCleared(id)
        await {
            online()
            server.call("GET", "/exchanges/$id/@bob", bob) == """{"read":true}"""
        }
        update("Disk on fire", """, "urgency": "urgent"""")
        val posted = awaitPosted(id) { "Disk on fire" in it.messages.single() }
        assertFalse(posted.silent)
        assertEquals("urgent", posted.channelId)
    }

    @Test
    fun theEndRedrawsTheNotificationWithHowItEndedAndNoButtons() {
        val id = hot(""", "choices": [{"label": "Silence 1h", "id": "silence"}]""")
        assertEquals(listOf("Silence 1h"), awaitPosted(id).actionTitles.take(1))
        server.update(alice, "bob", """{"key": "disk", "end": true}""")
        val ended = awaitPosted(id) { "Resolved after" in it.messages.single() }
        assertTrue(ended.actionTitles.isEmpty())
        assertTrue(ended.silent)
    }

    @Test
    fun theEndDoesNotBringBackANotificationThatIsGone() {
        val id = hot()
        awaitPosted(id)
        hide(id)
        server.call("POST", "/exchanges/$id/end", alice)
        awaitDecided(id, 2)
        assertNull(posted(id))
    }

    @Test
    fun eachRevisionShowsItsOwnImage() {
        val image = Base64.getEncoder().encodeToString(png(4, 4))
        val id = hot(""", "attachments": [{"name": "graph.png", "data": "$image"}]""")
        assertTrue(imageOf(awaitPosted(id)).endsWith("/$id.1"))
        update("Disk hotter", """, "attachments": [{"name": "graph.png", "data": "$image"}]""")
        awaitPosted(id) { imageOf(it).endsWith("/$id.2") }
    }

    /** The URI of the image the notification shows. */
    private fun imageOf(notification: android.app.Notification): String =
        NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(notification)!!
            .messages
            .firstNotNullOf { it.dataUri }
            .toString()

    @Test
    fun theFullScreenPageClosesWhenTheSituationEnds() {
        val id = hot(""", "urgency": "urgent"""")
        awaitPosted(id)
        val intent = Intent(app, AlertActivity::class.java).putExtra(AlertActivity.EXCHANGE, id)
        val page = Robolectric.buildActivity(AlertActivity::class.java, intent).setup()
        compose.awaitText("Disk hot")
        server.call("POST", "/exchanges/$id/end", alice)
        compose.awaitMain { page.get().isFinishing }
    }
}

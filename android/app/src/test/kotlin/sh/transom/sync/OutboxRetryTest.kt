package sh.transom.sync

import androidx.work.WorkInfo
import androidx.work.WorkManager
import kotlinx.coroutines.runBlocking
import okhttp3.OkHttpClient
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import sh.transom.Account
import sh.transom.notifications.await
import sh.transom.online
import sh.transom.signin.Session
import sh.transom.signin.app
import sh.transom.testserver.NOWHERE
import sh.transom.testserver.TestServer
import sh.transom.writing.QueuedMessage

/** What @bob wrote goes out as soon as it can, not once an earlier try's backoff is over. */
@RunWith(RobolectricTestRunner::class)
class OutboxRetryTest {
    @get:Rule val server = TestServer()

    private lateinit var bob: String

    @Before
    fun bob() {
        bob = server.tokenFor("bob")
    }

    @After
    fun signOut() {
        runBlocking { app.signedOut() }
    }

    /** The outbox's work that has yet to finish. */
    private fun work(): List<WorkInfo> =
        WorkManager.getInstance(app).getWorkInfosForUniqueWork(OutboxWorker.NAME).get().filterNot {
            it.state.isFinished
        }

    /** The tries of each work that is only waiting for the phone to be online, or for its time. */
    private fun tries() = work().map { it.state to it.runAttemptCount }

    /** Bob's phone has tried to send a message to a server it could not reach. */
    private fun tried(): Account {
        app.sessions.keep(Session(NOWHERE, bob, "bob"))
        val account = app.account()!!
        runBlocking { account.outbox.write("review-bot", "One", asks = true) }
        await {
            online()
            tries() == listOf(WorkInfo.State.ENQUEUED to 1)
        }
        return account
    }

    @Test
    fun theNextMessageIsTriedAtOnce() {
        val account = tried()
        runBlocking { account.outbox.write("review-bot", "Two", asks = true) }
        assertEquals(listOf(WorkInfo.State.ENQUEUED to 0), tries())
    }

    @Test
    fun theFeedConnectingTriesAtOnce() {
        tried()
        val work = WorkManager.getInstance(app)
        val session = Session(server.url, bob, "bob")
        val reached = Account(session, app, work, OkHttpClient(), app.database)
        val following = reached.background { reached.follow() }
        await { tries() == listOf(WorkInfo.State.ENQUEUED to 0) }
        following.cancel()
        runBlocking { reached.forget() }
    }

    /** The process ended after the message was kept, and before WorkManager was asked. */
    @Test
    fun theAppStartingSendsWhatWasNeverAskedFor() {
        runBlocking {
            app.database.unsent().add(QueuedMessage.written("review-bot", "One", asks = true))
        }
        app.sessions.keep(Session(server.url, bob, "bob"))
        app.signedIn()
        await { tries() == listOf(WorkInfo.State.ENQUEUED to 0) }
    }

    @Test
    fun theAppStartingWithNothingQueuedAsksForNothing() {
        app.sessions.keep(Session(server.url, bob, "bob"))
        app.signedIn()
        val following = app.account()!!.let { it.background { it.follow() } }
        await { app.account()!!.sync.connected.value }
        following.cancel()
        assertEquals(emptyList<Any>(), tries())
    }
}

package sh.transom

import android.content.Context
import android.os.Build
import androidx.work.WorkManager
import java.io.File
import java.io.IOException
import java.time.Instant
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import okhttp3.OkHttpClient
import sh.transom.delivery.DeliveryProblem
import sh.transom.delivery.DeliveryState
import sh.transom.delivery.Push
import sh.transom.notifications.Notifier
import sh.transom.notifications.PICTURES
import sh.transom.pictures.Pictures
import sh.transom.settings.Preferences
import sh.transom.settings.forget
import sh.transom.signin.Session
import sh.transom.sync.Backoff
import sh.transom.sync.Client
import sh.transom.sync.Outbox
import sh.transom.sync.OutboxWorker
import sh.transom.sync.Refused
import sh.transom.sync.SignedOut
import sh.transom.sync.Store
import sh.transom.sync.Sync
import sh.transom.sync.SyncDatabase
import sh.transom.sync.Wake
import sh.transom.writing.Contacts

/**
 * What the app does as the one [session] it is signed in with: the [client] that speaks for it, the
 * [store] that keeps its copy of the inbox, the [sync] that keeps the copy current, the [outbox]
 * that WorkManager sends, and the [notifier] that posts its notifications. The app builds one for
 * each sign-in, and [forget] ends it.
 *
 * The feed, the notifier, the outbox's deliveries, and the device's registration run in a scope of
 * the account's own, so [forget] can stop them all before it clears the copy, and none of them
 * writes to the copy after it is cleared.
 *
 * Notifications reach the phone through [push], FCM, when the person chose Google Play services,
 * and otherwise through the connection the phone holds open. [delivery] says where that stands.
 *
 * [signedOut] runs once, with the server's code, when a request learns that the server ended the
 * session, unless the account is already [ending] it by signing out. It runs on the thread of the
 * request that learned it, and returns the job that signs the app out in a scope of its own, since
 * signing out forgets this account and cancels everything in its scope.
 */
class Account(
    val session: Session,
    context: Context,
    private val work: WorkManager,
    http: OkHttpClient,
    database: SyncDatabase,
    private val backoff: Backoff = Backoff(),
    private var push: Push? = null,
    private val signedOut: (code: String?) -> Job? = { null },
) {
    /**
     * Whether the session is over for this account, because the person is signing out or a request
     * already heard that the server ended it, so a refusal from here on is no news.
     */
    private val ending = AtomicBoolean(false)

    /** The app signing out because a request heard that the server ended the session. */
    @Volatile private var signingOut: Job? = null

    val client =
        Client(session.server, session.token, http) { code ->
            if (ending.compareAndSet(false, true)) signingOut = signedOut(code)
        }
    val store = Store(database)
    private val preferences = Preferences(context)
    val sync = Sync(client, store, session.name, backoff) { preferences.heard = Instant.now() }
    val outbox = Outbox(store) { OutboxWorker.schedule(work) }
    val notifier = Notifier(context, store, outbox, session.name, client)

    /** The pictures of the people and agents in the inbox, kept in the app's cache. */
    val pictures = Pictures(client, File(context.cacheDir, PICTURES))
    private val problem = DeliveryProblem(context)

    /** Whom this person can write to. */
    internal val contacts = Contacts(client, store, session.name)

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /** How many callers of [follow] are following now. */
    private val followers = MutableStateFlow(0)

    private var registering: Job? = null

    private val delivering = MutableStateFlow(stateOf(push))

    /**
     * Where delivery stands: [DeliveryState.Connection] without [push], and with it,
     * [DeliveryState.Registering] until the registration settles, then [DeliveryState.Delivering]
     * once the server takes the token, or [DeliveryState.Failing] with the reason it doesn't.
     */
    val delivery: StateFlow<DeliveryState> = delivering.asStateFlow()

    init {
        // The delivery problem's notification follows the state, for as long as the account runs.
        scope.launch { delivering.collect(problem::show) }
        // One feed, however many follow it: the inbox on screen and the background connection
        // both do, and a second connection would only copy the same events twice.
        scope.launch {
            followers
                .map { it > 0 }
                .distinctUntilChanged()
                .collectLatest { following -> if (following) sync.follow() }
        }
        // Each time the feed connects, the server can be reached, so what waits to be sent again is
        // sent now. The contacts are asked for then too, so the phone has them when the person
        // writes a message offline.
        scope.launch {
            sync.connected.collect { connected ->
                if (connected) {
                    send()
                    contacts.refresh()
                }
            }
        }
    }

    /**
     * Asks WorkManager to send what is queued now, if anything is, rather than once an earlier
     * try's backoff is over, or never, when the process ended before it asked.
     */
    suspend fun send() {
        if (outbox.waits()) OutboxWorker.schedule(work)
    }

    /** The `@name` the session signs in as, without its `@`. */
    val name: String
        get() = session.name

    /**
     * Follows the live feed until the caller is cancelled, as the inbox does while the app is on
     * screen, or until the account is forgotten.
     */
    suspend fun follow() {
        followers.update { it + 1 }
        try {
            scope.coroutineContext.job.join()
        } finally {
            followers.update { it - 1 }
        }
    }

    /** Keeps the notifications current, as the background connection does, until cancelled. */
    suspend fun notifying() {
        background { notifier.follow() }.join()
    }

    /**
     * Refreshes the copy from the server once and makes the notifications what it says, as a
     * wake-up does, and returns `false` when the server could not be reached or failed for now, to
     * be asked again later. A session the server ended is not asked again: the app signs out.
     */
    suspend fun catchUp(): Boolean = forWorker {
        try {
            sync.refresh()
            preferences.heard = Instant.now()
        } catch (_: IOException) {
            return@forWorker false
        } catch (refused: Refused) {
            return@forWorker !refused.transient
        } catch (_: SignedOut) {
            return@forWorker true
        }
        notifier.post()
        true
    }

    /**
     * Runs [work] as this account, such as an answer from a notification, so forgetting the account
     * stops it.
     */
    fun background(work: suspend () -> Unit): Job = scope.launch { work() }

    /**
     * Sends the outbox, as [OutboxWorker] asks, and returns `false` to be asked again later. It
     * then makes the notifications what the copy says: the server wakes no one for a reply it did
     * not use, so a phone that FCM wakes would not say that an answer was not used until its next
     * wake-up. A session the server ended is not asked again: the app signs out, which drops what
     * is queued.
     */
    suspend fun deliver(): Boolean = forWorker {
        try {
            outbox.deliver(client, name).also { notifier.post() }
        } catch (_: SignedOut) {
            true
        }
    }

    /**
     * Runs [work] in the account's scope for a worker, and returns its answer, or `true` when the
     * account ended first, since nothing is left to do again. Once a request has heard that the
     * server ended the session, it returns only after the app has signed out: Android may stop the
     * process once the worker returns, and the notification that says the app signed out would be
     * lost with it.
     */
    private suspend fun forWorker(work: suspend () -> Boolean): Boolean {
        val answer = scope.async { work() }
        answer.join()
        signingOut?.join()
        return answer.isCancelled || answer.await()
    }

    /**
     * Registers this phone as a device of the session's, once per account however often it is
     * asked: with FCM's token when there is a [push], and otherwise as a phone that holds the live
     * feed open. Once it settles, [delivery] says how it went.
     */
    @Synchronized fun register(): Job = registering ?: registration()

    /**
     * Delivers through [push] from here on, or through the connection when it is `null`, as when
     * the person changes the choice in Settings: the phone registers again under the same device
     * id, in place of a registration still trying.
     */
    @Synchronized
    fun deliverBy(push: Push?): Job {
        registering?.cancel()
        this.push = push
        delivering.value = stateOf(push)
        return registration()
    }

    /**
     * Registers FCM's new [token] in place of the one before, and of a registration still trying,
     * while the phone delivers through Google Play services. With the connection chosen, the token
     * is not the server's business, and this does nothing.
     */
    @Synchronized
    fun registerToken(token: String): Job? {
        if (push == null) return null
        registering?.cancel()
        return registering { settle(token) }
    }

    private fun registration(): Job = registering {
        val push = push
        if (push == null) registered(Wake.Connection) else settle(push.token())
    }

    /**
     * Runs [registration] as the one registration of the account. A session the server ended stops
     * it with nothing settled, since the app is signing out.
     */
    private fun registering(registration: suspend () -> Unit): Job =
        scope
            .launch {
                try {
                    registration()
                } catch (_: SignedOut) {}
            }
            .also { registering = it }

    private suspend fun settle(token: String?) {
        delivering.value =
            when {
                token == null -> DeliveryState.Failing.NoToken
                // A server that does not take FCM devices refuses the token with 422
                // Unprocessable Entity, a refusal that would come again.
                !registered(Wake.Fcm(token)) -> DeliveryState.Failing.Refused
                else -> {
                    notifier.begin()
                    DeliveryState.Delivering(token)
                }
            }
    }

    /**
     * Registers this phone as a device that the server wakes by [wake], and returns whether the
     * server took it. It tries again after [backoff] while the server cannot be reached or fails
     * for now, and gives up on a refusal that would come again. It throws [SignedOut] when the
     * server ended the session.
     */
    private suspend fun registered(wake: Wake): Boolean {
        var failures = 0
        while (true) {
            try {
                sync.register(Build.MODEL, wake)
                return true
            } catch (_: IOException) {} catch (refused: Refused) {
                if (!refused.transient) return false
            }
            delay(backoff.after(failures++))
        }
    }

    private fun stateOf(push: Push?): DeliveryState =
        if (push == null) DeliveryState.Connection else DeliveryState.Registering

    /** The id this phone registers as a device under. */
    suspend fun deviceId(): String = store.database.device().id()

    /**
     * Withdraws exchange [id], which this person sent, and returns `false` when the server could
     * not be reached or refused, such as for a question answered a moment before.
     */
    suspend fun withdraw(id: String): Boolean = ask { sync.withdraw(id) } is Asked.Answered

    /**
     * Forgets this phone as one of the session's devices, as signing out does first, so the server
     * sends it nothing more. From here on, a request that learns the session is over is part of
     * signing out, and the account does not report it. It tells the caller nothing, since the app
     * signs out whatever the server answers.
     */
    suspend fun deleteDevice() {
        ending.set(true)
        ask { client.forget(name, deviceId()) }
    }

    /**
     * Stops what the account runs and leaves its copy and queue for the account that follows it, as
     * after a rename, when the same session goes on under its new name.
     */
    fun close() {
        scope.cancel()
    }

    /**
     * Ends the account, as signing out does: stops what it runs, drops what the outbox would still
     * send, and clears the copy, so the next person to sign in on this phone sees none of it.
     */
    suspend fun forget() {
        scope.coroutineContext.job.cancelAndJoin()
        work.cancelUniqueWork(OutboxWorker.NAME)
        store.clear()
    }
}

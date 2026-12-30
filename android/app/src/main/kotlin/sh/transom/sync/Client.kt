package sh.transom.sync

import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import okhttp3.ResponseBody
import okhttp3.coroutines.executeAsync
import sh.transom.exchange.Exchange
import sh.transom.exchange.Reply
import sh.transom.exchange.State
import sh.transom.exchange.TransomJson

/**
 * transom's HTTP API as one person, with a bearer token: an issuer's access token, or the session
 * token the app gets when it signs in.
 *
 * Each call throws [IOException] when the server cannot be reached, [SignedOut] when the server has
 * ended the session, and [Refused] when it answers with any other failure. [signedOut] hears of
 * each [SignedOut] with its code before the call throws it, so whichever request learns first that
 * the session is over can sign the app out.
 */
class Client(
    server: String,
    private val token: String,
    internal val http: OkHttpClient = OkHttpClient(),
    private val signedOut: (code: String?) -> Unit = {},
) {
    private val base: HttpUrl = server.trimEnd('/').toHttpUrl()

    /** [name]'s exchanges, sent and received, newest first, that pass [filters]. */
    suspend fun exchanges(name: String, filters: Filters = Filters()): List<Exchange> {
        val url = url("@$name", "exchanges").newBuilder()
        filters.state?.let { url.addQueryParameter("state", TransomJson.encodeState(it)) }
        filters.read?.let { url.addQueryParameter("read", it.toString()) }
        filters.question?.let { url.addQueryParameter("question", it.toString()) }
        filters.limit?.let { url.addQueryParameter("limit", it.toString()) }
        return receive<Listed>(request(url.build())).exchanges
    }

    /** The whole exchange [id], as this person sees it. */
    suspend fun exchange(id: String): Exchange = receive(request(url("exchanges", id)))

    /**
     * Replies to exchange [id] with [choice], a choice's key or label, and [text], at least one of
     * them. Repeating the same reply is safe, so a reply queued offline can be sent again. With
     * [revision], the reply answers that revision of an ongoing exchange, and the server refuses it
     * with a 409 once a later one has replaced it.
     */
    suspend fun reply(
        id: String,
        choice: String? = null,
        text: String? = null,
        revision: Int? = null,
    ): Replied {
        val body = TransomJson.encodeToString(ReplyBody(choice, text, revision)).toRequestBody(JSON)
        val request = request(url("exchanges", id, "reply")).put(body)
        return try {
            Replied.Accepted(receive(request))
        } catch (refused: Refused) {
            // A reply to a revision refused with no reply that won is one that a later revision
            // replaced, as an update that changes the choices does.
            val winner = refused.winner
            when {
                winner != null -> Replied.Lost(winner)
                revision != null && refused.status == 409 -> Replied.Changed
                else -> throw refused
            }
        }
    }

    /**
     * Ends ongoing exchange [id], as its sender or one of its recipients, and returns it ended, or
     * `null` when it had ended already, whoever ended it.
     */
    suspend fun end(id: String): Exchange? {
        // The exchange has an id, and the answer for one that had ended already has none.
        val ended: JsonObject =
            receive(request(url("exchanges", id, "end")).post(ByteArray(0).toRequestBody()))
        return if ("id" in ended) TransomJson.decodeFromJsonElement(Exchange.serializer(), ended)
        else null
    }

    /** Takes back the message of exchange [id], which only its sender may do while it is open. */
    suspend fun withdraw(id: String): Exchange =
        receive(request(url("exchanges", id, "message")).delete())

    /** Marks exchange [id] [read] or unread for [name], this person, and returns the new state. */
    suspend fun mark(id: String, name: String, read: Boolean): Boolean {
        val url = request(url("exchanges", id, "@$name"))
        val request = if (read) url.put(ByteArray(0).toRequestBody()) else url.delete()
        return receive<ReadState>(request).read
    }

    /**
     * Marks each of [ids] read for [name], this person, in one request, and returns the ids the
     * server changed. It leaves out each one already read, and each one [name] did not receive.
     */
    suspend fun markRead(name: String, ids: List<String>): List<String> {
        val body = TransomJson.encodeToString(Marking(ids)).toRequestBody(JSON)
        return receive<Marked>(request(url("@$name", "read")).post(body)).read
    }

    /**
     * The bytes of the picture at [url], which the server gives as an identity's `…_picture`. Only
     * its path and version are taken, and asked of this client's own server, as the web asks its
     * own origin, so the bearer token never goes anywhere else, and a server that knows its public
     * URL by another name than the one this phone uses is still asked by the phone's.
     */
    suspend fun picture(url: String): ByteArray = fetch(request(own(url))) { it.bytes() }

    /** The path and query of [url] on this client's own server. */
    private fun own(url: String): HttpUrl {
        val given = base.resolve(url) ?: base
        return base
            .newBuilder()
            .encodedPath(given.encodedPath)
            .encodedQuery(given.encodedQuery)
            .build()
    }

    /**
     * Registers this phone as [name]'s device [device], called [deviceName], which the server wakes
     * by [wake]. Registering again replaces it.
     */
    suspend fun register(
        name: String,
        device: String,
        deviceName: String,
        wake: Wake = Wake.Connection,
    ) {
        val body = buildJsonObject {
            put("name", deviceName)
            putJsonObject("wake") {
                when (wake) {
                    Wake.Connection -> put("connection", true)
                    is Wake.Fcm -> put("fcm", wake.token)
                }
            }
        }
        val request =
            request(url("@$name", "devices", device)).put(body.toString().toRequestBody(JSON))
        send(request)
    }

    /**
     * The bytes of the image attached to a message at [url], the attachment's `url`, which names
     * the revision of the message it belongs to. Only its path and query are taken, and asked of
     * this client's own server, as [picture] does, so the bearer token only ever goes there.
     */
    suspend fun attachment(url: String): ByteArray = fetch(request(own(url))) { it.bytes() }

    /**
     * [url], which the server may give as a path such as `/exchanges/…`, made absolute on this
     * client's server. What is no URL at all is returned as it is.
     */
    fun resolve(url: String): String = base.resolve(url)?.toString() ?: url

    internal fun url(vararg segments: String): HttpUrl =
        base.newBuilder().apply { segments.forEach { addPathSegment(it) } }.build()

    internal fun request(url: HttpUrl): Request.Builder =
        Request.Builder().url(url).header("Authorization", "Bearer $token")

    /**
     * Sends [request] and reads the JSON of a success, or throws the [failure]. A success that is
     * not what transom answers came from something in front of it, such as a network's sign-in
     * page, so the server was not reached.
     */
    internal suspend inline fun <reified T> receive(request: Request.Builder): T {
        val answer = send(request)
        return try {
            TransomJson.decodeFromString<T>(answer)
        } catch (other: SerializationException) {
            throw IOException("what answered is not transom", other)
        }
    }

    /** Sends [request] and returns the body of a success, or throws the [failure]. */
    internal suspend fun send(request: Request.Builder): String =
        fetch(request.header("Accept", "application/json")) { it.string() }

    /** Sends [request] and reads the body of a success, or throws the [failure]. */
    private suspend fun <T> fetch(request: Request.Builder, read: (ResponseBody) -> T): T =
        withContext(Dispatchers.IO) {
            http.newCall(request.build()).executeAsync().use {
                if (!it.isSuccessful) throw failure(it)
                read(it.body)
            }
        }

    /**
     * The failure [response] answers with. A 401 that carries transom's own challenge means the
     * session is over, which [signedOut] hears of. A 401 without it came from something in front of
     * the server, such as a proxy, and is a [Refused] like any other.
     */
    internal fun failure(response: Response): Exception {
        val failure = Refused.of(response.code, response.body.string())
        val challenge = response.header("WWW-Authenticate").orEmpty()
        if (response.code != 401 || !challenge.isTransoms()) return failure
        signedOut(failure.code)
        return SignedOut(failure.code)
    }
}

/** Whether this `WWW-Authenticate` challenge is transom's, which names its realm. */
private fun String.isTransoms(): Boolean =
    startsWith("Bearer ", ignoreCase = true) && "realm=\"transom\"" in this

internal val JSON = "application/json".toMediaType()

/** What the list at `/@{name}/exchanges` can be narrowed to. Each filter left `null` is not one. */
data class Filters(
    val state: State? = null,
    val read: Boolean? = null,
    val question: Boolean? = null,
    /** How many to list, newest first: the server lists every exchange it keeps unless asked. */
    val limit: Int? = null,
)

/** How a reply turned out. */
sealed interface Replied {
    /** The reply is the exchange's reply, and this is the exchange with it. */
    data class Accepted(val exchange: Exchange) : Replied

    /** Someone else replied first, with [winner]: the first reply wins. */
    data class Lost(val winner: Reply) : Replied

    /** The sender updated the ongoing exchange first, so the reply answered a revision gone. */
    data object Changed : Replied
}

/**
 * The server answered [status] with [reason], and [code], its word for the failure, when it gave
 * one. [winner] is the reply that won when a reply came after another one.
 */
class Refused(
    val status: Int,
    val reason: String,
    val winner: Reply? = null,
    val code: String? = null,
) : Exception("transom answered $status: $reason") {
    /**
     * Whether the same request may succeed later: the server or something before it is failing for
     * now. A 401 is one only when something in front of the server sent it, since transom's own 401
     * is [SignedOut]. Any other failure would fail again.
     */
    val transient: Boolean
        get() = status == 401 || status == 408 || status == 429 || status >= 500

    internal companion object {
        /**
         * The failure in [body], which transom writes as `{"error": …, "code": …}` and anything
         * else may not.
         */
        fun of(status: Int, body: String): Refused {
            val failure = runCatching { TransomJson.decodeFromString<Failure>(body) }.getOrNull()
            return Refused(status, failure?.error ?: body, failure?.reply, failure?.code)
        }
    }
}

/**
 * The server ended this session, as signing out elsewhere, forgetting this phone, or the issuer's
 * refusal to refresh it does. Every request made with it fails the same way until the person signs
 * in again, so nothing is worth sending again. [code] is the server's word for why, such as
 * `session_ended`, when it gave one.
 */
class SignedOut(val code: String?) : Exception("transom ended the session: $code")

@Serializable
private class Failure(val error: String, val reply: Reply? = null, val code: String? = null)

@Serializable private class Listed(val exchanges: List<Exchange>)

@Serializable
private class ReplyBody(val choice: String?, val text: String?, val revision: Int? = null)

@Serializable private class ReadState(val read: Boolean)

@Serializable private class Marking(val exchanges: List<String>)

@Serializable private class Marked(val read: List<String>)

/** A state as the server spells it, such as `open`. */
private fun Json.encodeState(state: State): String =
    (encodeToJsonElement(State.serializer(), state) as JsonPrimitive).content

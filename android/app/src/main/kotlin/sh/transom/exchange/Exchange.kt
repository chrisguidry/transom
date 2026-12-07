package sh.transom.exchange

import java.time.Instant
import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.Json

/**
 * An exchange as `GET /exchanges/{id}`, the list at `/@{name}/exchanges`, and its live feed give
 * it: the sender's [message] and, once there is one, the [reply].
 *
 * [from] and [to] are names with their `@`, and [fromName], [fromPicture], [toName], and
 * [toPicture] are each party's display name and the URL of its picture, when it has them. [url] is
 * absolute only when the server knows its public URL, and otherwise a path such as
 * `/exchanges/01JB…`. [read] is this person's private read state, which the list gives only to the
 * exchange's recipients and which `GET /exchanges/{id}` never gives.
 *
 * [replaces] is the exchange with the same key that this one ended as `replaced`. [repeats] counts
 * how many times the server has shown an urgent exchange again while it went unread.
 *
 * [waiting] says whether the exchange waits on this person's answer, and [replyable] whether this
 * person may reply to it, as the server decides. A server that predates them sends neither, and the
 * inbox decides for itself. A [state] this app does not know reads as [State.UNKNOWN].
 */
@Serializable
data class Exchange(
    val id: String,
    val url: String,
    val state: State = State.UNKNOWN,
    val question: Boolean,
    val from: String,
    val to: String,
    @Serializable(with = InstantText::class) val created: Instant,
    val message: Message,
    val reply: Reply? = null,
    @Serializable(with = InstantText::class) val expires: Instant? = null,
    val read: Boolean? = null,
    @SerialName("from_name") val fromName: String? = null,
    @SerialName("from_picture") val fromPicture: String? = null,
    @SerialName("to_name") val toName: String? = null,
    @SerialName("to_picture") val toPicture: String? = null,
    val replaces: String? = null,
    val repeats: Int = 0,
    val waiting: Boolean? = null,
    val replyable: Boolean? = null,
)

/**
 * The disposition the exchange's badge shows: the one the server gave, or, for a copy kept from
 * before the server gave one, what the server would give a message whose sender set none.
 */
val Exchange.disposition: Disposition
    get() = message.disposition ?: if (question) Disposition.QUESTION else Disposition.INFORMATIONAL

/** Where an exchange stands: `pending` → `open` → one of the final states. */
@Serializable
enum class State {
    /** Held while the recipient decides whether to accept a sender it has not accepted yet. */
    @SerialName("pending") PENDING,
    @SerialName("open") OPEN,
    @SerialName("replied") REPLIED,
    @SerialName("expired") EXPIRED,
    @SerialName("withdrawn") WITHDRAWN,
    @SerialName("declined") DECLINED,

    /** Ended by a later message from the same sender, to the same recipient, with the same key. */
    @SerialName("replaced") REPLACED,

    /** An ongoing situation that is over. */
    @SerialName("ended") ENDED,

    /**
     * A state from a later server. It is final, so the exchange shows as closed rather than failing
     * the whole list or the feed's event.
     */
    @SerialName("unknown") UNKNOWN;

    /** Whether the exchange has ended, so nothing more will change it. */
    val isFinal: Boolean
        get() = this != PENDING && this != OPEN
}

/**
 * The recipient's leg: a choice, text, or both, from [by] (a name with its `@`) [at] a time.
 * [byName] and [byPicture] are the replier's display name and picture, when it has them.
 */
@Serializable
data class Reply(
    val choice: String? = null,
    val text: String? = null,
    val by: String,
    @Serializable(with = InstantText::class) val at: Instant,
    @SerialName("by_name") val byName: String? = null,
    @SerialName("by_picture") val byPicture: String? = null,
)

/**
 * How transom's JSON is read and written. Fields the server adds later are skipped, so an older app
 * keeps reading a newer server. A `null` where a field has a default reads as the default: the
 * server writes `"attachments": null` for a message without any, and an urgency added later reads
 * as [Urgency.NORMAL].
 */
val TransomJson = Json {
    ignoreUnknownKeys = true
    explicitNulls = false
    coerceInputValues = true
}

/** A timestamp as the server writes it: RFC 3339 in UTC, such as `2026-11-04T09:30:00.123Z`. */
internal object InstantText : KSerializer<Instant> {
    override val descriptor = PrimitiveSerialDescriptor("Instant", PrimitiveKind.STRING)

    override fun deserialize(decoder: Decoder): Instant = Instant.parse(decoder.decodeString())

    override fun serialize(encoder: Encoder, value: Instant) =
        encoder.encodeString(value.toString())
}

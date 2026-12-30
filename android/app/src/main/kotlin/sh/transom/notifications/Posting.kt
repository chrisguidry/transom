package sh.transom.notifications

import android.app.Notification
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.graphics.Typeface
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.style.StyleSpan
import androidx.core.app.NotificationCompat
import androidx.core.app.Person
import androidx.core.app.RemoteInput
import androidx.core.content.pm.ShortcutInfoCompat
import androidx.core.content.pm.ShortcutManagerCompat
import androidx.core.graphics.drawable.IconCompat
import androidx.core.net.toUri
import java.io.File
import java.time.Instant
import sh.transom.MainActivity
import sh.transom.R
import sh.transom.exchange.Exchange
import sh.transom.exchange.Urgency
import sh.transom.exchange.disposition
import sh.transom.exchange.howItEnded
import sh.transom.exchange.notUsed
import sh.transom.exchange.said
import sh.transom.exchange.title
import sh.transom.pictures.Badge
import sh.transom.pictures.Pictures
import sh.transom.pictures.avatar
import sh.transom.pictures.drawBadge
import sh.transom.pictures.statusIcon
import sh.transom.sync.Client

/** How a notification that is posted alerts the person. */
internal enum class Alert {
    /** It makes no sound and no heads-up. */
    QUIET,

    /** It alerts as its channel says, unless Android shows it already. */
    ONCE,

    /** It alerts as its channel says even though Android shows it already, as a repeat does. */
    AGAIN,
}

/**
 * Makes the notification of each [Shown] exchange. Each sender is a conversation: the notification
 * is `MessagingStyle`, from the sender as a [Person] with the sender's picture, with a long-lived
 * shortcut of the sender's own, so Android's long-press menu lets the person make one sender a
 * priority conversation or silence it.
 *
 * The first image the message carries is a message of its own in the conversation, which Android
 * shows in the expanded notification. It comes before the text: Android keeps a conversation's last
 * messages in view, and a tall image after the text pushes the summary out of sight. The collapsed
 * notification shows the text with the image beside it. `BigPictureStyle` would show it larger, but
 * a notification has one style, and that one is no conversation: the sender's own settings in the
 * long-press menu, and its place in the shade's conversations, would go with it.
 *
 * An answer to what this person asked is a conversation with whoever answered, which is the same
 * conversation as the messages they send.
 */
internal class Posting(private val context: Context, private val client: Client) {
    private val markdown = notificationMarkdown(client::resolve)
    private val me = Person.Builder().setName(context.getString(R.string.me)).setKey(ME).build()
    private val shortcuts = mutableMapOf<String, String>()
    private val pictures = Pictures(client, File(context.cacheDir, PICTURES))
    val images = NotificationImages(context, client)

    /** The notification [shown] makes, posted to alert as [alert] says, at [now]. */
    suspend fun notification(shown: Shown, alert: Alert, now: Instant): Notification {
        if (shown is Shown.Answered) return answer(shown, alert)
        val exchange = shown.entry.exchange
        val urgency = exchange.message.urgency
        val badge = Badge.of(exchange.disposition)
        val sender = person(exchange.from, exchange.fromName, exchange.fromPicture, badge)
        shortcut(sender, looks = "${sender.name}\n${exchange.fromPicture}\n$badge")
        val style = NotificationCompat.MessagingStyle(me)
        images.first(exchange)?.let { (type, uri) ->
            style.addMessage(
                NotificationCompat.MessagingStyle.Message(
                        context.getString(R.string.image),
                        exchange.updated.toEpochMilli(),
                        sender,
                    )
                    .setData(type, uri),
            )
        }
        // An urgent message says how many times it has rung, so a person who checks the phone
        // knows whether more rings are coming. It is the text's last line, since Android shows
        // nothing of a conversation's sub-text.
        val text = SpannableStringBuilder(notificationText(exchange.message, markdown))
        if (exchange.message.urgency == Urgency.URGENT && shown is Shown.Asking) {
            val rang = exchange.repeats + 1
            text.italicLine(context.resources.getQuantityString(R.plurals.rang, RINGS, rang, RINGS))
        }
        // An ongoing exchange that ended says how, in the words its row in the inbox says it.
        if (shown is Shown.Ended) exchange.howItEnded?.let { text.italicLine(it) }
        style.addMessage(text, exchange.updated.toEpochMilli(), sender)
        when (shown) {
            is Shown.Sent -> style.addMessage(shown.said, now.toEpochMilli(), null as Person?)
            is Shown.Lost -> lost(style, shown)
            else -> {}
        }
        val urgent = urgency == Urgency.URGENT
        val builder =
            conversation(exchange, urgency, sender, style, alert)
                .setSmallIcon(smallIcon(exchange.fromPicture))
                .setCategory(
                    if (urgent) NotificationCompat.CATEGORY_ALARM
                    else NotificationCompat.CATEGORY_MESSAGE,
                )
                .setWhen(exchange.updated.toEpochMilli())
                .setSilent(alert == Alert.QUIET || shown !is Shown.Asking)
        // An ongoing exchange's deadline is a lease that each update renews, so the notification
        // stays until the exchange ends rather than timing out while the situation goes on.
        exchange.expires
            ?.takeUnless { exchange.ongoing }
            ?.let {
                builder.setTimeoutAfter((it.toEpochMilli() - now.toEpochMilli()).coerceAtLeast(1))
            }
        // The full-screen page shows only as the notification alerts, and only where the person
        // allows it; otherwise Android shows the notification as a heads-up, as for high urgency.
        val alerting = urgent && shown is Shown.Asking && alert != Alert.QUIET
        if (alerting && context.mayShowFullScreen()) {
            builder.setFullScreenIntent(page(exchange.id), true)
        }
        if (shown is Shown.Asking) actions(builder, exchange)
        return builder.build()
    }

    /**
     * The notification of an answer to what this person asked: what they asked, by its title, from
     * "Me", then what whoever answered said, the choice by its label and the text as Markdown. It
     * alerts on the channel of the message it answers, except that an answer to an urgent one rings
     * no alarm. It has no buttons, since there is nothing left to answer, and it outlives the
     * question's deadline.
     */
    private suspend fun answer(shown: Shown.Answered, alert: Alert): Notification {
        val exchange = shown.entry.exchange
        val reply = shown.reply
        val by = person(reply.by, reply.byName, reply.byPicture)
        shortcut(by, looks = "${by.name}\n${reply.byPicture}\n")
        val said = notificationText(reply.choice?.let { exchange.said(it, null) }, markdown, reply)
        val style =
            NotificationCompat.MessagingStyle(me)
                .addMessage(
                    exchange.message.title,
                    exchange.updated.toEpochMilli(),
                    null as Person?,
                )
                .addMessage(said, reply.at.toEpochMilli(), by)
        val urgency = minOf(exchange.message.urgency, Urgency.HIGH)
        return conversation(exchange, urgency, by, style, alert)
            .setSmallIcon(smallIcon(reply.byPicture))
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setWhen(reply.at.toEpochMilli())
            .setSilent(alert == Alert.QUIET)
            .build()
    }

    /**
     * What the notification of every [exchange] has: the conversation [with] someone that [style]
     * holds, on the channel of [urgency], which opens the exchange when tapped and reads it when
     * swiped away.
     */
    private fun conversation(
        exchange: Exchange,
        urgency: Urgency,
        with: Person,
        style: NotificationCompat.MessagingStyle,
        alert: Alert,
    ): NotificationCompat.Builder =
        NotificationCompat.Builder(context, Channels.of(urgency, context))
            .setStyle(style)
            .setShortcutId(with.key)
            .setShowWhen(true)
            .setOnlyAlertOnce(alert != Alert.AGAIN)
            .setAutoCancel(true)
            .setAllowSystemGeneratedContextualActions(false)
            .setContentIntent(open(exchange.id))
            .setDeleteIntent(broadcast(NotificationReceiver.DISMISS, exchange.id))

    /**
     * The notification's buttons, three at most, since Android drops any after the third. Tapping
     * the notification opens the exchange, so no button does.
     * - An urgent message leads with Got it, as its full-screen page does.
     * - A question with a prompt answers in a reply box labelled with the prompt, with the choices
     *   as chips when they all fit. Without a prompt, each choice is a button of its own, or, when
     *   they do not all fit, Answer… opens the exchange, so no choice is dropped without a sign.
     * - Then the links, each labelled with its title. An alert whose choices are actions beside its
     *   links, such as Silence beside a dashboard, leads with its first link.
     *
     * Answering and following a link need an unlocked phone. Got it, which reads the message as
     * swiping it away does, needs none.
     */
    private fun actions(builder: NotificationCompat.Builder, exchange: Exchange) {
        val message = exchange.message
        val id = exchange.id
        val acknowledge =
            listOfNotNull(
                if (message.urgency == Urgency.URGENT)
                    action(
                        context.getString(R.string.acknowledge),
                        broadcast(NotificationReceiver.ACKNOWLEDGE, id),
                        unlocked = false,
                    )
                else null,
            )
        val links =
            message.links.map { link ->
                val view =
                    Intent(context, LinkActivity::class.java)
                        .setData(client.resolve(link.href).toUri())
                action(
                    link.title ?: context.getString(R.string.open_link),
                    activity(view, "$id:${link.href}"),
                )
            }
        // An urgent alert puts its choices right after Got it, as its full-screen page does.
        val leading =
            if (acknowledge.isEmpty() && message.prompt == null && message.choices.isNotEmpty())
                links.take(1)
            else emptyList()
        val room = MOST_ACTIONS - acknowledge.size - leading.size
        val answers =
            when {
                message.prompt != null -> listOf(reply(exchange))
                message.choices.size > room ->
                    listOf(action(context.getString(R.string.answer_in_app), open(id)))
                else ->
                    message.choices.map {
                        action(
                            it.label,
                            broadcast(NotificationReceiver.CHOOSE, id, choice = it.key),
                        )
                    }
            }
        (acknowledge + leading + answers + (links - leading.toSet()))
            .take(MOST_ACTIONS)
            .forEach(builder::addAction)
    }

    /**
     * The reply box, labelled with the prompt, which takes text, and offers the choices as chips
     * when they all fit.
     */
    private fun reply(exchange: Exchange): NotificationCompat.Action {
        val message = exchange.message
        val label = message.prompt?.takeIf { it.isNotEmpty() } ?: context.getString(R.string.reply)
        val input =
            RemoteInput.Builder(NotificationReceiver.ANSWER)
                .setLabel(label)
                .setChoices(message.chips.map { it.label }.toTypedArray())
                .setAllowFreeFormInput(true)
                .build()
        return NotificationCompat.Action.Builder(
                icon,
                context.getString(R.string.reply),
                broadcast(NotificationReceiver.REPLY, exchange.id, mutable = true),
            )
            .addRemoteInput(input)
            .setAllowGeneratedReplies(false)
            .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_REPLY)
            .setShowsUserInterface(false)
            .build()
    }

    /** Ends the text with [line], on a line of its own, in italics. */
    private fun SpannableStringBuilder.italicLine(line: String) {
        append('\n')
        append(line, StyleSpan(Typeface.ITALIC), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
    }

    private fun action(label: String, intent: PendingIntent, unlocked: Boolean = true) =
        NotificationCompat.Action.Builder(icon, label, intent)
            .setAuthenticationRequired(unlocked)
            .build()

    private val icon = IconCompat.createWithResource(context, R.drawable.ic_notification)

    /**
     * Says that this person's answer was not used, in the words the inbox's row says it, as a
     * message after the question from whoever answered first.
     */
    private suspend fun lost(style: NotificationCompat.MessagingStyle, shown: Shown.Lost) {
        val reply = shown.reply
        style.addMessage(
            shown.entry.exchange.notUsed(shown.mine, reply),
            reply.at.toEpochMilli(),
            person(reply.by, reply.byName, reply.byPicture),
        )
    }

    /**
     * The party [handle], a name with its `@`, as Android shows a person in a conversation: by its
     * [name] when it has one, with its [picture] or its initials, and the [badge] of its message's
     * disposition, as the inbox draws it. The picture carries no urgency: the shade's bell, the
     * channel, and an urgent message's alarm already say it. No one is marked a bot: transom treats
     * people and agents the same, and Android offers the conversation's choices only for a person.
     */
    private suspend fun person(
        handle: String,
        name: String?,
        picture: String?,
        badge: Badge? = null,
    ): Person {
        val shown = name ?: handle
        val drawn = avatar(pictures.bitmap(picture, ICON), shown, ICON)
        badge?.let { drawn.drawBadge(it) }
        return Person.Builder()
            .setName(shown)
            .setKey(handle)
            .setBot(false)
            .setIcon(IconCompat.createWithBitmap(drawn))
            .build()
    }

    /**
     * The status bar icon of a message from the sender with [picture]: the mark on the sender's
     * picture, or transom's own icon when the picture has none that stands alone.
     */
    private suspend fun smallIcon(picture: String?): IconCompat =
        pictures
            .bitmap(picture, STATUS_ICON)
            ?.let { statusIcon(it, STATUS_ICON) }
            ?.let { IconCompat.createWithBitmap(it) } ?: icon

    /**
     * Keeps a long-lived shortcut for [sender], which Android needs to treat the notification as a
     * conversation, with the sender's name and icon. It is pushed again only when how it [looks]
     * changes, as for a message of another disposition, since pushing it again changes nothing.
     */
    private fun shortcut(sender: Person, looks: String) {
        val key = checkNotNull(sender.key)
        if (shortcuts.put(key, looks) == looks) return
        val shortcut =
            ShortcutInfoCompat.Builder(context, key)
                .setShortLabel(checkNotNull(sender.name))
                .setLongLived(true)
                .setPerson(sender)
                .setIcon(sender.icon)
                .setIntent(Intent(Intent.ACTION_MAIN, null, context, MainActivity::class.java))
                .build()
        ShortcutManagerCompat.pushDynamicShortcut(context, shortcut)
    }

    /** Opens exchange [id] in the app, or the inbox when it is `null`. */
    private fun open(id: String?): PendingIntent =
        activity(
            Intent(context, MainActivity::class.java).apply {
                id?.let { putExtra(OPEN_EXCHANGE, it) }
            },
            id ?: "inbox",
        )

    /** Shows urgent exchange [id] full screen, over the lock screen. */
    private fun page(id: String): PendingIntent =
        activity(
            Intent(context, AlertActivity::class.java)
                .putExtra(AlertActivity.EXCHANGE, id)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            id,
        )

    /**
     * [intent] as a pending activity. Its identifier is [id], so each exchange's pending intents
     * stay apart rather than replacing each other's extras.
     */
    private fun activity(intent: Intent, id: String): PendingIntent =
        PendingIntent.getActivity(
            context,
            0,
            intent.setIdentifier("${intent.component?.className}:${intent.action}:$id"),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )

    /**
     * [action] on exchange [id], sent to [NotificationReceiver]. A reply's must be [mutable], since
     * Android adds what was typed or chosen to it.
     */
    private fun broadcast(
        action: String,
        id: String,
        mutable: Boolean = false,
        choice: String? = null,
    ): PendingIntent {
        // A choice's button carries its key, so each choice's intent is told apart by it, or
        // Android would give every button the extras of the last.
        val intent =
            Intent(context, NotificationReceiver::class.java)
                .setAction(action)
                .setIdentifier(listOfNotNull(id, choice).joinToString(":"))
                .putExtra(NotificationReceiver.EXCHANGE, id)
                .putExtra(NotificationReceiver.CHOICE, choice)
        val mutability = if (mutable) PendingIntent.FLAG_MUTABLE else PendingIntent.FLAG_IMMUTABLE
        return PendingIntent.getBroadcast(
            context,
            0,
            intent,
            mutability or PendingIntent.FLAG_UPDATE_CURRENT,
        )
    }
}

/** The extra of the intent that opens the app on an exchange, holding its id. */
const val OPEN_EXCHANGE = "sh.transom.extra.EXCHANGE"

/** The directory under the app's cache where the pictures of identities are kept. */
internal const val PICTURES = "pictures"

/**
 * How many pixels a side a sender's icon is drawn at, enough for the largest icon Android shows.
 */
private const val ICON = 192

/** How many pixels a side a status bar icon is drawn at: 24dp at the densest screens. */
private const val STATUS_ICON = 96

/** The most buttons Android shows under a notification; it drops any after them. */
private const val MOST_ACTIONS = 3

/** How many times an urgent message rings: once, and three repeats, as plan 18 schedules them. */
internal const val RINGS = 4

private const val ME = "me"

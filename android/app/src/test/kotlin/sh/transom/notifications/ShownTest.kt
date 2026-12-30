package sh.transom.notifications

import java.time.Instant
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import sh.transom.exchange.Reply
import sh.transom.exchange.State
import sh.transom.exchange.Urgency
import sh.transom.sync.InboxEntry
import sh.transom.sync.Sending
import sh.transom.sync.exchange

/** Which of @bob's exchanges have a notification, and what it shows. */
class ShownTest {
    private val since = Instant.ofEpochSecond(100)
    private val answers = Instant.ofEpochSecond(180)
    private val now = Instant.ofEpochSecond(200)

    private fun InboxEntry.shown(posted: Notified? = null) =
        shown("bob", since, answers, posted, now)

    private fun entry(
        question: Boolean = true,
        state: State = State.OPEN,
        read: Boolean? = false,
        from: String = "@alice",
        created: Long = 150,
        sending: Sending? = null,
        reply: Reply? = null,
        expires: Long? = null,
        lost: Sending? = null,
    ) =
        InboxEntry(
            exchange("x", from = from, state = state, question = question, created = created)
                .copy(reply = reply, expires = expires?.let(Instant::ofEpochSecond)),
            read,
            sending,
            lost,
        )

    private val alices = Reply(choice = "Hold", by = "@alice", at = now)
    private val bobs = Sending("deploy", null)

    @Test
    fun anOpenUnreadQuestionAsks() {
        val entry = entry()
        assertEquals(Shown.Asking(entry), entry.shown())
    }

    @Test
    fun aQuestionThatArrivedBeforeNotifyingBeganStillAsks() {
        val entry = entry(created = 50)
        assertEquals(Shown.Asking(entry), entry.shown())
    }

    @Test
    fun anOngoingExchangeThatEndedWhileItShowedShowsTheEnd() {
        val entry = entry(question = false, state = State.ENDED)
        assertEquals(Shown.Ended(entry), entry.shown(Notified("x")))
    }

    @Test
    fun anOngoingExchangeThatEndedUnshownHasNone() =
        assertNull(entry(question = false, state = State.ENDED).shown())

    @Test
    fun aNotificationUpdatedSinceNotifyingBeganIsNews() {
        val entry =
            InboxEntry(
                exchange("x", question = false, created = 50)
                    .copy(ongoing = true, updated = Instant.ofEpochSecond(150)),
                read = false,
                sending = null,
            )
        assertEquals(Shown.Asking(entry), entry.shown())
    }

    @Test fun aReadQuestionDoesNot() = assertNull(entry(read = true).shown())

    @Test fun anEndedQuestionDoesNot() = assertNull(entry(state = State.WITHDRAWN).shown())

    @Test fun aPendingQuestionDoesNot() = assertNull(entry(state = State.PENDING).shown())

    @Test fun aQuestionPastItsDeadlineDoesNot() = assertNull(entry(expires = 199).shown())

    @Test
    fun aQuestionBeforeItsDeadlineAsks() {
        val entry = entry(expires = 201)
        assertEquals(Shown.Asking(entry), entry.shown())
    }

    /** What Bob asked, answered by [by] at [at]. */
    private fun answered(by: String = "@alice", at: Long = 190, read: Boolean? = false) =
        entry(
            from = "@bob",
            state = State.REPLIED,
            read = read,
            reply = Reply(text = "Yes", by = by, at = Instant.ofEpochSecond(at)),
        )

    @Test
    fun anAnswerToWhatBobAskedShows() {
        val entry = answered()
        assertEquals(Shown.Answered(entry, entry.exchange.reply!!), entry.shown())
    }

    @Test
    fun anAnswerFromBeforeTheAppNotifiedOfThemDoesNot() = assertNull(answered(at = 179).shown())

    @Test
    fun anAnswerPostedBeforeStillShows() {
        val entry = answered(at = 179)
        assertEquals(
            Shown.Answered(entry, entry.exchange.reply!!),
            entry.shown(Notified("x")),
        )
    }

    @Test fun aReadAnswerDoesNot() = assertNull(answered(read = true).shown())

    @Test fun anAnswerTheServerSaysIsNoNewsDoesNot() = assertNull(answered(read = null).shown())

    @Test fun bobsOwnAnswerDoesNot() = assertNull(answered(by = "@bob").shown())

    @Test
    fun anAnswerToAVeryLowMessageDoesNot() {
        val entry = answered()
        val message = entry.exchange.message.copy(urgency = Urgency.VERY_LOW)
        assertNull(entry.copy(exchange = entry.exchange.copy(message = message)).shown())
    }

    @Test fun whatBobSentDoesNot() = assertNull(entry(from = "@bob").shown())

    @Test fun whatBobIsNoRecipientOfDoesNot() = assertNull(entry(read = null).shown())

    @Test
    fun aQuestionAnsweredInTheAppDoesNot() =
        assertNull(entry(sending = Sending("Hold", null)).shown())

    @Test
    fun aOneWayNotificationThatArrivedSinceNotifyingBeganAsks() {
        val entry = entry(question = false)
        assertEquals(Shown.Asking(entry), entry.shown())
    }

    @Test
    fun aOneWayNotificationFromBeforeDoesNot() =
        assertNull(entry(question = false, created = 50).shown())

    @Test
    fun aOneWayNotificationPostedBeforeStillAsks() {
        val entry = entry(question = false, created = 50)
        assertEquals(Shown.Asking(entry), entry.shown(Notified("x")))
    }

    @Test
    fun anAnswerFromTheNotificationShowsWhileItIsSent() {
        val entry = entry(sending = Sending("hold", null), read = true)
        assertEquals(Shown.Sent(entry, "Hold"), entry.shown(Notified("x", answer = "Hold")))
    }

    @Test
    fun anAnswerFromTheNotificationThatWasNotUsedSaysSo() {
        val entry = entry(state = State.REPLIED, reply = alices, lost = bobs)
        assertEquals(
            Shown.Lost(entry, bobs, alices),
            entry.shown(Notified("x", answer = "Deploy")),
        )
    }

    @Test
    fun anAnswerFromTheAppThatWasNotUsedSaysSo() {
        val entry = entry(state = State.REPLIED, reply = alices, lost = bobs)
        assertEquals(Shown.Lost(entry, bobs, alices), entry.shown())
    }

    @Test
    fun anAnswerThatWasNotUsedClearsOnceRead() =
        assertNull(
            entry(state = State.REPLIED, reply = alices, read = true, lost = bobs)
                .shown(Notified("x", answer = "Deploy")),
        )

    @Test
    fun anAnswerTheServerTookClears() =
        assertNull(
            entry(state = State.REPLIED, reply = alices.copy(by = "@bob"), read = true)
                .shown(Notified("x", answer = "Hold")),
        )
}

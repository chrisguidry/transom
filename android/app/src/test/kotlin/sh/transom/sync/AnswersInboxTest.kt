package sh.transom.sync

import java.time.Instant
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import sh.transom.exchange.Message
import sh.transom.exchange.Reply
import sh.transom.exchange.State
import sh.transom.inbox.rowText

/** Where an answer to what @bob asked puts its exchange in his inbox. */
class AnswersInboxTest {
    /** What Bob asked at [asked], which @claude answered at [answered]. */
    private fun answered(
        id: String,
        asked: Long,
        answered: Long,
        read: Boolean? = false,
        key: String? = null,
        by: String = "@claude",
        ongoing: Boolean = false,
    ) =
        InboxEntry(
            exchange(id, from = "@bob", to = "@claude", state = State.REPLIED, created = asked)
                .copy(
                    message = Message(body = id, key = key),
                    reply = Reply(text = "**Two** fixes", by = by, at = at(answered)),
                    ongoing = ongoing,
                ),
            read,
            sending = null,
        )

    private fun at(second: Long) = Instant.ofEpochSecond(second)

    private fun told(id: String, created: Long) =
        InboxEntry(exchange(id, question = false, created = created), read = false, sending = null)

    private fun inbox(vararg entries: InboxEntry) = Inbox("bob", entries.toList(), at(1_000))

    private fun ids(listings: List<Listing>) = listings.map { it.ids }

    @Test
    fun anUnreadAnswerSortsByWhenItCame() {
        val inbox = inbox(told("news", 50), answered("asked", asked = 1, answered = 90))
        assertEquals(listOf(listOf("asked"), listOf("news")), ids(inbox.unread))
        assertEquals(at(90), rowText(inbox.unread[0].entry, "bob").at)
    }

    @Test
    fun aReadAnswerSortsByItsMessage() {
        val inbox = inbox(answered("a", 1, 90, read = true), answered("b", 5, 80, read = true))
        assertEquals(listOf(listOf("b"), listOf("a")), ids(inbox.earlier))
    }

    @Test
    fun eachUnreadAnswerIsARowOfItsOwn() {
        val inbox = inbox(answered("a", 1, 90, key = "k"), answered("b", 5, 80, key = "k"))
        assertEquals(listOf(listOf("a"), listOf("b")), ids(inbox.unread))
    }

    @Test
    fun markAllReadMarksAnAnswer() {
        assertEquals(listOf("a"), inbox(answered("a", 1, 90)).markable)
    }

    @Test
    fun theRowIsTitledByWhoAnsweredOverHisMessage() {
        val row = rowText(answered("What changed?", 1, 90), "bob")
        assertEquals(
            listOf("@claude answered: Two fixes", "What changed?", "@claude"),
            listOf(row.title, row.excerpt, row.party),
        )
    }

    @Test
    fun aSituationsRowStaysTheSituations() {
        val row = rowText(answered("Moving", 1, 90, ongoing = true), "bob")
        assertEquals("Moving" to at(1), row.title to row.at)
    }

    @Test fun hisOwnAnswerIsNoNews() = assertNull(answered("a", 1, 90, by = "@bob").answer("bob"))

    @Test
    fun anAnswerFromBeforeTheyWereNewsIsNone() =
        assertNull(answered("a", 1, 90, read = null).answer("bob"))
}

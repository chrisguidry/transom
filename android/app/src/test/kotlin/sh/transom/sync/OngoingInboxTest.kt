package sh.transom.sync

import java.time.Duration
import java.time.Instant
import java.time.ZoneOffset
import org.junit.Assert.assertEquals
import org.junit.Test
import sh.transom.exchange.Exchange
import sh.transom.exchange.Message
import sh.transom.exchange.State
import sh.transom.exchange.Urgency

/** Where @bob's inbox lists the situations that go on, and how its Ongoing section caps them. */
class OngoingInboxTest {
    private val now = Instant.parse("2026-12-07T12:00:00Z")

    /** An ongoing exchange to @bob, last updated [minutes] before [now]. */
    private fun situation(
        id: String,
        minutes: Long = 1,
        summary: String = id,
        key: String? = null,
        state: State = State.OPEN,
        read: Boolean? = false,
        urgency: Urgency = Urgency.NORMAL,
        waiting: Boolean = false,
        started: Instant = now.minus(Duration.ofMinutes(minutes)),
        ending: Boolean = false,
    ) =
        InboxEntry(
            Exchange(
                id = id,
                url = "/exchanges/$id",
                state = state,
                question = waiting,
                from = "@alertmanager",
                to = "@bob",
                created = started,
                message = Message(summary = summary, key = key, urgency = urgency),
                waiting = waiting,
                ongoing = true,
                started = started,
                updated = now.minus(Duration.ofMinutes(minutes)),
            ),
            read,
            null,
            ending = ending,
        )

    private fun inbox(vararg entries: InboxEntry) =
        Inbox("bob", entries.toList(), now, ZoneOffset.UTC)

    private fun ids(rows: List<Ongoing.Row>) = rows.map { it.entry.exchange.id }

    @Test
    fun aSituationThatWaitsOnBobIsWaitingNotOngoing() {
        val inbox = inbox(situation("asks", waiting = true), situation("alert"))
        assertEquals(
            listOf(listOf("asks"), listOf("alert")),
            listOf(inbox.waiting.map { it.exchange.id }, ids(inbox.ongoing.rows)),
        )
    }

    @Test
    fun aSituationThatEndedIsEarlierWhetherReadOrNot() {
        val inbox =
            inbox(
                situation("unread", state = State.ENDED),
                situation("read", minutes = 2, state = State.ENDED, read = true),
                situation("ending", minutes = 3, ending = true),
            )
        assertEquals(
            listOf(emptyList(), emptyList(), listOf("unread", "read", "ending")),
            listOf(
                ids(inbox.ongoing.rows),
                inbox.unread.map { it.entry.exchange.id },
                inbox.earlier.map { it.entry.exchange.id },
            ),
        )
        assertEquals(listOf("unread", "ending"), inbox.markable)
    }

    @Test
    fun ongoingSortsUrgentFirstThenUnreadThenNewest() {
        val inbox =
            inbox(
                situation("newest read", minutes = 1, read = true),
                situation("older unread", minutes = 5),
                situation("oldest urgent", minutes = 9, read = true, urgency = Urgency.URGENT),
            )
        assertEquals(
            listOf("oldest urgent", "older unread", "newest read"),
            ids(inbox.ongoing.rows),
        )
    }

    @Test
    fun pastThreeRowsEveryReadRowIsOneLine() {
        val inbox =
            inbox(
                situation("a", minutes = 1, read = true),
                situation("b", minutes = 2, read = true),
                situation("c", minutes = 3, read = true),
                situation("d", minutes = 4, read = true),
                situation("e", minutes = 5),
            )
        assertEquals(
            listOf("e" to false, "a" to true, "b" to true, "c" to true, "d" to true),
            inbox.ongoing.rows.map { it.entry.exchange.id to it.compact },
        )
    }

    @Test
    fun upToThreeRowsEveryRowIsFull() {
        val inbox =
            inbox(
                *(1..3).map { situation("$it", minutes = it.toLong(), read = true) }.toTypedArray(),
            )
        assertEquals(listOf(false, false, false), inbox.ongoing.rows.map { it.compact })
    }

    @Test
    fun pastFiveRowsRowsWithOneTitleMergeAndTheRestWaitBehindShowMore() {
        val crashing =
            (1..4).map {
                situation("crash $it", minutes = it.toLong(), summary = "KubePodCrashLooping")
            }
        val others = (5..9).map { situation("other $it", minutes = it.toLong()) }
        val ongoing = inbox(*(crashing + others).toTypedArray()).ongoing
        assertEquals(9, ongoing.entries.size)
        assertEquals(
            listOf(4, 1, 1, 1, 1, 1),
            ongoing.rows.map { it.members.size },
        )
        assertEquals(
            listOf("crash 1", "other 5", "other 6", "other 7", "other 8"),
            ids(ongoing.shown),
        )
        assertEquals(listOf("other 9"), ids(ongoing.more))
        assertEquals(true, ongoing.rows.first().merged)
    }

    @Test
    fun ongoingMarksOnlyItsOwnUnreadRowsRead() {
        val inbox = inbox(situation("unread"), situation("read", read = true))
        assertEquals(listOf("unread"), inbox.ongoing.markable)
    }

    @Test
    fun theEpisodesOfOneKeyTodayAreCounted() {
        val yesterday = Instant.parse("2026-12-06T23:00:00Z")
        val inbox =
            inbox(
                situation("now", key = "disk"),
                situation("before", minutes = 30, key = "disk", state = State.ENDED),
                situation("yesterday", key = "disk", state = State.ENDED, started = yesterday),
                situation("other key", key = "cpu"),
                situation("no key"),
            )
        val counts =
            listOf("now", "other key", "no key").map { id ->
                inbox.today(inbox.entries.single { it.exchange.id == id })
            }
        assertEquals(listOf(2, 1, 1), counts)
    }

    @Test
    fun theEarlierCutoffAndOrderUseTheLatestRevision() {
        val week = 7L * 24 * 60
        val inbox =
            inbox(
                situation(
                    "ended now",
                    minutes = 1,
                    state = State.ENDED,
                    started = now.minusSeconds(week * 120),
                ),
                situation("ended long ago", minutes = week + 1, state = State.ENDED),
            )
        assertEquals(
            listOf(listOf("ended now"), listOf("ended long ago")),
            listOf(
                inbox.earlier.map { it.entry.exchange.id },
                inbox.older.map { it.entry.exchange.id },
            ),
        )
    }
}

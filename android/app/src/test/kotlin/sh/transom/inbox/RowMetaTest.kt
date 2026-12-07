package sh.transom.inbox

import java.time.Duration
import java.time.Instant
import java.time.ZoneOffset
import org.junit.Assert.assertEquals
import org.junit.Test
import sh.transom.exchange.Disposition
import sh.transom.exchange.Exchange
import sh.transom.exchange.Message
import sh.transom.exchange.State
import sh.transom.exchange.Urgency
import sh.transom.sync.Inbox
import sh.transom.sync.InboxEntry
import sh.transom.sync.Listing

/** What a row of @bob's inbox says under its title for a situation, going on or over. */
class RowMetaTest {
    private val now = Instant.parse("2026-12-07T12:00:00Z")

    private fun situation(
        id: String,
        minutes: Long = 40,
        key: String? = "disk",
        state: State = State.OPEN,
        ongoing: Boolean = true,
        urgency: Urgency = Urgency.NORMAL,
        alerted: Int = 1,
        until: Instant? = null,
        started: Instant = now.minus(Duration.ofMinutes(minutes)),
    ) =
        InboxEntry(
            Exchange(
                id = id,
                url = "/exchanges/$id",
                state = state,
                question = false,
                from = "@alertmanager",
                to = "@bob",
                created = started,
                message =
                    Message(
                        summary = "Disk hot",
                        key = key,
                        urgency = urgency,
                        disposition = Disposition.RESOLVED,
                    ),
                ongoing = ongoing,
                started = started,
                updated = now,
                until = until,
                ended = if (state == State.ENDED) now else null,
                endedBy = if (state == State.ENDED) "sender" else null,
                alerted = alerted,
                alertedAt = now.minus(Duration.ofMinutes(2)),
            ),
            read = false,
            sending = null,
        )

    private fun meta(vararg entries: InboxEntry, row: (Inbox) -> Listing): String {
        val inbox = Inbox("bob", entries.toList(), now, ZoneOffset.UTC)
        return row(inbox).meta("bob", inbox, twentyFourHours = true)
    }

    @Test
    fun aSituationGoingOnSaysHowLong() {
        assertEquals(
            "@alertmanager · for 40m",
            meta(situation("disk")) { Listing(listOf(it.ongoing.rows[0].entry)) },
        )
    }

    @Test
    fun aSituationThatRoseToUrgentSaysWhen() {
        assertEquals(
            "@alertmanager · until 15:00 · rose to urgent 2m ago",
            meta(
                situation(
                    "disk",
                    urgency = Urgency.URGENT,
                    alerted = 2,
                    until = Instant.parse("2026-12-07T15:00:00Z"),
                ),
            ) {
                Listing(listOf(it.ongoing.rows[0].entry))
            },
        )
    }

    @Test
    fun theOpenEpisodeSaysWhichOfTheDaysItIs() {
        assertEquals(
            "@alertmanager · for 1m · 3rd time today",
            meta(
                situation("now", minutes = 1),
                situation("before", minutes = 30, state = State.ENDED),
                situation("first", minutes = 90, state = State.ENDED),
            ) {
                Listing(listOf(it.ongoing.rows[0].entry))
            },
        )
    }

    @Test
    fun endedEpisodesOfOneKeyCountToday() {
        assertEquals(
            "@alertmanager · Resolved after 30m · 2 times today",
            meta(
                situation("before", minutes = 30, state = State.ENDED),
                situation("first", minutes = 90, state = State.ENDED),
            ) {
                it.earlier.single()
            },
        )
    }

    @Test
    fun episodesFromOtherDaysAreCountedInAll() {
        val days = (1..3).map { Instant.parse("2026-12-0${it}T09:00:00Z") }
        assertEquals(
            "@alertmanager · Resolved after 6d",
            meta(
                *days
                    .mapIndexed { index, day ->
                        situation("day $index", state = State.ENDED, started = day)
                    }
                    .toTypedArray(),
            ) {
                it.earlier.single()
            },
        )
    }

    @Test
    fun repeatsOfANotificationWithOneKeyAreCountedInAll() {
        val repeats =
            (1..2).map {
                situation("repeat $it", ongoing = false, state = State.OPEN).let { entry ->
                    entry.copy(read = true)
                }
            }
        assertEquals(
            "@alertmanager · 2 times",
            meta(*repeats.toTypedArray()) { it.earlier.single() },
        )
    }
}

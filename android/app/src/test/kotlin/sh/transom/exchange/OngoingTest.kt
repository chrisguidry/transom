package sh.transom.exchange

import java.time.Duration
import java.time.Instant
import java.time.ZoneOffset
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** How the app says what an ongoing exchange is doing, and how it ended, as the web says it. */
class OngoingTest {
    private val now = Instant.parse("2026-12-07T12:00:00Z")

    /** An ongoing exchange that started [minutes] before [now]. */
    private fun situation(
        minutes: Long = 40,
        state: State = State.OPEN,
        disposition: Disposition = Disposition.PROBLEM,
        urgency: Urgency = Urgency.NORMAL,
        until: Instant? = null,
        ended: Instant? = null,
        endedBy: String? = null,
        alerted: Int = 1,
        alertedAt: Instant = now,
    ) =
        Exchange(
            id = "disk",
            url = "/exchanges/disk",
            state = state,
            question = false,
            from = "@alertmanager",
            to = "@chris",
            created = now.minus(Duration.ofMinutes(minutes)),
            message = Message(summary = "Disk hot", disposition = disposition, urgency = urgency),
            ongoing = true,
            started = now.minus(Duration.ofMinutes(minutes)),
            until = until,
            ended = ended,
            endedBy = endedBy,
            alerted = alerted,
            alertedAt = alertedAt,
        )

    @Test
    fun aDurationIsSaidInItsLargestWholeUnit() {
        assertEquals(
            listOf("1m", "1m", "59m", "1h", "23h", "1d", "7d"),
            listOf(0L, 1, 59, 60, 23 * 60 + 59, 24 * 60, 7 * 24 * 60).map {
                lasted(Duration.ofMinutes(it))
            },
        )
    }

    @Test
    fun anOpenEndedSituationSaysHowLongItHasGoneOn() {
        assertEquals("for 40m", situation().lasting(now, true, ZoneOffset.UTC))
    }

    @Test
    fun aSituationWithAKnownEndSaysWhen() {
        val until = Instant.parse("2026-12-07T15:00:00Z")
        assertEquals(
            listOf("until 15:00", "until 3:00 PM"),
            listOf(true, false).map { situation(until = until).lasting(now, it, ZoneOffset.UTC) },
        )
    }

    @Test
    fun aKnownEndOnAnotherDayNamesTheDay() {
        assertEquals(
            listOf("until Wed 9:00", "until Dec 20, 9:00"),
            listOf("2026-12-09T09:00:00Z", "2026-12-20T09:00:00Z").map {
                situation(until = Instant.parse(it)).lasting(now, true, ZoneOffset.UTC)
            },
        )
    }

    @Test
    fun onlyASituationGoingOnSaysHowLong() {
        val ended = situation(state = State.ENDED, ended = now, endedBy = "sender")
        assertNull(ended.lasting(now, true, ZoneOffset.UTC))
    }

    @Test
    fun anUpdateThatSoundedAndIsUrgentRoseToUrgent() {
        val rose =
            situation(
                urgency = Urgency.URGENT,
                alerted = 3,
                alertedAt = now.minus(Duration.ofMinutes(2)),
            )
        assertTrue(rose.roseToUrgent)
        assertEquals("rose to urgent 2m ago", rose.rose(now))
    }

    @Test
    fun aSituationThatStartedUrgentDidNotRise() {
        val urgent = situation(urgency = Urgency.URGENT)
        assertFalse(urgent.roseToUrgent)
        assertNull(urgent.rose(now))
    }

    @Test
    fun aProblemThatWasEndedIsResolved() {
        val ended =
            situation(
                minutes = 22,
                state = State.ENDED,
                disposition = Disposition.RESOLVED,
                ended = now,
                endedBy = "@chris",
            )
        assertEquals("Resolved after 22m", ended.howItEnded)
        assertFalse(ended.unreported)
    }

    @Test
    fun aProblemWhoseLeaseRanOutHadNoEndReported() {
        val lapsed =
            situation(
                minutes = 7 * 24 * 60,
                state = State.ENDED,
                ended = now,
                endedBy = "deadline",
            )
        assertEquals("No end reported in 7d", lapsed.howItEnded)
        assertTrue(lapsed.unreported)
    }

    @Test
    fun aSituationWithAKnownEndSaysHowEarlyItEnded() {
        val early =
            situation(
                minutes = 30,
                state = State.ENDED,
                disposition = Disposition.INFORMATIONAL,
                until = now.plus(Duration.ofMinutes(18)),
                ended = now,
                endedBy = "sender",
            )
        assertEquals("Ended 18m early", early.howItEnded)
    }

    @Test
    fun anySituationElseSaysHowLongItLasted() {
        val planned =
            situation(
                minutes = 47,
                state = State.ENDED,
                disposition = Disposition.INFORMATIONAL,
                until = now,
                ended = now,
                endedBy = "deadline",
            )
        assertEquals("Ended after 47m", planned.howItEnded)
    }

    @Test
    fun aSituationThatHasNotEndedSaysNothingOfAnEnd() {
        assertNull(situation().howItEnded)
    }

    @Test
    fun countsAreOrdinals() {
        assertEquals(
            listOf("1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "22nd", "23rd"),
            listOf(1, 2, 3, 4, 11, 12, 13, 21, 22, 23).map(::ordinal),
        )
    }
}

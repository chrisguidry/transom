package sh.transom.exchange

import java.time.Duration
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.temporal.ChronoUnit
import java.util.Locale

/**
 * How long [duration] is, as a row says it: `22m`, `3h`, or `7d`, in its largest whole unit, and
 * never less than `1m`.
 */
fun lasted(duration: Duration): String {
    val minutes = duration.toMinutes().coerceAtLeast(1)
    return when {
        minutes < 60 -> "${minutes}m"
        minutes < 24 * 60 -> "${minutes / 60}h"
        else -> "${minutes / (24 * 60)}d"
    }
}

/** Whether [this] is an ongoing exchange that is still going on. */
val Exchange.isGoingOn: Boolean
    get() = ongoing && state == State.OPEN

/**
 * Whether [this] ongoing exchange became urgent after it started: only an update that raised its
 * urgency makes a sound after the start, so a later revision that sounded and is urgent rose to it.
 */
val Exchange.roseToUrgent: Boolean
    get() = ongoing && message.urgency == Urgency.URGENT && alerted > 1

/**
 * Whether [this] problem ended because its lease ran out, with no end from anyone. It keeps its
 * problem badge, and its row says so in the fire color, since nothing says the problem went away.
 */
val Exchange.unreported: Boolean
    get() = state == State.ENDED && endedBy == DEADLINE && disposition == Disposition.PROBLEM

/**
 * How long [this] open ongoing exchange has gone on at [now], `for 40m`, or, when its sender gave
 * the time it ends, `until 15:00`, in [zone] and on a 24-hour clock when [twentyFourHours]. An end
 * on a later day names the day too. Any other exchange says nothing.
 */
fun Exchange.lasting(now: Instant, twentyFourHours: Boolean, zone: ZoneId): String? {
    if (!isGoingOn) return null
    val end = until ?: return "for ${lasted(Duration.between(started, now))}"
    val time = if (twentyFourHours) "H:mm" else "h:mm a"
    val then = end.atZone(zone)
    val days = ChronoUnit.DAYS.between(now.atZone(zone).toLocalDate(), then.toLocalDate())
    val pattern =
        when {
            days == 0L -> time
            days < 7 -> "EEE $time"
            else -> "MMM d, $time"
        }
    return "until " + DateTimeFormatter.ofPattern(pattern, Locale.getDefault()).format(then)
}

/** `rose to urgent 2m ago`, at [now], for an ongoing exchange that rose to urgent. */
fun Exchange.rose(now: Instant): String? =
    if (roseToUrgent && isGoingOn) "rose to urgent ${lasted(Duration.between(alertedAt, now))} ago"
    else null

/**
 * How [this] ongoing exchange ended, in words, or `null` while it has not:
 * - `No end reported in 7d`, for a problem whose lease ran out, from its start to its end.
 * - `Resolved after 22m`, for one that ended resolved, as a problem its sender or a recipient ended
 *   does.
 * - `Ended 18m early`, for one that ended before the end its sender planned.
 * - `Ended after 47m` for any other.
 */
val Exchange.howItEnded: String?
    get() {
        val end = ended ?: return null
        val after = lasted(Duration.between(started, end))
        val planned = until
        return when {
            unreported -> "No end reported in $after"
            disposition == Disposition.RESOLVED -> "Resolved after $after"
            planned != null && end.isBefore(planned) ->
                "Ended ${lasted(Duration.between(end, planned))} early"
            else -> "Ended after $after"
        }
    }

/** [this] count as an English ordinal: `1st`, `2nd`, `3rd`, `4th`, `11th`, `22nd`. */
fun ordinal(count: Int): String {
    val suffix =
        when {
            count % 100 in 11..13 -> "th"
            count % 10 == 1 -> "st"
            count % 10 == 2 -> "nd"
            count % 10 == 3 -> "rd"
            else -> "th"
        }
    return "$count$suffix"
}

/** Who ended an exchange whose lease ran out, as the server names it in `ended_by`. */
private const val DEADLINE = "deadline"

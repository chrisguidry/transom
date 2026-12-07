package sh.transom.sync

import sh.transom.exchange.Urgency
import sh.transom.exchange.title

/**
 * The inbox's Ongoing section: the situations still going on that do not wait on this person,
 * [entries], urgent first, then unread, then by the time of their latest revision, newest first.
 *
 * The section has a cap, so a storm of alerts cannot push Unread off the screen. Past [MOST_ROWS]
 * rows, the rows that share a title merge into one [Row] that holds them all, placed where its
 * first member sorts. Once the section has more than [FULL_ROWS] rows, every read row is drawn on
 * one line. The section shows its first [MOST_ROWS] rows, [shown], and offers the rest, [more],
 * behind "Show N more ongoing".
 */
class Ongoing(val entries: List<InboxEntry>) {
    private val sorted =
        entries.sortedWith(
            compareByDescending<InboxEntry> { it.exchange.message.urgency == Urgency.URGENT }
                .thenByDescending { it.read == false }
                .thenByDescending { it.exchange.updated },
        )

    /** Each row of the section, in order, before the cap hides any. */
    val rows: List<Row> =
        if (sorted.size <= MOST_ROWS) {
                sorted.map { listOf(it) }
            } else {
                sorted.groupBy { it.exchange.message.title }.values.toList()
            }
            .let { groups -> groups.map { Row(it, long = groups.size > FULL_ROWS) } }

    val shown: List<Row>
        get() = rows.take(MOST_ROWS)

    val more: List<Row>
        get() = rows.drop(MOST_ROWS)

    /**
     * What the section's own Mark all read marks: each of its exchanges this person has not read.
     */
    val markable: List<String> = entries.filter { it.read == false }.map { it.exchange.id }

    /**
     * One row of the section: one exchange, or, in a long section, every exchange with one title.
     * [long] says the section has more than [FULL_ROWS] rows, and then [compact] says the row is
     * read and drawn on one line.
     */
    data class Row(val members: List<InboxEntry>, val long: Boolean) {
        val entry: InboxEntry
            get() = members.first()

        /**
         * Whether the row stands for more than one exchange, such as `KubePodCrashLooping × 22`.
         */
        val merged: Boolean
            get() = members.size > 1

        val compact: Boolean
            get() = long && members.none { it.read == false }
    }

    companion object {
        /** How many rows the section has at most before its read rows shrink to one line. */
        const val FULL_ROWS = 3

        /** How many rows the section shows before "Show N more ongoing". */
        const val MOST_ROWS = 5
    }
}

package sh.transom.inbox

import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.v2.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import java.io.File
import java.time.Duration
import java.time.Instant
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import sh.transom.exchange.Choice
import sh.transom.exchange.Exchange
import sh.transom.exchange.Message
import sh.transom.exchange.State
import sh.transom.exchange.Urgency
import sh.transom.pictures.Pictures
import sh.transom.signin.app
import sh.transom.sync.Client
import sh.transom.sync.Inbox
import sh.transom.sync.InboxEntry
import sh.transom.testserver.NOWHERE
import sh.transom.theme.TransomTheme

/** @bob's Ongoing section, drawn from a copy made here, with what each tap asks for. */
@RunWith(RobolectricTestRunner::class)
class OngoingSectionTest {
    @get:Rule val compose = createComposeRule()

    private val now = Instant.parse("2026-12-07T12:00:00Z")
    private val asked = mutableListOf<String>()

    private val actions =
        InboxActions(
            onOpen = { asked += "open $it" },
            onRead = { asked += "read $it" },
            onUnread = { asked += "unread $it" },
            onAnswer = { id, key -> asked += "answer $id $key" },
        )

    private fun situation(
        id: String,
        minutes: Long = 1,
        summary: String = id,
        read: Boolean = false,
        choices: List<Choice> = emptyList(),
        urgency: Urgency = Urgency.NORMAL,
        alerted: Int = 1,
    ) =
        InboxEntry(
            Exchange(
                id = id,
                url = "/exchanges/$id",
                state = State.OPEN,
                question = choices.isNotEmpty(),
                from = "@alertmanager",
                to = "@bob",
                created = now.minus(Duration.ofMinutes(minutes)),
                message = Message(summary = summary, choices = choices, urgency = urgency),
                waiting = false,
                ongoing = true,
                alerted = alerted,
            ),
            read,
            null,
        )

    private fun show(vararg entries: InboxEntry) {
        val pictures = Pictures(Client(NOWHERE, "token"), File(app.cacheDir, "pictures"))
        compose.setContent {
            TransomTheme {
                InboxScreen("bob", Inbox("bob", entries.toList(), now), pictures, actions)
            }
        }
    }

    private fun scrollTo(text: String) {
        compose.onNode(hasScrollAction()).performScrollToNode(hasText(text, substring = true))
    }

    @Test
    fun theSectionSaysHowManyAreGoingOnAndThatBobIsCaughtUp() {
        show(situation("Disk hot", read = true), situation("Maintenance", read = true))
        compose.onNode(hasContentDescription("Ongoing, 2")).assertExists()
        compose.onNodeWithText("You're all caught up. 2 things are still going on.").assertExists()
    }

    @Test
    fun bobIsNotCaughtUpWhileASituationIsUnread() {
        show(situation("Disk hot"))
        compose.onNodeWithText("You're all caught up", substring = true).assertDoesNotExist()
    }

    @Test
    fun oneThingIsStillGoingOn() {
        show(situation("Disk hot", read = true))
        compose.onNodeWithText("You're all caught up. 1 thing is still going on.").assertExists()
    }

    @Test
    fun aRowOffersItsChoicesEvenOnceRead() {
        show(
            situation(
                "Disk hot",
                read = true,
                choices = listOf(Choice("Silence 1h", id = "silence")),
            ),
        )
        compose.onNodeWithText("Silence 1h").performClick()
        assertEquals(listOf("answer Disk hot silence"), asked)
    }

    @Test
    fun aSituationThatRoseToUrgentIsTagged() {
        show(situation("Disk hot", urgency = Urgency.URGENT, alerted = 2))
        compose.onNodeWithText("URGENT").assertExists()
    }

    @Test
    fun theSectionMarksItsOwnRowsRead() {
        show(situation("Disk hot"), situation("Maintenance", read = true))
        compose.onNodeWithText("Mark all read").performClick()
        assertEquals(listOf("read [Disk hot]"), asked)
    }

    @Test
    fun pastThreeRowsEveryReadRowIsOneLineThatOpens() {
        show(
            *(1..4)
                .map { situation("Read $it", minutes = it.toLong(), read = true) }
                .toTypedArray(),
        )
        // Each row has only its title and its time, and no line of who sent it.
        assertEquals(
            0,
            compose
                .onAllNodesWithText("@alertmanager", substring = true)
                .fetchSemanticsNodes()
                .size,
        )
        scrollTo("Read 4")
        compose.onNodeWithText("Read 4").performClick()
        assertEquals(listOf("open Read 4"), asked)
    }

    @Test
    fun rowsPastTheFifthWaitBehindShowMore() {
        show(*(1..6).map { situation("Alert $it", minutes = it.toLong()) }.toTypedArray())
        scrollTo("Show 1 more ongoing")
        assertTrue(compose.onAllNodesWithText("Alert 6").fetchSemanticsNodes().isEmpty())
        compose.onNodeWithText("Show 1 more ongoing").performClick()
        scrollTo("Alert 6")
        compose.onNodeWithText("Alert 6").assertExists()
    }

    @Test
    fun rowsWithOneTitleMergeAndOpenToTheirMembers() {
        val crashing =
            (1..3).map {
                situation("crash $it", minutes = it.toLong(), summary = "KubePodCrashLooping")
            }
        val others = (4..6).map { situation("Alert $it", minutes = it.toLong()) }
        show(*(crashing + others).toTypedArray())
        compose.onNodeWithText("KubePodCrashLooping × 3").performClick()
        compose.waitForIdle()
        assertEquals(
            3,
            compose.onAllNodesWithText("KubePodCrashLooping").fetchSemanticsNodes().size,
        )
    }
}

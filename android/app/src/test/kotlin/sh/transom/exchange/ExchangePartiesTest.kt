package sh.transom.exchange

import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isHeading
import androidx.compose.ui.test.junit4.v2.createEmptyComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.GraphicsMode
import sh.transom.LaunchedApp
import sh.transom.signin.awaitMain
import sh.transom.signin.awaitText
import sh.transom.testserver.TestServer
import sh.transom.testserver.accept
import sh.transom.testserver.call
import sh.transom.testserver.group
import sh.transom.testserver.portray
import sh.transom.testserver.send

/** Who an exchange is between, and its links, by the names their owners gave them. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ExchangePartiesTest {
    @get:Rule val compose = createEmptyComposeRule()
    @get:Rule val server = TestServer()
    @get:Rule val launched = LaunchedApp()

    private lateinit var alice: String
    private lateinit var bob: String

    @Before
    fun people() {
        alice = server.tokenFor("alice")
        bob = server.tokenFor("bob")
        server.accept("bob", bob, alice)
        server.portray(alice, "alice", "Alertmanager", png(8, 8))
    }

    private fun opened(summary: String) {
        launched.signedIn(server, "bob")
        compose.awaitText(summary)
        compose.onNodeWithText(summary).performClick()
        compose.awaitMain {
            compose.onAllNodes(hasText(summary) and isHeading()).fetchSemanticsNodes().isNotEmpty()
        }
    }

    @Test
    fun namesTheSenderByItsDisplayNameBesideItsHandle() {
        server.send(alice, "bob", """{"summary": "Postgres is down"}""")
        opened("Postgres is down")
        compose.onNodeWithText("Alertmanager (@alice) to @bob", substring = true).assertExists()
    }

    @Test
    fun listsALinkByItsTitle() {
        server.send(
            alice,
            "bob",
            """{"summary": "CI failed",
                "link": [{"href": "https://ci.example.com/run/7", "title": "View run"}]}""",
        )
        opened("CI failed")
        compose.onNodeWithText("View run").assertExists()
    }

    @Test
    fun namesTheReplierByItsDisplayName() {
        server.portray(bob, "bob", "Bob Ross", png(8, 8))
        val id = server.send(alice, "bob", """{"summary": "Restart?", "choices": ["Yes"]}""")
        server.call("PUT", "/exchanges/$id/reply", bob, """{"choice": "Yes"}""")
        opened("Restart?")
        compose.awaitText("Bob Ross replied", substring = true)
    }

    /** Bob asks [to] a question that Alice answers with [text], and opens it. */
    private fun answered(to: String, text: String) {
        val id = server.send(bob, to, """{"summary": "What changed?", "prompt": ""}""")
        server.call("PUT", "/exchanges/$id/reply", alice, """{"text": "$text"}""")
        launched.signedIn(server, "bob")
        compose.awaitText("Alertmanager answered:", substring = true)
        compose.onNodeWithText("Alertmanager answered:", substring = true).performClick()
        compose.awaitText("Alertmanager replied", substring = true)
    }

    /** How many links the line that says whom the exchange went to has. */
    private fun recipientLinks(): Int =
        compose
            .onNodeWithText("@bob to ", substring = true)
            .fetchSemanticsNode()
            .config[SemanticsProperties.Text]
            .sumOf { it.getLinkAnnotations(0, it.length).size }

    @Test
    fun anAnsweredMessageToOnePersonNamesNoGroup() {
        answered("alice", "Two fixes")
        assertEquals(0, recipientLinks())
    }

    @Test
    fun anAnsweredMessageToAGroupOpensTheGroup() {
        server.group("team", bob, "alice" to alice)
        answered("team", "Two fixes")
        assertEquals(1, recipientLinks())
    }

    @Test
    fun aReplyIsShownAsMarkdownWithItsLineBreaks() {
        answered("alice", "Two **fixes**\\nand *no* releases")
        compose.onNodeWithText("Two fixes\nand no releases").assertExists()
    }
}

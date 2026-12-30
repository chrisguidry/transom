package sh.transom.writing

import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.ComposeTestRule

/** Whom a new message is to. */
val ComposeTestRule.to: SemanticsNodeInteraction
    get() = onNode(hasContentDescription("To") and hasSetTextAction())

/** What a new message says. */
val ComposeTestRule.message: SemanticsNodeInteraction
    get() = onNode(hasContentDescription("Message") and hasSetTextAction())

/** What a message's screen says until the server has it. */
const val NOT_YET = "Not sent yet. Your message is sent when the server can be reached."

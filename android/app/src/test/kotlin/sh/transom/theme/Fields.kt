package sh.transom.theme

import android.content.ClipData
import android.content.ClipboardManager
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import sh.transom.signin.app

/** Pastes [text] into the field from the phone's clipboard. */
fun SemanticsNodeInteraction.paste(text: String) {
    app.getSystemService(ClipboardManager::class.java)
        .setPrimaryClip(ClipData.newPlainText("", text))
    performClick()
    performSemanticsAction(SemanticsActions.PasteText)
}

/** What the person has typed in the field, without its placeholder. */
fun SemanticsNodeInteraction.typed(): String =
    fetchSemanticsNode().config[SemanticsProperties.EditableText].text

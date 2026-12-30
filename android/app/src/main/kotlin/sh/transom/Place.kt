package sh.transom

import java.io.Serializable

/**
 * A screen of the signed-in app, other than the inbox, which is home. The app's places are a list,
 * the last on screen and the system's back gesture going to the one before, with the inbox under
 * them all.
 *
 * Each is [Serializable], so the list is saved with the activity, as when the phone turns, with no
 * routes to write and read back.
 */
sealed interface Place : Serializable {
    /** The exchange [id]. */
    data class Exchange(val id: String) : Place

    /**
     * A new message, which begins as [to], a name without its `@`, [text], and whether it [asks],
     * and holds what the person has written since in its saved state. [instead] is the key of the
     * refused message it changes, if it does.
     */
    data class NewMessage(
        val to: String = "",
        val text: String = "",
        val asks: Boolean = true,
        val instead: String? = null,
    ) : Place {
        /** Whether what it begins as says [text] to [to], asking or not as [asks] says. */
        fun says(to: String, text: String, asks: Boolean): Boolean =
            this == copy(to = to, text = text, asks = asks)
    }

    /** The message written on this phone with [key], until the server has it. */
    data class Unsent(val key: String) : Place

    /** The members of [group], a name without its `@`. */
    data class Members(val group: String) : Place

    data object Settings : Place

    /** This identity's devices, from Settings. */
    data object Devices : Place

    /** The licenses of the libraries the app is built with, from Settings. */
    data object Licenses : Place
}

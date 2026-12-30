package sh.transom.writing

import androidx.room.Dao
import androidx.room.Entity
import androidx.room.Insert
import androidx.room.PrimaryKey
import androidx.room.Query
import androidx.room.Transaction
import kotlinx.coroutines.flow.Flow
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import sh.transom.Asked
import sh.transom.ask
import sh.transom.sync.Client
import sh.transom.sync.Store

/**
 * Someone a message from this person reaches without being held: an individual or a group by its
 * [name], without the `@`, with its display name and the URL of its picture when it has them.
 * [place] is where the server listed it, whom this person wrote to last first.
 */
@Entity(tableName = "contacts")
internal data class Contact(
    @PrimaryKey val name: String,
    val displayName: String?,
    val picture: String?,
    val place: Int = 0,
) {
    /** What the person is shown: the display name, or the handle of one that has none. */
    val shown: String
        get() = displayName ?: "@$name"

    /** Whether what the person [typed] could be the start of a choice of this one. */
    fun matches(typed: String): Boolean =
        name.contains(typed, ignoreCase = true) || shown.contains(typed, ignoreCase = true)
}

@Dao
internal abstract class ContactDao {
    @Query("SELECT * FROM contacts ORDER BY place") abstract fun all(): Flow<List<Contact>>

    @Insert abstract suspend fun add(contacts: List<Contact>)

    @Query("DELETE FROM contacts") abstract suspend fun clear()

    /** Makes the phone's contacts the ones the server [listed]. */
    @Transaction
    open suspend fun replace(listed: List<Contact>) {
        clear()
        add(listed)
    }
}

/**
 * Whom [name] can write to, as the server last said with [client], kept on the phone so a message
 * can be written offline.
 */
internal class Contacts(
    private val client: Client,
    store: Store,
    private val name: String,
) {
    private val kept = store.database.contacts()

    val all: Flow<List<Contact>> = kept.all()

    /**
     * Asks the server for the contacts and keeps them, and returns whether it said. When it cannot
     * be reached, or predates contacts, the phone keeps the ones it has.
     */
    suspend fun refresh(): Boolean {
        val listed = (ask { client.contacts(name) } as? Asked.Answered)?.value ?: return false
        kept.replace(listed)
        return true
    }
}

/** Whom [name], this person, can write to, in the server's order. */
internal suspend fun Client.contacts(name: String): List<Contact> =
    receive<Listed>(request(url("@$name", "contacts"))).contacts.mapIndexed { place, it ->
        Contact(it.name, it.displayName, it.picture, place)
    }

@Serializable private class Listed(val contacts: List<Described>)

@Serializable
private class Described(
    val name: String,
    @SerialName("display_name") val displayName: String? = null,
    val picture: String? = null,
)

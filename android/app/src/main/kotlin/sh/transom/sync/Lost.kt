package sh.transom.sync

import androidx.room.ColumnInfo
import androidx.room.Dao
import androidx.room.Entity
import androidx.room.PrimaryKey
import androidx.room.Query
import androidx.room.Upsert

/**
 * A reply this phone sent that the server did not use, because someone else's came first, or, when
 * [changed], because its sender updated the ongoing exchange before the reply reached the server:
 * what it said, kept until the person has seen that it was not used. Each exchange has one at most.
 */
@Entity(tableName = "lost_replies")
internal data class LostReply(
    @PrimaryKey val exchange: String,
    val choice: String?,
    val text: String?,
    @ColumnInfo(defaultValue = "0") val changed: Boolean = false,
)

@Dao
internal interface LostDao {
    @Upsert suspend fun put(reply: LostReply)

    @Query("DELETE FROM lost_replies WHERE exchange IN (:exchanges)")
    suspend fun forget(exchanges: List<String>)

    @Query("DELETE FROM lost_replies") suspend fun clear()
}

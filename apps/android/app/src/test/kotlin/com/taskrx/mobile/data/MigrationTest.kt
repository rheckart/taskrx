package com.taskrx.mobile.data

import android.content.Context
import androidx.room.Room
import androidx.sqlite.db.SupportSQLiteDatabase
import androidx.test.core.app.ApplicationProvider
import com.taskrx.core.domain.OccurrenceOverride
import com.taskrx.core.domain.PauseWindow
import com.taskrx.core.domain.Priority
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.SourceKind
import com.taskrx.core.domain.noneTimes
import com.taskrx.mobile.USER
import com.taskrx.mobile.data.db.NoticeEntity
import com.taskrx.mobile.data.db.ReminderEntity
import com.taskrx.mobile.data.db.SyncQueueEntity
import com.taskrx.mobile.data.db.SyncStatus
import com.taskrx.mobile.data.db.TaskRxDatabase
import com.taskrx.mobile.data.db.WatchedSourceEntity
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlinx.coroutines.runBlocking
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private fun SupportSQLiteDatabase.dropColumn(column: String, version: Int) {
    fun sqlOf(type: String, name: String) =
        query("SELECT sql FROM sqlite_master WHERE type = '$type' AND name = '$name'").use { it.moveToFirst(); it.getString(0) }
    val indices =
        query("SELECT sql FROM sqlite_master WHERE type = 'index' AND tbl_name = 'reminders' AND sql IS NOT NULL")
            .use { cursor -> generateSequence { if (cursor.moveToNext()) cursor.getString(0) else null }.toList() }
    val created = sqlOf("table", "reminders")
    val older =
        created
            .replace(Regex(""",\s*[`"]$column[`"][^,)]*"""), "")
            .replace(Regex("""(?i)^CREATE TABLE\s+[`"]?reminders[`"]?"""), "CREATE TABLE reminders_older")
    check(older != created) { "could not take $column out of: $created" }
    check(Regex("""[`"]$column[`"]""").find(older) == null) { "could not take $column out of: $older" }
    val columns =
        query("PRAGMA table_info(reminders)")
            .use { cursor -> generateSequence { if (cursor.moveToNext()) cursor.getString(1) else null }.toList() }
            .filter { it != column }
            .joinToString(", ") { "`$it`" }

    execSQL("PRAGMA foreign_keys = OFF")
    execSQL(older)
    execSQL("INSERT INTO reminders_older ($columns) SELECT $columns FROM reminders")
    execSQL("DROP TABLE reminders")
    execSQL("ALTER TABLE reminders_older RENAME TO reminders")
    indices.forEach { execSQL(it) }
    execSQL("PRAGMA foreign_keys = ON")
    this.version = version
}

private fun legacyReminderRow(
    id: String,
    kind: ReminderKind,
    name: String,
    pauses: List<PauseWindow> = emptyList(),
    overrides: List<OccurrenceOverride> = emptyList(),
): ReminderEntity =
    ReminderEntity(
        id = id,
        userId = USER,
        convexId = null,
        kind = kind.wire,
        name = name,
        rxcui = null,
        dosage = null,
        instructions = null,
        schedule = Codecs.scheduleToColumn(noneTimes()),
        priority = Priority.Normal.wire,
        tags = Codecs.stringsToColumn(emptyList()),
        pillsRemaining = null,
        pillsPerDose = null,
        refillReminderDays = null,
        caregiverIds = Codecs.stringsToColumn(emptyList()),
        active = true,
        createdAt = 1_000L,
        updatedAt = 1_000L,
        syncStatus = SyncStatus.PENDING,
        pauses = Codecs.pausesToColumn(pauses),
        overrides = Codecs.overridesToColumn(overrides),
        noticeRules = Codecs.noticeRulesToColumn(emptyList()),
    )

/**
 * Legacy Room v1 -> v2 -> v3 -> v4 schema upgrade tests kept intact because [RoomToEventStoreMigrator]
 * opens historical `taskrx.db` files through Room before importing them into [EventStore].
 */
@RunWith(RobolectricTestRunner::class)
class MigrationTest {
    private val context: Context = ApplicationProvider.getApplicationContext()

    private fun open(name: String) =
        Room.databaseBuilder(context, TaskRxDatabase::class.java, name)
            .allowMainThreadQueries()
            .addMigrations(TaskRxDatabase.MIGRATION_1_2, TaskRxDatabase.MIGRATION_2_3, TaskRxDatabase.MIGRATION_3_4)
            .build()

    @Test
    fun `upgrading from 1 keeps every Reminder and starts each one unpaused and unmoved`() {
        val name = "migration-1-4.db"
        context.deleteDatabase(name)

        val before = open(name)
        runBlocking {
            before.reminderDao().insert(legacyReminderRow("m1", ReminderKind.Medication, "Metformin"))
            before.reminderDao().insert(legacyReminderRow("t1", ReminderKind.Task, "Call"))
            before.syncQueueDao().insert(SyncQueueEntity(entityType = "reminder", entityId = "m1", operation = "create", payload = "{}", attempts = 0, lastError = null, createdAt = 1_000L, deadLetter = false))
        }
        before.openHelper.writableDatabase.dropColumn("overrides", version = 2)
        before.openHelper.writableDatabase.dropColumn("pauses", version = 1)
        before.openHelper.writableDatabase.dropColumn("notice_rules", version = 1)
        before.close()

        val after = open(name)
        try {
            runBlocking {
                val listed = after.reminderDao().list(USER, null, includeInactive = false).map(Codecs::toReminder)
                assertEquals(setOf("Metformin", "Call"), listed.map { it.name }.toSet())
                assertEquals(emptyList(), Codecs.toReminder(after.reminderDao().get("m1")!!).pauses)
                assertEquals(emptyList(), Codecs.toReminder(after.reminderDao().get("t1")!!).overrides)
                assertEquals(1, after.syncQueueDao().pending().count { it.entityId == "m1" })
                assertNotNull(after.reminderDao().get("t1"))
            }
        } finally {
            after.close()
            context.deleteDatabase(name)
        }
    }

    @Test
    fun `upgrading from 2 keeps every Reminder and starts each one unmoved`() {
        val name = "migration-2-4.db"
        context.deleteDatabase(name)

        val before = open(name)
        runBlocking {
            before.reminderDao().insert(legacyReminderRow("m1", ReminderKind.Medication, "Metformin", pauses = listOf(PauseWindow(5, 9))))
            before.reminderDao().insert(legacyReminderRow("t1", ReminderKind.Task, "Call"))
        }
        before.openHelper.writableDatabase.dropColumn("overrides", version = 2)
        before.openHelper.writableDatabase.dropColumn("notice_rules", version = 2)
        before.close()

        val after = open(name)
        try {
            runBlocking {
                assertEquals(listOf(PauseWindow(5, 9)), Codecs.toReminder(after.reminderDao().get("m1")!!).pauses)
                assertEquals(emptyList(), Codecs.toReminder(after.reminderDao().get("t1")!!).overrides)

                val row = after.reminderDao().get("t1")!!
                after.reminderDao().update(row.copy(overrides = Codecs.overridesToColumn(listOf(OccurrenceOverride(100, 200)))))
                assertEquals(listOf(OccurrenceOverride(100, 200)), Codecs.toReminder(after.reminderDao().get("t1")!!).overrides)
            }
        } finally {
            after.close()
            context.deleteDatabase(name)
        }
    }

    @Test
    fun `upgrading from 3 keeps every Reminder and adds notices and watch_sources tables`() {
        val name = "migration-3-4.db"
        context.deleteDatabase(name)

        val before = open(name)
        runBlocking {
            before.reminderDao().insert(legacyReminderRow("t1", ReminderKind.Task, "Bins", overrides = listOf(OccurrenceOverride(100, 200))))
        }
        val db = before.openHelper.writableDatabase
        db.dropColumn("notice_rules", version = 3)
        db.execSQL("DROP TABLE IF EXISTS notices")
        db.execSQL("DROP TABLE IF EXISTS watch_sources")
        before.close()

        val after = open(name)
        try {
            runBlocking {
                val t1 = Codecs.toReminder(after.reminderDao().get("t1")!!)
                assertEquals("Bins", t1.name)
                assertEquals(emptyList(), t1.noticeRules)
                assertEquals(listOf(OccurrenceOverride(100, 200)), t1.overrides)

                after.noticeDao().insert(
                    NoticeEntity(
                        id = "n1",
                        userId = USER,
                        convexId = null,
                        sourceKind = SourceKind.Share.wire,
                        sourceValue = "share",
                        title = "Bins moved",
                        sentence = null,
                        receivedAt = 10,
                        externalId = null,
                        resolution = "none",
                        resolvedAt = null,
                        createdAt = 10,
                        updatedAt = 10,
                        syncStatus = SyncStatus.PENDING,
                    ),
                )
                assertEquals(1, after.noticeDao().list(USER, null).size)

                after.watchedSourceDao().insert(
                    WatchedSourceEntity(
                        id = "w1",
                        userId = USER,
                        convexId = null,
                        kind = SourceKind.Email.wire,
                        value = "waste@city.example",
                        label = "Waste",
                        createdAt = 10,
                        updatedAt = 10,
                        syncStatus = SyncStatus.PENDING,
                    ),
                )
                assertEquals(1, after.watchedSourceDao().list(USER).size)
            }
        } finally {
            after.close()
            context.deleteDatabase(name)
        }
    }
}

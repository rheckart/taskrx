package com.taskrx.mobile.data

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.NoticeResolution
import com.taskrx.core.domain.Priority
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.SourceKind
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.events.EventStore
import com.taskrx.core.events.RecoveryKeys
import com.taskrx.mobile.Session
import com.taskrx.mobile.data.db.NoticeEntity
import com.taskrx.mobile.data.db.ReminderEntity
import com.taskrx.mobile.data.db.ReminderInstanceEntity
import com.taskrx.mobile.data.db.SyncStatus
import com.taskrx.mobile.data.db.TaskRxDatabase
import com.taskrx.mobile.data.db.WatchedSourceEntity
import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertTrue
import kotlinx.coroutines.runBlocking
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private const val MIG_NOW = 1_780_000_000_000L

@RunWith(RobolectricTestRunner::class)
class RoomToEventStoreMigratorTest {
    private val context: Context get() = ApplicationProvider.getApplicationContext()

    @Test
    fun `returns NoLegacyDatabase when taskrx db does not exist`() =
        runBlocking<Unit> {
            val store = EventStore.openInMemory(RecoveryKeys.generate(), "dev-no-db")
            try {
                val missing = File(context.cacheDir, "missing_${System.nanoTime()}.db")
                val migrator =
                    RoomToEventStoreMigrator(
                        dbFile = missing,
                        openDatabase = { error("should not open missing db") },
                        eventStore = store,
                        clock = { MIG_NOW },
                    )
                assertIs<RoomToEventStoreMigrator.Result.NoLegacyDatabase>(migrator.migrateIfNeeded())
            } finally {
                store.close()
            }
        }

    @Test
    fun `returns AlreadyMigrated immediately when meta flag is already set`() =
        runBlocking<Unit> {
            val store = EventStore.openInMemory(RecoveryKeys.generate(), "dev-already")
            try {
                store.metaSet(RoomToEventStoreMigrator.META_MIGRATED_ROOM_V4, "1")
                val existing = File.createTempFile("legacy", ".db", context.cacheDir)
                val migrator =
                    RoomToEventStoreMigrator(
                        dbFile = existing,
                        openDatabase = { error("should not reopen after migration") },
                        eventStore = store,
                        clock = { MIG_NOW },
                    )
                assertIs<RoomToEventStoreMigrator.Result.AlreadyMigrated>(migrator.migrateIfNeeded())
                existing.delete()
            } finally {
                store.close()
            }
        }

    @Test
    fun `migrates legacy taskrx db rows atomically, records distinct non-local users, never deletes db file, and is idempotent`() =
        runBlocking<Unit> {
            val dbFile = context.getDatabasePath(TaskRxDatabase.FILE_NAME)
            dbFile.parentFile?.mkdirs()
            dbFile.delete()

            val seedDb = TaskRxDatabase.open(context)
            try {
                seedDb.reminderDao().insert(
                    ReminderEntity(
                        id = "rem-1",
                        userId = "user_legacy_alpha",
                        convexId = "cvx-1",
                        kind = ReminderKind.Medication.wire,
                        name = "Metformin",
                        rxcui = "6809",
                        dosage = "500mg",
                        instructions = "with dinner",
                        schedule = Codecs.scheduleToColumn(dailyTimes(listOf("19:00"))),
                        priority = Priority.High.wire,
                        tags = Codecs.stringsToColumn(listOf("diabetes")),
                        pillsRemaining = 28.0,
                        pillsPerDose = 2.0,
                        refillReminderDays = 5,
                        caregiverIds = Codecs.stringsToColumn(listOf("cg-1")),
                        active = true,
                        createdAt = MIG_NOW - 100_000L,
                        updatedAt = MIG_NOW - 50_000L,
                        syncStatus = SyncStatus.SYNCED,
                        pauses = Codecs.pausesToColumn(emptyList()),
                        overrides = Codecs.overridesToColumn(emptyList()),
                        noticeRules = Codecs.noticeRulesToColumn(emptyList()),
                    ),
                )
                seedDb.reminderDao().insert(
                    ReminderEntity(
                        id = "rem-local",
                        userId = Session.LOCAL_USER_ID,
                        convexId = null,
                        kind = ReminderKind.Task.wire,
                        name = "Stretch",
                        rxcui = null,
                        dosage = null,
                        instructions = null,
                        schedule = Codecs.scheduleToColumn(dailyTimes(listOf("09:00"))),
                        priority = Priority.Normal.wire,
                        tags = Codecs.stringsToColumn(emptyList()),
                        pillsRemaining = null,
                        pillsPerDose = null,
                        refillReminderDays = null,
                        caregiverIds = Codecs.stringsToColumn(emptyList()),
                        active = true,
                        createdAt = MIG_NOW - 80_000L,
                        updatedAt = MIG_NOW - 80_000L,
                        syncStatus = SyncStatus.PENDING,
                        pauses = Codecs.pausesToColumn(emptyList()),
                        overrides = Codecs.overridesToColumn(emptyList()),
                        noticeRules = Codecs.noticeRulesToColumn(emptyList()),
                    ),
                )
                seedDb.reminderInstanceDao().insert(
                    ReminderInstanceEntity(
                        id = "inst-1",
                        reminderId = "rem-1",
                        userId = "user_legacy_alpha",
                        convexId = "cvx-inst-1",
                        reminderKind = ReminderKind.Medication.wire,
                        scheduledTime = MIG_NOW - 30_000L,
                        status = InstanceStatus.Completed.wire,
                        completedAt = MIG_NOW - 29_000L,
                        snoozedUntil = null,
                        snoozeCount = 0,
                        notes = "ok",
                        createdAt = MIG_NOW - 30_000L,
                        updatedAt = MIG_NOW - 29_000L,
                        syncStatus = SyncStatus.SYNCED,
                    ),
                )
                seedDb.noticeDao().insert(
                    NoticeEntity(
                        id = "notice-1",
                        userId = "user_legacy_beta",
                        convexId = null,
                        sourceKind = SourceKind.Email.wire,
                        sourceValue = "rx@pharmacy.test",
                        title = "Refill",
                        sentence = "Ready",
                        receivedAt = MIG_NOW - 20_000L,
                        externalId = "ext-1",
                        resolution = NoticeResolution.None.wire,
                        resolvedAt = null,
                        createdAt = MIG_NOW - 20_000L,
                        updatedAt = MIG_NOW - 20_000L,
                        syncStatus = SyncStatus.PENDING,
                    ),
                )
                seedDb.watchedSourceDao().insert(
                    WatchedSourceEntity(
                        id = "ws-1",
                        userId = Session.LOCAL_USER_ID,
                        convexId = null,
                        kind = SourceKind.Email.wire,
                        value = "rx@pharmacy.test",
                        label = "Pharmacy",
                        createdAt = MIG_NOW - 10_000L,
                        updatedAt = MIG_NOW - 10_000L,
                        syncStatus = SyncStatus.PENDING,
                    ),
                )
            } finally {
                seedDb.close()
            }

            val store = EventStore.openInMemory(RecoveryKeys.generate(), "dev-migrator")
            try {
                val migrator = RoomToEventStoreMigrator(context, store, clock = { MIG_NOW })
                val first = assertIs<RoomToEventStoreMigrator.Result.Migrated>(migrator.migrateIfNeeded())

                assertEquals(2, first.report.remindersImported)
                assertEquals(1, first.report.instancesImported)
                assertEquals(1, first.report.noticesImported)
                assertEquals(1, first.report.watchSourcesImported)
                assertEquals(listOf("user_legacy_alpha", "user_legacy_beta"), first.legacyUserIds)
                assertEquals(listOf("user_legacy_alpha", "user_legacy_beta"), RoomToEventStoreMigrator.readLegacyUserIds(store))
                assertEquals("1", store.metaGet(RoomToEventStoreMigrator.META_MIGRATED_ROOM_V4))

                // Never double-deduct historical supply from the completed instance imported alongside it.
                assertEquals(28.0, store.getReminder("rem-1")?.pillsRemaining)
                assertEquals("6809", store.getReminderRxcui("rem-1"))
                assertEquals(InstanceStatus.Completed, store.getInstance("inst-1")?.status)
                assertEquals("Ready", store.getNotice("notice-1")?.sentence)
                assertEquals("rx@pharmacy.test", store.getWatchSource("ws-1")?.value)

                // Legacy taskrx.db must remain untouched on disk.
                assertTrue(dbFile.exists())

                // Subsequent migration run is an immediate no-op.
                assertIs<RoomToEventStoreMigrator.Result.AlreadyMigrated>(migrator.migrateIfNeeded())
            } finally {
                store.close()
                dbFile.delete()
            }
        }
}

package com.taskrx.mobile.data

import android.app.AlarmManager
import android.app.Application
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import androidx.room.Room
import androidx.sqlite.db.SupportSQLiteDatabase
import androidx.sqlite.db.SupportSQLiteOpenHelper
import androidx.sqlite.db.framework.FrameworkSQLiteOpenHelperFactory
import androidx.test.core.app.ApplicationProvider
import androidx.work.Configuration
import androidx.work.WorkInfo
import androidx.work.WorkManager
import androidx.work.testing.SynchronousExecutor
import androidx.work.testing.WorkManagerTestInitHelper
import com.taskrx.core.adherence.ADHERENCE_PERIOD_DAYS
import com.taskrx.core.adherence.adherencePeriod
import com.taskrx.core.events.EventStore
import com.taskrx.core.events.RecoveryKeys
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.Notice
import com.taskrx.core.domain.NoticeResolution
import com.taskrx.core.domain.NoticeRule
import com.taskrx.core.domain.OccurrenceOverride
import com.taskrx.core.domain.PauseWindow
import com.taskrx.core.domain.Priority
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.SourceKind
import com.taskrx.core.domain.WatchedSource
import com.taskrx.core.domain.asNeededTimes
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.instanceIdFor
import com.taskrx.core.domain.noneTimes
import com.taskrx.core.domain.noticeRulesToJson
import com.taskrx.core.domain.onceTimes
import com.taskrx.core.domain.overridesToJson
import com.taskrx.core.domain.pausesToJson
import com.taskrx.core.domain.serializeScheduleTimes
import com.taskrx.core.domain.weeklyTimes
import com.taskrx.core.notifications.MAX_MEDICATION_TRIGGERS
import com.taskrx.core.notifications.MAX_TASK_TRIGGERS
import com.taskrx.core.notifications.Tier
import com.taskrx.core.notifications.desiredNotifications
import com.taskrx.core.notifications.medicationNotificationId
import com.taskrx.core.notifications.taskNotificationId
import com.taskrx.core.refill.RefillProjection
import com.taskrx.core.schedule.selectMedicationHorizon
import com.taskrx.core.schedule.selectTaskHorizon
import com.taskrx.mobile.DAY
import com.taskrx.mobile.HOUR
import com.taskrx.mobile.USER
import com.taskrx.mobile.adherence.AdherenceReader
import com.taskrx.mobile.data.db.SyncStatus
import com.taskrx.mobile.data.db.TaskRxDatabase
import com.taskrx.mobile.notifications.AlarmClockGateway
import com.taskrx.mobile.notifications.ArmedLedger
import com.taskrx.mobile.notifications.NotificationPrefs
import com.taskrx.mobile.notifications.NotificationScheduler
import com.taskrx.mobile.notifications.SnoozeStore
import com.taskrx.mobile.notifications.SystemAlarmApi
import com.taskrx.mobile.notifications.WorkRequestGateway
import com.taskrx.mobile.refill.RefillReader
import com.taskrx.mobile.sweep.MissedSweepRunner
import com.taskrx.mobile.sweep.RoomSweepStore
import java.time.Instant
import java.time.LocalDateTime
import java.time.ZoneOffset
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNotNull
import kotlin.test.assertTrue
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.shadows.ShadowAlarmManager

private fun utcMs(year: Int, month: Int, day: Int, hour: Int, minute: Int = 0): Long =
    LocalDateTime.of(year, month, day, hour, minute).toInstant(ZoneOffset.UTC).toEpochMilli()

private val NOW = utcMs(2026, 8, 13, 12, 0)

/**
 * End-to-end zero-data-loss verification for Room schema migrations (1->2->3->4) and direct v4
 * persistence. Seeds real SQLite databases at version 1 and version 4, opens them via
 * [TaskRxDatabase] and the production repositories, exercises [AdherenceReader], [RefillReader],
 * and [NotificationScheduler], and verifies zero dropped rows, intact fields/JSON arrays, intact
 * deterministic UUIDv5 instance IDs, intact sync queue / dead-letter entries, and identical
 * medication/task notification horizons without mutating existing rows.
 */
@RunWith(RobolectricTestRunner::class)
class SafeMigrationNoDataLossTest {
    private val context: Application = ApplicationProvider.getApplicationContext()

    private fun openRoom(name: String): TaskRxDatabase =
        Room.databaseBuilder(context, TaskRxDatabase::class.java, name)
            .allowMainThreadQueries()
            .addMigrations(
                TaskRxDatabase.MIGRATION_1_2,
                TaskRxDatabase.MIGRATION_2_3,
                TaskRxDatabase.MIGRATION_3_4,
            )
            .build()

    private fun createRawV1Schema(db: SQLiteDatabase) {
        db.execSQL(
            """
            CREATE TABLE IF NOT EXISTS `reminders` (
                `id` TEXT NOT NULL,
                `user_id` TEXT NOT NULL,
                `convex_id` TEXT,
                `kind` TEXT NOT NULL,
                `name` TEXT NOT NULL,
                `rxcui` TEXT,
                `dosage` TEXT,
                `instructions` TEXT,
                `schedule` TEXT NOT NULL,
                `priority` TEXT NOT NULL,
                `tags` TEXT NOT NULL,
                `pills_remaining` REAL,
                `pills_per_dose` REAL,
                `refill_reminder_days` INTEGER,
                `caregiver_ids` TEXT NOT NULL,
                `active` INTEGER NOT NULL,
                `created_at` INTEGER NOT NULL,
                `updated_at` INTEGER NOT NULL,
                `sync_status` TEXT NOT NULL,
                PRIMARY KEY(`id`)
            )
            """.trimIndent(),
        )
        db.execSQL("CREATE INDEX IF NOT EXISTS `index_reminders_user_id_active` ON `reminders` (`user_id`, `active`)")
        db.execSQL("CREATE INDEX IF NOT EXISTS `index_reminders_user_id_kind` ON `reminders` (`user_id`, `kind`)")
        db.execSQL("CREATE INDEX IF NOT EXISTS `index_reminders_convex_id` ON `reminders` (`convex_id`)")
        db.execSQL("CREATE INDEX IF NOT EXISTS `index_reminders_sync_status` ON `reminders` (`sync_status`)")

        createCommonInstanceAndQueueTables(db)
        db.version = 1
    }

    private fun createRawV4Schema(db: SQLiteDatabase) {
        db.execSQL(
            """
            CREATE TABLE IF NOT EXISTS `reminders` (
                `id` TEXT NOT NULL,
                `user_id` TEXT NOT NULL,
                `convex_id` TEXT,
                `kind` TEXT NOT NULL,
                `name` TEXT NOT NULL,
                `rxcui` TEXT,
                `dosage` TEXT,
                `instructions` TEXT,
                `schedule` TEXT NOT NULL,
                `priority` TEXT NOT NULL,
                `tags` TEXT NOT NULL,
                `pills_remaining` REAL,
                `pills_per_dose` REAL,
                `refill_reminder_days` INTEGER,
                `caregiver_ids` TEXT NOT NULL,
                `active` INTEGER NOT NULL,
                `created_at` INTEGER NOT NULL,
                `updated_at` INTEGER NOT NULL,
                `sync_status` TEXT NOT NULL,
                `pauses` TEXT NOT NULL DEFAULT '[]',
                `overrides` TEXT NOT NULL DEFAULT '[]',
                `notice_rules` TEXT NOT NULL DEFAULT '[]',
                PRIMARY KEY(`id`)
            )
            """.trimIndent(),
        )
        db.execSQL("CREATE INDEX IF NOT EXISTS `index_reminders_user_id_active` ON `reminders` (`user_id`, `active`)")
        db.execSQL("CREATE INDEX IF NOT EXISTS `index_reminders_user_id_kind` ON `reminders` (`user_id`, `kind`)")
        db.execSQL("CREATE INDEX IF NOT EXISTS `index_reminders_convex_id` ON `reminders` (`convex_id`)")
        db.execSQL("CREATE INDEX IF NOT EXISTS `index_reminders_sync_status` ON `reminders` (`sync_status`)")

        createCommonInstanceAndQueueTables(db)

        db.execSQL(
            """
            CREATE TABLE IF NOT EXISTS `notices` (
                `id` TEXT NOT NULL,
                `user_id` TEXT NOT NULL,
                `convex_id` TEXT,
                `source_kind` TEXT NOT NULL,
                `source_value` TEXT NOT NULL,
                `title` TEXT NOT NULL,
                `sentence` TEXT,
                `received_at` INTEGER NOT NULL,
                `external_id` TEXT,
                `resolution` TEXT NOT NULL,
                `resolved_at` INTEGER,
                `created_at` INTEGER NOT NULL,
                `updated_at` INTEGER NOT NULL,
                `sync_status` TEXT NOT NULL,
                PRIMARY KEY(`id`)
            )
            """.trimIndent(),
        )
        db.execSQL("CREATE INDEX IF NOT EXISTS `index_notices_user_id_received_at` ON `notices` (`user_id`, `received_at`)")
        db.execSQL("CREATE INDEX IF NOT EXISTS `index_notices_user_id_external_id` ON `notices` (`user_id`, `external_id`)")
        db.execSQL("CREATE INDEX IF NOT EXISTS `index_notices_convex_id` ON `notices` (`convex_id`)")
        db.execSQL("CREATE INDEX IF NOT EXISTS `index_notices_sync_status` ON `notices` (`sync_status`)")

        db.execSQL(
            """
            CREATE TABLE IF NOT EXISTS `watch_sources` (
                `id` TEXT NOT NULL,
                `user_id` TEXT NOT NULL,
                `convex_id` TEXT,
                `kind` TEXT NOT NULL,
                `value` TEXT NOT NULL,
                `label` TEXT NOT NULL,
                `created_at` INTEGER NOT NULL,
                `updated_at` INTEGER NOT NULL,
                `sync_status` TEXT NOT NULL,
                PRIMARY KEY(`id`)
            )
            """.trimIndent(),
        )
        db.execSQL("CREATE INDEX IF NOT EXISTS `index_watch_sources_user_id` ON `watch_sources` (`user_id`)")
        db.execSQL("CREATE INDEX IF NOT EXISTS `index_watch_sources_convex_id` ON `watch_sources` (`convex_id`)")
        db.execSQL("CREATE INDEX IF NOT EXISTS `index_watch_sources_sync_status` ON `watch_sources` (`sync_status`)")

        db.version = 4
    }

    private fun createCommonInstanceAndQueueTables(db: SQLiteDatabase) {
        db.execSQL(
            """
            CREATE TABLE IF NOT EXISTS `reminder_instances` (
                `id` TEXT NOT NULL,
                `reminder_id` TEXT NOT NULL,
                `user_id` TEXT NOT NULL,
                `convex_id` TEXT,
                `reminder_kind` TEXT NOT NULL,
                `scheduled_time` INTEGER NOT NULL,
                `status` TEXT NOT NULL,
                `completed_at` INTEGER,
                `snoozed_until` INTEGER,
                `snooze_count` INTEGER NOT NULL,
                `notes` TEXT,
                `created_at` INTEGER NOT NULL,
                `updated_at` INTEGER NOT NULL,
                `sync_status` TEXT NOT NULL,
                PRIMARY KEY(`id`),
                FOREIGN KEY(`reminder_id`) REFERENCES `reminders`(`id`) ON UPDATE NO ACTION ON DELETE CASCADE
            )
            """.trimIndent(),
        )
        db.execSQL("CREATE INDEX IF NOT EXISTS `index_reminder_instances_reminder_id` ON `reminder_instances` (`reminder_id`)")
        db.execSQL("CREATE INDEX IF NOT EXISTS `index_reminder_instances_user_id_scheduled_time` ON `reminder_instances` (`user_id`, `scheduled_time`)")
        db.execSQL("CREATE INDEX IF NOT EXISTS `index_reminder_instances_user_id_status_scheduled_time` ON `reminder_instances` (`user_id`, `status`, `scheduled_time`)")
        db.execSQL("CREATE INDEX IF NOT EXISTS `index_reminder_instances_convex_id` ON `reminder_instances` (`convex_id`)")
        db.execSQL("CREATE INDEX IF NOT EXISTS `index_reminder_instances_sync_status` ON `reminder_instances` (`sync_status`)")

        db.execSQL(
            """
            CREATE TABLE IF NOT EXISTS `sync_queue` (
                `id` INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL,
                `entity_type` TEXT NOT NULL,
                `entity_id` TEXT NOT NULL,
                `operation` TEXT NOT NULL,
                `payload` TEXT NOT NULL,
                `attempts` INTEGER NOT NULL,
                `last_error` TEXT,
                `created_at` INTEGER NOT NULL,
                `dead_letter` INTEGER NOT NULL
            )
            """.trimIndent(),
        )
        db.execSQL("CREATE INDEX IF NOT EXISTS `index_sync_queue_entity_type_entity_id_dead_letter` ON `sync_queue` (`entity_type`, `entity_id`, `dead_letter`)")
    }

    private fun insertV1Reminder(
        db: SQLiteDatabase,
        id: String,
        convexId: String?,
        kind: ReminderKind,
        name: String,
        rxcui: String?,
        dosage: String?,
        instructions: String?,
        scheduleJson: String,
        priority: Priority,
        tags: List<String>,
        pillsRemaining: Double?,
        pillsPerDose: Double?,
        refillReminderDays: Int?,
        caregiverIds: List<String>,
        active: Boolean,
        createdAt: Long,
        updatedAt: Long,
        syncStatus: String,
    ) {
        db.execSQL(
            """
            INSERT INTO reminders (
                id, user_id, convex_id, kind, name, rxcui, dosage, instructions,
                schedule, priority, tags, pills_remaining, pills_per_dose,
                refill_reminder_days, caregiver_ids, active, created_at, updated_at, sync_status
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            """.trimIndent(),
            arrayOf<Any?>(
                id,
                USER,
                convexId,
                kind.wire,
                name,
                rxcui,
                dosage,
                instructions,
                scheduleJson,
                priority.wire,
                buildJsonArray { tags.forEach { add(JsonPrimitive(it)) } }.toString(),
                pillsRemaining,
                pillsPerDose,
                refillReminderDays,
                buildJsonArray { caregiverIds.forEach { add(JsonPrimitive(it)) } }.toString(),
                if (active) 1 else 0,
                createdAt,
                updatedAt,
                syncStatus,
            ),
        )
    }

    private fun insertV4Reminder(
        db: SQLiteDatabase,
        id: String,
        convexId: String?,
        kind: ReminderKind,
        name: String,
        rxcui: String?,
        dosage: String?,
        instructions: String?,
        scheduleJson: String,
        priority: Priority,
        tags: List<String>,
        pillsRemaining: Double?,
        pillsPerDose: Double?,
        refillReminderDays: Int?,
        caregiverIds: List<String>,
        active: Boolean,
        createdAt: Long,
        updatedAt: Long,
        syncStatus: String,
        pauses: List<PauseWindow>,
        overrides: List<OccurrenceOverride>,
        noticeRules: List<NoticeRule>,
    ) {
        db.execSQL(
            """
            INSERT INTO reminders (
                id, user_id, convex_id, kind, name, rxcui, dosage, instructions,
                schedule, priority, tags, pills_remaining, pills_per_dose,
                refill_reminder_days, caregiver_ids, active, created_at, updated_at, sync_status,
                pauses, overrides, notice_rules
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            """.trimIndent(),
            arrayOf<Any?>(
                id,
                USER,
                convexId,
                kind.wire,
                name,
                rxcui,
                dosage,
                instructions,
                scheduleJson,
                priority.wire,
                buildJsonArray { tags.forEach { add(JsonPrimitive(it)) } }.toString(),
                pillsRemaining,
                pillsPerDose,
                refillReminderDays,
                buildJsonArray { caregiverIds.forEach { add(JsonPrimitive(it)) } }.toString(),
                if (active) 1 else 0,
                createdAt,
                updatedAt,
                syncStatus,
                pausesToJson(pauses).toString(),
                overridesToJson(overrides).toString(),
                noticeRulesToJson(noticeRules).toString(),
            ),
        )
    }

    private fun insertInstance(
        db: SQLiteDatabase,
        reminderId: String,
        convexId: String?,
        kind: ReminderKind,
        scheduledTime: Long,
        status: InstanceStatus,
        completedAt: Long? = null,
        snoozedUntil: Long? = null,
        snoozeCount: Int = 0,
        notes: String? = null,
        createdAt: Long = NOW - DAY,
        updatedAt: Long = NOW - DAY,
        syncStatus: String = SyncStatus.SYNCED,
    ): String {
        val id = instanceIdFor(reminderId, scheduledTime)
        db.execSQL(
            """
            INSERT INTO reminder_instances (
                id, reminder_id, user_id, convex_id, reminder_kind, scheduled_time,
                status, completed_at, snoozed_until, snooze_count, notes,
                created_at, updated_at, sync_status
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            """.trimIndent(),
            arrayOf<Any?>(
                id,
                reminderId,
                USER,
                convexId,
                kind.wire,
                scheduledTime,
                status.wire,
                completedAt,
                snoozedUntil,
                snoozeCount,
                notes,
                createdAt,
                updatedAt,
                syncStatus,
            ),
        )
        return id
    }

    private fun insertSyncQueue(
        db: SQLiteDatabase,
        entityType: String,
        entityId: String,
        operation: String,
        payload: String,
        attempts: Int,
        lastError: String?,
        createdAt: Long,
        deadLetter: Boolean,
    ) {
        db.execSQL(
            """
            INSERT INTO sync_queue (
                entity_type, entity_id, operation, payload, attempts, last_error, created_at, dead_letter
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
            """.trimIndent(),
            arrayOf<Any?>(
                entityType,
                entityId,
                operation,
                payload,
                attempts,
                lastError,
                createdAt,
                if (deadLetter) 1 else 0,
            ),
        )
    }

    private fun insertNotice(
        db: SQLiteDatabase,
        id: String,
        convexId: String?,
        sourceKind: SourceKind,
        sourceValue: String,
        title: String,
        sentence: String?,
        receivedAt: Long,
        externalId: String?,
        resolution: NoticeResolution,
        resolvedAt: Long?,
        createdAt: Long,
        updatedAt: Long,
        syncStatus: String,
    ) {
        db.execSQL(
            """
            INSERT INTO notices (
                id, user_id, convex_id, source_kind, source_value, title, sentence,
                received_at, external_id, resolution, resolved_at, created_at, updated_at, sync_status
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            """.trimIndent(),
            arrayOf<Any?>(
                id,
                USER,
                convexId,
                sourceKind.wire,
                sourceValue,
                title,
                sentence,
                receivedAt,
                externalId,
                resolution.wire,
                resolvedAt,
                createdAt,
                updatedAt,
                syncStatus,
            ),
        )
    }

    private fun insertWatchSource(
        db: SQLiteDatabase,
        id: String,
        convexId: String?,
        kind: SourceKind,
        value: String,
        label: String,
        createdAt: Long,
        updatedAt: Long,
        syncStatus: String,
    ) {
        db.execSQL(
            """
            INSERT INTO watch_sources (
                id, user_id, convex_id, kind, value, label, created_at, updated_at, sync_status
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
            """.trimIndent(),
            arrayOf<Any?>(
                id,
                USER,
                convexId,
                kind.wire,
                value,
                label,
                createdAt,
                updatedAt,
                syncStatus,
            ),
        )
    }

    private data class TableSnapshot(
        val reminders: List<List<String?>>,
        val instances: List<List<String?>>,
        val syncQueue: List<List<String?>>,
        val notices: List<List<String?>>,
        val watchSources: List<List<String?>>,
    )

    private fun dumpTable(db: SupportSQLiteDatabase, sql: String): List<List<String?>> =
        db.query(sql).use { cursor ->
            val rows = mutableListOf<List<String?>>()
            while (cursor.moveToNext()) {
                rows += (0 until cursor.columnCount).map { idx -> cursor.getString(idx) }
            }
            rows
        }

    private fun snapshotAll(db: TaskRxDatabase): TableSnapshot {
        val raw = db.openHelper.readableDatabase
        return TableSnapshot(
            reminders = dumpTable(raw, "SELECT * FROM reminders ORDER BY id ASC"),
            instances = dumpTable(raw, "SELECT * FROM reminder_instances ORDER BY id ASC"),
            syncQueue = dumpTable(raw, "SELECT * FROM sync_queue ORDER BY id ASC"),
            notices = dumpTable(raw, "SELECT * FROM notices ORDER BY id ASC"),
            watchSources = dumpTable(raw, "SELECT * FROM watch_sources ORDER BY id ASC"),
        )
    }

    private fun dbVersion(db: TaskRxDatabase): Int =
        db.openHelper.readableDatabase.query("PRAGMA user_version").use { cursor ->
            assertTrue(cursor.moveToFirst())
            cursor.getInt(0)
        }

    private inner class SchedulerHarness(
        val db: TaskRxDatabase,
        now: Long,
    ) {
        val eventStore: EventStore = EventStore.openInMemory(RecoveryKeys.generate(), "migration-test-device")
        val migrationResult = runBlocking {
            val dbName = db.openHelper.databaseName
            val dbFile = if (dbName != null) context.getDatabasePath(dbName) else java.io.File("/nonexistent")
            RoomToEventStoreMigrator(
                dbFile = dbFile,
                openDatabase = { db },
                eventStore = eventStore,
                clock = { now },
            ).migrateFromDatabase(db)
        }
        val reminders = RemindersRepository(eventStore, clock = { now })
        val instances = ReminderInstancesRepository(eventStore, clock = { now })
        val notices = NoticesRepository(eventStore, clock = { now })
        val watchSources = WatchSourcesRepository(eventStore, clock = { now })
        val sweep = MissedSweepRunner(RoomSweepStore(reminders, instances), zone = { ZoneOffset.UTC })
        val adherence = AdherenceReader(sweep, instances, reminders, zone = { ZoneOffset.UTC })
        val refills = RefillReader(reminders, zone = { ZoneOffset.UTC })

        fun close() = eventStore.close()

        val alarmManager: AlarmManager = context.getSystemService(AlarmManager::class.java)
        val alarmShadow: ShadowAlarmManager = shadowOf(alarmManager)
        val workManager: WorkManager

        init {
            WorkManagerTestInitHelper.initializeTestWorkManager(
                context,
                Configuration.Builder()
                    .setExecutor(SynchronousExecutor())
                    .setTaskExecutor(SynchronousExecutor())
                    .build(),
            )
            workManager = WorkManager.getInstance(context)
            ShadowAlarmManager.setCanScheduleExactAlarms(true)
        }

        val prefs = NotificationPrefs(context)
        val ledger = ArmedLedger(prefs)
        val snoozes = SnoozeStore(prefs)
        val medicationGateway = AlarmClockGateway(context, SystemAlarmApi(alarmManager), ledger)
        val taskGateway = WorkRequestGateway(workManager) { now }
        val scheduler =
            NotificationScheduler(
                reminders = reminders,
                instances = instances,
                medication = medicationGateway,
                tasks = taskGateway,
                snoozes = snoozes,
                exactAllowed = { true },
                clock = { now },
                zone = { ZoneOffset.UTC },
            )

        @Suppress("DEPRECATION")
        fun alarmIds(): List<String> =
            alarmShadow.scheduledAlarms.map { shadowOf(it.operation!!).savedIntent.data!!.lastPathSegment!! }

        suspend fun workIds(): List<String> =
            workManager.getWorkInfosByTagFlow(WorkRequestGateway.TAG).first()
                .filter { it.state == WorkInfo.State.ENQUEUED }
                .flatMap { it.tags }
                .filter { it.startsWith(WorkRequestGateway.ID_TAG_PREFIX) }
                .map { it.removePrefix(WorkRequestGateway.ID_TAG_PREFIX) }
    }

    @Test
    fun `raw sqlite v1 database migrates through 1-2-3-4 with zero data loss and intact horizons`() {
        val dbName = "safe-migration-v1-to-v4.db"
        context.deleteDatabase(dbName)
        val dbFile = context.getDatabasePath(dbName)
        dbFile.parentFile?.mkdirs()

        val med1Id = "med-atorvastatin"
        val med2Id = "med-metformin"
        val medStoppedId = "med-stopped"
        val task1Id = "task-pt"
        val task2Id = "task-once"

        val med1Schedule = dailyTimes(listOf("09:00", "21:00"))
        val med2Schedule = dailyTimes(listOf("08:00"))
        val medStoppedSchedule = onceTimes(NOW - 10 * DAY)
        val task1Schedule = dailyTimes(listOf("10:00"))
        val task2Schedule = onceTimes(NOW + 3 * HOUR)

        val instPendingId: String
        val instCompletedId: String
        val instCompletedEarlyId: String
        val instSnoozedId: String
        val instSkippedId: String
        val instMissedId: String
        val instTaskCompletedId: String

        SQLiteDatabase.openOrCreateDatabase(dbFile, null).use { raw ->
            createRawV1Schema(raw)
            insertV1Reminder(
                raw,
                id = med1Id,
                convexId = "cvx-med-1",
                kind = ReminderKind.Medication,
                name = "Atorvastatin",
                rxcui = "83367",
                dosage = "20 mg",
                instructions = "With evening meal",
                scheduleJson = serializeScheduleTimes(med1Schedule).toString(),
                priority = Priority.High,
                tags = listOf("cardio", "evening"),
                pillsRemaining = 45.0,
                pillsPerDose = 1.0,
                refillReminderDays = 7,
                caregiverIds = listOf("cg-1", "cg-2"),
                active = true,
                createdAt = NOW - 14 * DAY,
                updatedAt = NOW - DAY,
                syncStatus = SyncStatus.SYNCED,
            )
            insertV1Reminder(
                raw,
                id = med2Id,
                convexId = null,
                kind = ReminderKind.Medication,
                name = "Metformin",
                rxcui = "860975",
                dosage = "500 mg",
                instructions = "With breakfast",
                scheduleJson = serializeScheduleTimes(med2Schedule).toString(),
                priority = Priority.Normal,
                tags = listOf("diabetes"),
                pillsRemaining = 4.0,
                pillsPerDose = 1.0,
                refillReminderDays = 7,
                caregiverIds = emptyList(),
                active = true,
                createdAt = NOW - 14 * DAY,
                updatedAt = NOW - HOUR,
                syncStatus = SyncStatus.PENDING,
            )
            insertV1Reminder(
                raw,
                id = medStoppedId,
                convexId = "cvx-med-stopped",
                kind = ReminderKind.Medication,
                name = "Amoxicillin",
                rxcui = "197361",
                dosage = "500 mg",
                instructions = null,
                scheduleJson = serializeScheduleTimes(medStoppedSchedule).toString(),
                priority = Priority.Normal,
                tags = emptyList(),
                pillsRemaining = 10.0,
                pillsPerDose = 1.0,
                refillReminderDays = 5,
                caregiverIds = emptyList(),
                active = false,
                createdAt = NOW - 20 * DAY,
                updatedAt = NOW - 5 * DAY,
                syncStatus = SyncStatus.SYNCED,
            )
            insertV1Reminder(
                raw,
                id = task1Id,
                convexId = "cvx-task-1",
                kind = ReminderKind.Task,
                name = "Physical Therapy",
                rxcui = null,
                dosage = null,
                instructions = "Knee stretches",
                scheduleJson = serializeScheduleTimes(task1Schedule).toString(),
                priority = Priority.Critical,
                tags = listOf("rehab"),
                pillsRemaining = null,
                pillsPerDose = null,
                refillReminderDays = null,
                caregiverIds = emptyList(),
                active = true,
                createdAt = NOW - 10 * DAY,
                updatedAt = NOW - DAY,
                syncStatus = SyncStatus.SYNCED,
            )
            insertV1Reminder(
                raw,
                id = task2Id,
                convexId = null,
                kind = ReminderKind.Task,
                name = "Pick up prescription",
                rxcui = null,
                dosage = null,
                instructions = null,
                scheduleJson = serializeScheduleTimes(task2Schedule).toString(),
                priority = Priority.Low,
                tags = emptyList(),
                pillsRemaining = null,
                pillsPerDose = null,
                refillReminderDays = null,
                caregiverIds = emptyList(),
                active = true,
                createdAt = NOW - 2 * DAY,
                updatedAt = NOW - 2 * HOUR,
                syncStatus = SyncStatus.ERROR,
            )

            // All 5 statuses using deterministic UUIDv5 instanceIdFor
            instPendingId =
                insertInstance(
                    raw,
                    reminderId = med1Id,
                    convexId = null,
                    kind = ReminderKind.Medication,
                    scheduledTime = utcMs(2026, 8, 13, 21),
                    status = InstanceStatus.Pending,
                    notes = "due tonight",
                    syncStatus = SyncStatus.PENDING,
                )
            instCompletedEarlyId =
                insertInstance(
                    raw,
                    reminderId = med1Id,
                    convexId = "cvx-inst-early",
                    kind = ReminderKind.Medication,
                    scheduledTime = utcMs(2026, 8, 14, 9),
                    status = InstanceStatus.Completed,
                    completedAt = NOW - 30 * 60_000L,
                    notes = "taken early",
                    syncStatus = SyncStatus.SYNCED,
                )
            instCompletedId =
                insertInstance(
                    raw,
                    reminderId = med1Id,
                    convexId = "cvx-inst-1",
                    kind = ReminderKind.Medication,
                    scheduledTime = utcMs(2026, 8, 12, 21),
                    status = InstanceStatus.Completed,
                    completedAt = utcMs(2026, 8, 12, 21, 5),
                    notes = "on schedule",
                    syncStatus = SyncStatus.SYNCED,
                )
            instSnoozedId =
                insertInstance(
                    raw,
                    reminderId = med2Id,
                    convexId = "cvx-inst-2",
                    kind = ReminderKind.Medication,
                    scheduledTime = utcMs(2026, 8, 12, 8),
                    status = InstanceStatus.Snoozed,
                    snoozedUntil = NOW + 2 * HOUR,
                    snoozeCount = 2,
                    notes = "waiting for food",
                    syncStatus = SyncStatus.PENDING,
                )
            instSkippedId =
                insertInstance(
                    raw,
                    reminderId = med2Id,
                    convexId = "cvx-inst-3",
                    kind = ReminderKind.Medication,
                    scheduledTime = utcMs(2026, 8, 11, 8),
                    status = InstanceStatus.Skipped,
                    notes = "fasting lab",
                    syncStatus = SyncStatus.ERROR,
                )
            instMissedId =
                insertInstance(
                    raw,
                    reminderId = med1Id,
                    convexId = "cvx-inst-4",
                    kind = ReminderKind.Medication,
                    scheduledTime = utcMs(2026, 8, 11, 9),
                    status = InstanceStatus.Missed,
                    syncStatus = SyncStatus.SYNCED,
                )
            instTaskCompletedId =
                insertInstance(
                    raw,
                    reminderId = task1Id,
                    convexId = "cvx-inst-5",
                    kind = ReminderKind.Task,
                    scheduledTime = utcMs(2026, 8, 12, 10),
                    status = InstanceStatus.Completed,
                    completedAt = utcMs(2026, 8, 12, 10, 15),
                    syncStatus = SyncStatus.SYNCED,
                )

            // Pending and dead_letter=1 sync_queue entries
            insertSyncQueue(
                raw,
                entityType = "reminder",
                entityId = med2Id,
                operation = "create",
                payload = """{"localId":"$med2Id","name":"Metformin"}""",
                attempts = 1,
                lastError = "network timeout",
                createdAt = NOW - HOUR,
                deadLetter = false,
            )
            insertSyncQueue(
                raw,
                entityType = "reminder_instance",
                entityId = instPendingId,
                operation = "create",
                payload = """{"localId":"$instPendingId","status":"pending"}""",
                attempts = 0,
                lastError = null,
                createdAt = NOW - 30 * 60_000L,
                deadLetter = false,
            )
            insertSyncQueue(
                raw,
                entityType = "reminder",
                entityId = task2Id,
                operation = "create",
                payload = """{"localId":"$task2Id","name":"Pick up prescription"}""",
                attempts = 5,
                lastError = "HTTP 422 validation error",
                createdAt = NOW - 2 * HOUR,
                deadLetter = true,
            )
            insertSyncQueue(
                raw,
                entityType = "reminder_instance",
                entityId = instSkippedId,
                operation = "update",
                payload = """{"localId":"$instSkippedId","status":"skipped"}""",
                attempts = 5,
                lastError = "HTTP 409 conflict",
                createdAt = NOW - DAY,
                deadLetter = true,
            )
        }

        val migrated = openRoom(dbName)
        try {
            runBlocking {
                assertEquals(4, dbVersion(migrated))
                val harness = SchedulerHarness(migrated, NOW)

                // 1. Verify zero rows dropped across all tables
                val preSchedulerSnapshot = snapshotAll(migrated)
                assertEquals(5, preSchedulerSnapshot.reminders.size)
                assertEquals(7, preSchedulerSnapshot.instances.size)
                assertEquals(4, preSchedulerSnapshot.syncQueue.size)
                assertEquals(0, preSchedulerSnapshot.notices.size)
                assertEquals(0, preSchedulerSnapshot.watchSources.size)

                // 2. Verify all reminder fields and JSON arrays via RemindersRepository
                val allReminders = harness.reminders.list(USER, includeInactive = true)
                assertEquals(5, allReminders.size)
                val med1 = assertNotNull(harness.reminders.get(med1Id))
                assertEquals("Atorvastatin", med1.name)
                assertEquals("20 mg", med1.dosage)
                assertEquals("With evening meal", med1.instructions)
                assertEquals(med1Schedule, med1.schedule)
                assertEquals(Priority.High, med1.priority)
                assertEquals(listOf("cardio", "evening"), med1.tags)
                assertEquals(45.0, med1.pillsRemaining)
                assertEquals(1.0, med1.pillsPerDose)
                assertEquals(7, med1.refillReminderDays)
                assertEquals(listOf("cg-1", "cg-2"), med1.caregiverIds)
                assertTrue(med1.active)
                assertEquals(emptyList(), med1.pauses)
                assertEquals(emptyList(), med1.overrides)
                assertEquals(emptyList(), med1.noticeRules)
                assertEquals("83367", harness.reminders.getRxcui(med1Id))
                assertEquals("cvx-med-1", migrated.reminderDao().get(med1Id)?.convexId)
                assertEquals("1", harness.eventStore.metaGet(RoomToEventStoreMigrator.META_MIGRATED_ROOM_V4))
                assertEquals(listOf(USER), RoomToEventStoreMigrator.readLegacyUserIds(harness.eventStore))

                val medStopped = assertNotNull(harness.reminders.get(medStoppedId))
                assertFalse(medStopped.active)
                assertEquals("197361", harness.reminders.getRxcui(medStoppedId))

                val task1 = assertNotNull(harness.reminders.get(task1Id))
                assertEquals(Priority.Critical, task1.priority)
                assertEquals(listOf("rehab"), task1.tags)
                assertEquals(task1Schedule, task1.schedule)

                // 3. Verify all 5 instance statuses & deterministic UUIDv5 IDs
                val allInstances = harness.instances.list(InstanceFilter(userId = USER))
                assertEquals(7, allInstances.size)
                assertEquals(
                    setOf(
                        InstanceStatus.Pending,
                        InstanceStatus.Completed,
                        InstanceStatus.Snoozed,
                        InstanceStatus.Skipped,
                        InstanceStatus.Missed,
                    ),
                    allInstances.map { it.status }.toSet(),
                )
                assertEquals(instPendingId, instanceIdFor(med1Id, utcMs(2026, 8, 13, 21)))
                assertEquals(instCompletedId, instanceIdFor(med1Id, utcMs(2026, 8, 12, 21)))
                assertEquals(instSnoozedId, instanceIdFor(med2Id, utcMs(2026, 8, 12, 8)))
                assertEquals(instSkippedId, instanceIdFor(med2Id, utcMs(2026, 8, 11, 8)))
                assertEquals(instMissedId, instanceIdFor(med1Id, utcMs(2026, 8, 11, 9)))
                assertEquals(instTaskCompletedId, instanceIdFor(task1Id, utcMs(2026, 8, 12, 10)))

                val snoozedInst = assertNotNull(harness.instances.get(instSnoozedId))
                assertEquals(InstanceStatus.Snoozed, snoozedInst.status)
                assertEquals(NOW + 2 * HOUR, snoozedInst.snoozedUntil)
                assertEquals(2, snoozedInst.snoozeCount)
                assertEquals("waiting for food", snoozedInst.notes)

                // 4. Verify sync_queue pending & dead_letter entries preserved intact in legacy Room DB
                val pendingQueue = migrated.syncQueueDao().pending()
                val deadQueue = migrated.syncQueueDao().deadLettered()
                assertEquals(2, pendingQueue.size)
                assertEquals(2, deadQueue.size)
                assertEquals(listOf(med2Id, instPendingId), pendingQueue.map { it.entityId })
                assertEquals(1, pendingQueue.first().attempts)
                assertEquals("network timeout", pendingQueue.first().lastError)
                assertEquals(listOf(instSkippedId, task2Id), deadQueue.map { it.entityId })
                assertTrue(deadQueue.all { it.deadLetter && it.attempts == 5 })
                assertTrue(migrated.syncQueueDao().countFor("reminder", task2Id) > 0)

                // 5. Verify NotificationScheduler computes exact medication & task horizons without touching DB
                val activeList = harness.reminders.list(USER)
                val answeredMoments = setOf(med1Id to utcMs(2026, 8, 14, 9))
                val expectedDesired = desiredNotifications(activeList, NOW, ZoneOffset.UTC, answeredMoments, emptyMap())
                val expectedMedIds = expectedDesired.filter { it.tier == Tier.Medication }.map { it.id }.sorted()
                val expectedTaskIds = expectedDesired.filter { it.tier == Tier.Task }.map { it.id }.sorted()

                assertEquals(MAX_MEDICATION_TRIGGERS, expectedMedIds.size)
                assertEquals(MAX_TASK_TRIGGERS, expectedTaskIds.size)
                assertFalse(medicationNotificationId(med1Id, utcMs(2026, 8, 14, 9)) in expectedMedIds)
                assertTrue(medicationNotificationId(med1Id, utcMs(2026, 8, 13, 21)) in expectedMedIds)
                assertTrue(taskNotificationId(task2Id, NOW + 3 * HOUR) in expectedTaskIds)

                harness.scheduler.rescheduleAll(USER)

                assertEquals(expectedMedIds, harness.alarmIds().sorted())
                assertEquals(expectedTaskIds, harness.workIds().sorted())
                assertEquals(preSchedulerSnapshot, snapshotAll(migrated))

                // 6. Verify AdherenceReader & RefillReader work on migrated DB without losing seeded rows
                val adherenceReading = harness.adherence.read(USER, NOW)
                assertEquals(ADHERENCE_PERIOD_DAYS, adherenceReading.stats.daily.size)
                // Only instCompletedId falls inside [period.fromMs, period.toMs]; instCompletedEarlyId
                // is scheduled tomorrow and instTaskCompletedId is a task (excluded from adherence).
                assertEquals(1, adherenceReading.stats.completed)
                assertEquals(1, adherenceReading.stats.snoozed)
                assertEquals(1, adherenceReading.stats.skipped)
                assertTrue(adherenceReading.stats.missed >= 1)

                val refillReading = harness.refills.read(USER, NOW)
                assertEquals(setOf(med1Id, med2Id), refillReading.rows.map { it.medication.id }.toSet())
                assertEquals(listOf("Refill Metformin"), refillReading.raised)
                val metOutlook = assertIs<RefillProjection.RefillOutlook>(
                    refillReading.rows.first { it.medication.id == med2Id }.projection,
                )
                assertTrue(metOutlook.needsRefill)

                // Seeded reminders, instances, and dead-letter queue entries must still exist untouched
                assertEquals(
                    setOf(
                        instPendingId,
                        instCompletedEarlyId,
                        instCompletedId,
                        instSnoozedId,
                        instSkippedId,
                        instMissedId,
                        instTaskCompletedId,
                    ),
                    harness.instances.list(InstanceFilter(userId = USER)).map { it.id }.toSet().intersect(
                        setOf(
                            instPendingId,
                            instCompletedEarlyId,
                            instCompletedId,
                            instSnoozedId,
                            instSkippedId,
                            instMissedId,
                            instTaskCompletedId,
                        ),
                    ),
                )
                assertEquals(listOf(instSkippedId, task2Id), migrated.syncQueueDao().deadLettered().map { it.entityId })

                // 7. Verify migrated EventStore accepts new writes after migration & close cleanly
                val source = harness.watchSources.create(
                    CreateWatchedSourceInput(USER, SourceKind.Email, "clinic@example.org", "Clinic"),
                )
                val notice = harness.notices.create(
                    CreateNoticeInput(USER, SourceKind.Email, "clinic@example.org", "Appointment moved", receivedAt = NOW),
                )
                assertEquals(listOf(source), harness.watchSources.list(USER))
                assertEquals(listOf(notice), harness.notices.list(USER))
                harness.close()
            }
        } finally {
            migrated.close()
            context.deleteDatabase(dbName)
        }
    }

    @Test
    fun `stepwise migration v1 to v2 to v3 to v4 preserves pauses, overrides, and notice_rules`() {
        val dbName = "safe-migration-stepwise.db"
        context.deleteDatabase(dbName)
        val dbFile = context.getDatabasePath(dbName)
        dbFile.parentFile?.mkdirs()

        val pause = PauseWindow(from = NOW + 6 * HOUR, until = NOW + 30 * HOUR)
        val overrideMove = OccurrenceOverride(from = utcMs(2026, 8, 14, 10), to = utcMs(2026, 8, 14, 15), noticeId = "n-step")
        val rule = NoticeRule(SourceKind.Email, "school@example.org", listOf("early", "dismissal"))

        SQLiteDatabase.openOrCreateDatabase(dbFile, null).use { raw ->
            createRawV1Schema(raw)
            insertV1Reminder(
                raw,
                id = "med-step",
                convexId = "cvx-step-med",
                kind = ReminderKind.Medication,
                name = "Lisinopril",
                rxcui = "314076",
                dosage = "10 mg",
                instructions = null,
                scheduleJson = serializeScheduleTimes(dailyTimes(listOf("08:00"))).toString(),
                priority = Priority.High,
                tags = listOf("bp"),
                pillsRemaining = 20.0,
                pillsPerDose = 1.0,
                refillReminderDays = 5,
                caregiverIds = emptyList(),
                active = true,
                createdAt = NOW - 5 * DAY,
                updatedAt = NOW - DAY,
                syncStatus = SyncStatus.SYNCED,
            )
            insertV1Reminder(
                raw,
                id = "task-step",
                convexId = "cvx-step-task",
                kind = ReminderKind.Task,
                name = "School Pickup",
                rxcui = null,
                dosage = null,
                instructions = null,
                scheduleJson = serializeScheduleTimes(dailyTimes(listOf("10:00"))).toString(),
                priority = Priority.Normal,
                tags = emptyList(),
                pillsRemaining = null,
                pillsPerDose = null,
                refillReminderDays = null,
                caregiverIds = emptyList(),
                active = true,
                createdAt = NOW - 5 * DAY,
                updatedAt = NOW - DAY,
                syncStatus = SyncStatus.SYNCED,
            )
        }

        fun upgradeTo(
            targetVersion: Int,
            migrate: (SupportSQLiteDatabase, Int, Int) -> Unit,
            afterUpgrade: (SupportSQLiteDatabase) -> Unit,
        ) {
            val helper =
                FrameworkSQLiteOpenHelperFactory().create(
                    SupportSQLiteOpenHelper.Configuration.builder(context)
                        .name(dbName)
                        .callback(
                            object : SupportSQLiteOpenHelper.Callback(targetVersion) {
                                override fun onCreate(db: SupportSQLiteDatabase) = error("unexpected onCreate")
                                override fun onUpgrade(db: SupportSQLiteDatabase, oldVersion: Int, newVersion: Int) =
                                    migrate(db, oldVersion, newVersion)
                            },
                        )
                        .build(),
                )
            helper.use {
                afterUpgrade(it.writableDatabase)
            }
        }

        // Step 1 -> 2: apply MIGRATION_1_2 and write pauses
        upgradeTo(
            targetVersion = 2,
            migrate = { db, oldVersion, newVersion ->
                assertEquals(1, oldVersion)
                assertEquals(2, newVersion)
                TaskRxDatabase.MIGRATION_1_2.migrate(db)
            },
        ) { db ->
            assertEquals(2, db.version)
            db.execSQL("UPDATE reminders SET pauses = ? WHERE id = ?", arrayOf<Any>(pausesToJson(listOf(pause)).toString(), "med-step"))
        }

        // Step 2 -> 3: apply MIGRATION_2_3 and write overrides while checking pauses survived
        upgradeTo(
            targetVersion = 3,
            migrate = { db, oldVersion, newVersion ->
                assertEquals(2, oldVersion)
                assertEquals(3, newVersion)
                TaskRxDatabase.MIGRATION_2_3.migrate(db)
            },
        ) { db ->
            assertEquals(3, db.version)
            db.execSQL("UPDATE reminders SET overrides = ? WHERE id = ?", arrayOf<Any>(overridesToJson(listOf(overrideMove)).toString(), "task-step"))
        }

        // Step 3 -> 4: apply MIGRATION_3_4 and write notice_rules
        upgradeTo(
            targetVersion = 4,
            migrate = { db, oldVersion, newVersion ->
                assertEquals(3, oldVersion)
                assertEquals(4, newVersion)
                TaskRxDatabase.MIGRATION_3_4.migrate(db)
            },
        ) { db ->
            assertEquals(4, db.version)
            db.execSQL("UPDATE reminders SET notice_rules = ? WHERE id = ?", arrayOf<Any>(noticeRulesToJson(listOf(rule)).toString(), "task-step"))
        }

        val roomDb = openRoom(dbName)
        val eventStore = EventStore.openInMemory(RecoveryKeys.generate(), "stepwise-device")
        try {
            runBlocking {
                val report = RoomToEventStoreMigrator(dbFile, { roomDb }, eventStore, { NOW }).migrateFromDatabase(roomDb)
                assertEquals(2, report.report.remindersImported)
                val reminders = RemindersRepository(eventStore, clock = { NOW })
                val med = assertNotNull(reminders.get("med-step"))
                val task = assertNotNull(reminders.get("task-step"))
                assertEquals(listOf(pause), med.pauses)
                assertEquals(emptyList(), med.overrides)
                assertEquals(emptyList(), med.noticeRules)
                assertEquals(listOf(overrideMove), task.overrides)
                assertEquals(listOf(rule), task.noticeRules)
                assertEquals(emptyList(), task.pauses)
            }
        } finally {
            eventStore.close()
            roomDb.close()
            context.deleteDatabase(dbName)
        }
    }

    @Test
    fun `direct v4 raw sqlite database preserves all entities, arrays, UUIDv5 IDs, queue, and horizons`() {
        val dbName = "safe-migration-direct-v4.db"
        context.deleteDatabase(dbName)
        val dbFile = context.getDatabasePath(dbName)
        dbFile.parentFile?.mkdirs()

        val med1Id = "v4-med-1"
        val med2Id = "v4-med-2"
        val medPrnId = "v4-med-prn"
        val task1Id = "v4-task-1"
        val task2Id = "v4-task-2"

        val med1Pause = PauseWindow(from = utcMs(2026, 8, 14, 0), until = utcMs(2026, 8, 15, 0))
        val med1Schedule = dailyTimes(listOf("09:00", "21:00"))
        val med2Schedule = weeklyTimes(listOf(1, 3, 5), listOf("08:00"))
        val medPrnSchedule = asNeededTimes(minGapMinutes = 240, maxPer24h = 4)

        val task1Override =
            OccurrenceOverride(
                from = utcMs(2026, 8, 14, 10),
                to = utcMs(2026, 8, 14, 16),
                noticeId = "v4-notice-applied",
            )
        val task1Rule = NoticeRule(SourceKind.Email, "waste@city.example", listOf("bins", "collection"))
        val task2Rule = NoticeRule(SourceKind.App, "com.example.mail", emptyList())
        val task1Schedule = dailyTimes(listOf("10:00"))
        val task2Schedule = onceTimes(NOW + 4 * HOUR)

        val instMedPendingId: String
        val instMedEarlyId: String
        val instMedCompletedId: String
        val instMedSnoozedId: String
        val instMedSkippedId: String
        val instMedMissedId: String
        val instTaskSnoozedId: String
        val instTaskCompletedId: String

        SQLiteDatabase.openOrCreateDatabase(dbFile, null).use { raw ->
            createRawV4Schema(raw)

            insertV4Reminder(
                raw,
                id = med1Id,
                convexId = "cvx-v4-med-1",
                kind = ReminderKind.Medication,
                name = "Atorvastatin",
                rxcui = "83367",
                dosage = "20 mg",
                instructions = "Take at night",
                scheduleJson = serializeScheduleTimes(med1Schedule).toString(),
                priority = Priority.High,
                tags = listOf("heart", "lipids"),
                pillsRemaining = 40.0,
                pillsPerDose = 1.0,
                refillReminderDays = 7,
                caregiverIds = listOf("cg-1"),
                active = true,
                createdAt = NOW - 10 * DAY,
                updatedAt = NOW - HOUR,
                syncStatus = SyncStatus.SYNCED,
                pauses = listOf(med1Pause),
                overrides = emptyList(),
                noticeRules = emptyList(),
            )
            insertV4Reminder(
                raw,
                id = med2Id,
                convexId = null,
                kind = ReminderKind.Medication,
                name = "Warfarin",
                rxcui = "11289",
                dosage = "5 mg",
                instructions = "Same time daily",
                scheduleJson = serializeScheduleTimes(med2Schedule).toString(),
                priority = Priority.Critical,
                tags = listOf("blood-thinner"),
                pillsRemaining = 1.0,
                pillsPerDose = 1.0,
                refillReminderDays = 7,
                caregiverIds = emptyList(),
                active = true,
                createdAt = NOW - 10 * DAY,
                updatedAt = NOW - 2 * HOUR,
                syncStatus = SyncStatus.PENDING,
                pauses = emptyList(),
                overrides = emptyList(),
                noticeRules = emptyList(),
            )
            insertV4Reminder(
                raw,
                id = medPrnId,
                convexId = "cvx-v4-med-prn",
                kind = ReminderKind.Medication,
                name = "Ibuprofen",
                rxcui = "5640",
                dosage = "400 mg",
                instructions = "As needed for pain",
                scheduleJson = serializeScheduleTimes(medPrnSchedule).toString(),
                priority = Priority.Low,
                tags = listOf("pain"),
                pillsRemaining = 24.0,
                pillsPerDose = 1.0,
                refillReminderDays = 3,
                caregiverIds = emptyList(),
                active = true,
                createdAt = NOW - 10 * DAY,
                updatedAt = NOW - DAY,
                syncStatus = SyncStatus.SYNCED,
                pauses = emptyList(),
                overrides = emptyList(),
                noticeRules = emptyList(),
            )
            insertV4Reminder(
                raw,
                id = task1Id,
                convexId = "cvx-v4-task-1",
                kind = ReminderKind.Task,
                name = "Put out bins",
                rxcui = null,
                dosage = null,
                instructions = "Recycling and compost",
                scheduleJson = serializeScheduleTimes(task1Schedule).toString(),
                priority = Priority.High,
                tags = listOf("home"),
                pillsRemaining = null,
                pillsPerDose = null,
                refillReminderDays = null,
                caregiverIds = emptyList(),
                active = true,
                createdAt = NOW - 10 * DAY,
                updatedAt = NOW - 30 * 60_000L,
                syncStatus = SyncStatus.SYNCED,
                pauses = emptyList(),
                overrides = listOf(task1Override),
                noticeRules = listOf(task1Rule),
            )
            insertV4Reminder(
                raw,
                id = task2Id,
                convexId = null,
                kind = ReminderKind.Task,
                name = "Mail insurance form",
                rxcui = null,
                dosage = null,
                instructions = null,
                scheduleJson = serializeScheduleTimes(task2Schedule).toString(),
                priority = Priority.Normal,
                tags = listOf("admin"),
                pillsRemaining = null,
                pillsPerDose = null,
                refillReminderDays = null,
                caregiverIds = emptyList(),
                active = true,
                createdAt = NOW - 3 * DAY,
                updatedAt = NOW - HOUR,
                syncStatus = SyncStatus.ERROR,
                pauses = emptyList(),
                overrides = emptyList(),
                noticeRules = listOf(task2Rule),
            )

            // Instances across all 5 statuses
            instMedPendingId =
                insertInstance(
                    raw,
                    reminderId = med1Id,
                    convexId = null,
                    kind = ReminderKind.Medication,
                    scheduledTime = utcMs(2026, 8, 13, 21),
                    status = InstanceStatus.Pending,
                    syncStatus = SyncStatus.PENDING,
                )
            instMedEarlyId =
                insertInstance(
                    raw,
                    reminderId = med1Id,
                    convexId = "cvx-v4-early",
                    kind = ReminderKind.Medication,
                    scheduledTime = utcMs(2026, 8, 15, 9),
                    status = InstanceStatus.Completed,
                    completedAt = NOW - 10 * 60_000L,
                    syncStatus = SyncStatus.SYNCED,
                )
            instMedCompletedId =
                insertInstance(
                    raw,
                    reminderId = med1Id,
                    convexId = "cvx-v4-inst-1",
                    kind = ReminderKind.Medication,
                    scheduledTime = utcMs(2026, 8, 12, 21),
                    status = InstanceStatus.Completed,
                    completedAt = utcMs(2026, 8, 12, 21, 5),
                    notes = "taken with water",
                    syncStatus = SyncStatus.SYNCED,
                )
            instMedSnoozedId =
                insertInstance(
                    raw,
                    reminderId = med1Id,
                    convexId = "cvx-v4-inst-2",
                    kind = ReminderKind.Medication,
                    scheduledTime = utcMs(2026, 8, 12, 9),
                    status = InstanceStatus.Snoozed,
                    snoozedUntil = NOW + 3 * HOUR,
                    snoozeCount = 1,
                    syncStatus = SyncStatus.PENDING,
                )
            instMedSkippedId =
                insertInstance(
                    raw,
                    reminderId = med2Id,
                    convexId = "cvx-v4-inst-3",
                    kind = ReminderKind.Medication,
                    scheduledTime = utcMs(2026, 8, 12, 8),
                    status = InstanceStatus.Skipped,
                    notes = "INR high",
                    syncStatus = SyncStatus.ERROR,
                )
            instMedMissedId =
                insertInstance(
                    raw,
                    reminderId = med1Id,
                    convexId = "cvx-v4-inst-4",
                    kind = ReminderKind.Medication,
                    scheduledTime = utcMs(2026, 8, 11, 9),
                    status = InstanceStatus.Missed,
                    syncStatus = SyncStatus.SYNCED,
                )
            instTaskSnoozedId =
                insertInstance(
                    raw,
                    reminderId = task2Id,
                    convexId = null,
                    kind = ReminderKind.Task,
                    scheduledTime = NOW + 4 * HOUR,
                    status = InstanceStatus.Snoozed,
                    snoozedUntil = NOW + 6 * HOUR,
                    snoozeCount = 1,
                    syncStatus = SyncStatus.PENDING,
                )
            instTaskCompletedId =
                insertInstance(
                    raw,
                    reminderId = task1Id,
                    convexId = "cvx-v4-inst-5",
                    kind = ReminderKind.Task,
                    scheduledTime = utcMs(2026, 8, 12, 10),
                    status = InstanceStatus.Completed,
                    completedAt = utcMs(2026, 8, 12, 10, 5),
                    syncStatus = SyncStatus.SYNCED,
                )

            // Sync queue (pending & dead_letter = 1)
            insertSyncQueue(
                raw,
                entityType = "reminder",
                entityId = med2Id,
                operation = "create",
                payload = """{"localId":"$med2Id","name":"Warfarin"}""",
                attempts = 2,
                lastError = "offline",
                createdAt = NOW - 2 * HOUR,
                deadLetter = false,
            )
            insertSyncQueue(
                raw,
                entityType = "notice",
                entityId = "v4-notice-none",
                operation = "create",
                payload = """{"localId":"v4-notice-none","title":"Holiday schedule"}""",
                attempts = 0,
                lastError = null,
                createdAt = NOW - HOUR,
                deadLetter = false,
            )
            insertSyncQueue(
                raw,
                entityType = "reminder",
                entityId = task2Id,
                operation = "create",
                payload = """{"localId":"$task2Id","name":"Mail insurance form"}""",
                attempts = 5,
                lastError = "HTTP 400 invalid schema",
                createdAt = NOW - 3 * HOUR,
                deadLetter = true,
            )
            insertSyncQueue(
                raw,
                entityType = "reminder_instance",
                entityId = instMedSkippedId,
                operation = "update",
                payload = """{"localId":"$instMedSkippedId","status":"skipped"}""",
                attempts = 5,
                lastError = "HTTP 422 rejected",
                createdAt = NOW - DAY,
                deadLetter = true,
            )

            // Notices
            insertNotice(
                raw,
                id = "v4-notice-none",
                convexId = null,
                sourceKind = SourceKind.Email,
                sourceValue = "waste@city.example",
                title = "Holiday collection",
                sentence = "Bins collected Friday 14 Aug at 16:00.",
                receivedAt = NOW - HOUR,
                externalId = "jmap-101",
                resolution = NoticeResolution.None,
                resolvedAt = null,
                createdAt = NOW - HOUR,
                updatedAt = NOW - HOUR,
                syncStatus = SyncStatus.PENDING,
            )
            insertNotice(
                raw,
                id = "v4-notice-applied",
                convexId = "cvx-notice-1",
                sourceKind = SourceKind.Email,
                sourceValue = "waste@city.example",
                title = "Schedule change",
                sentence = "Pickup moved to 16:00 on Aug 14.",
                receivedAt = NOW - 4 * HOUR,
                externalId = "jmap-100",
                resolution = NoticeResolution.Applied,
                resolvedAt = NOW - 3 * HOUR,
                createdAt = NOW - 4 * HOUR,
                updatedAt = NOW - 3 * HOUR,
                syncStatus = SyncStatus.SYNCED,
            )
            insertNotice(
                raw,
                id = "v4-notice-dismissed",
                convexId = "cvx-notice-2",
                sourceKind = SourceKind.Share,
                sourceValue = "share",
                title = "Shared flyer",
                sentence = null,
                receivedAt = NOW - DAY,
                externalId = null,
                resolution = NoticeResolution.Dismissed,
                resolvedAt = NOW - 12 * HOUR,
                createdAt = NOW - DAY,
                updatedAt = NOW - 12 * HOUR,
                syncStatus = SyncStatus.SYNCED,
            )

            // Watch sources
            insertWatchSource(
                raw,
                id = "ws-email",
                convexId = "cvx-ws-1",
                kind = SourceKind.Email,
                value = "waste@city.example",
                label = "City Waste",
                createdAt = NOW - 15 * DAY,
                updatedAt = NOW - 15 * DAY,
                syncStatus = SyncStatus.SYNCED,
            )
            insertWatchSource(
                raw,
                id = "ws-app",
                convexId = null,
                kind = SourceKind.App,
                value = "com.example.mail",
                label = "Mail App",
                createdAt = NOW - 5 * DAY,
                updatedAt = NOW - 5 * DAY,
                syncStatus = SyncStatus.PENDING,
            )
        }

        val db = openRoom(dbName)
        try {
            runBlocking {
                assertEquals(4, dbVersion(db))
                val harness = SchedulerHarness(db, NOW)
                val preSnapshot = snapshotAll(db)

                // Zero dropped rows across all 5 tables
                assertEquals(5, preSnapshot.reminders.size)
                assertEquals(8, preSnapshot.instances.size)
                assertEquals(4, preSnapshot.syncQueue.size)
                assertEquals(3, preSnapshot.notices.size)
                assertEquals(2, preSnapshot.watchSources.size)

                // Reminders with pauses, overrides, notice_rules, rxcui, supply fields intact
                val med1 = assertNotNull(harness.reminders.get(med1Id))
                assertEquals(listOf(med1Pause), med1.pauses)
                assertEquals("83367", harness.reminders.getRxcui(med1Id))
                assertEquals(40.0, med1.pillsRemaining)
                assertEquals(1.0, med1.pillsPerDose)
                assertEquals(7, med1.refillReminderDays)
                assertEquals(listOf("heart", "lipids"), med1.tags)
                assertEquals(listOf("cg-1"), med1.caregiverIds)

                val task1 = assertNotNull(harness.reminders.get(task1Id))
                assertEquals(listOf(task1Override), task1.overrides)
                assertEquals(listOf(task1Rule), task1.noticeRules)
                assertEquals(listOf("home"), task1.tags)

                val task2 = assertNotNull(harness.reminders.get(task2Id))
                assertEquals(listOf(task2Rule), task2.noticeRules)

                // All 5 instance statuses & UUIDv5 IDs intact
                val instances = harness.instances.list(InstanceFilter(userId = USER))
                assertEquals(8, instances.size)
                assertEquals(
                    setOf(
                        InstanceStatus.Pending,
                        InstanceStatus.Completed,
                        InstanceStatus.Snoozed,
                        InstanceStatus.Skipped,
                        InstanceStatus.Missed,
                    ),
                    instances.map { it.status }.toSet(),
                )
                assertEquals(instMedPendingId, instanceIdFor(med1Id, utcMs(2026, 8, 13, 21)))
                assertEquals(instMedEarlyId, instanceIdFor(med1Id, utcMs(2026, 8, 15, 9)))
                assertEquals(instMedCompletedId, instanceIdFor(med1Id, utcMs(2026, 8, 12, 21)))
                assertEquals(instMedSnoozedId, instanceIdFor(med1Id, utcMs(2026, 8, 12, 9)))
                assertEquals(instMedSkippedId, instanceIdFor(med2Id, utcMs(2026, 8, 12, 8)))
                assertEquals(instMedMissedId, instanceIdFor(med1Id, utcMs(2026, 8, 11, 9)))
                assertEquals(instTaskSnoozedId, instanceIdFor(task2Id, NOW + 4 * HOUR))
                assertEquals(instTaskCompletedId, instanceIdFor(task1Id, utcMs(2026, 8, 12, 10)))

                // Sync queue & dead letters remain untouched inside legacy Room DB
                assertEquals(2, db.syncQueueDao().pending().size)
                assertEquals(2, db.syncQueueDao().deadLettered().size)
                assertEquals(listOf(instMedSkippedId, task2Id), db.syncQueueDao().deadLettered().map { it.entityId })
                assertEquals(5, harness.migrationResult.report.remindersImported)
                assertEquals(8, harness.migrationResult.report.instancesImported)
                assertEquals(3, harness.migrationResult.report.noticesImported)
                assertEquals(2, harness.migrationResult.report.watchSourcesImported)
                assertTrue(dbFile.exists(), "Legacy taskrx.db must never be deleted during migration")

                // Notices & watch sources intact
                assertEquals(1, harness.notices.unresolvedCount(USER))
                assertEquals(
                    Notice(
                        id = "v4-notice-none",
                        userId = USER,
                        sourceKind = SourceKind.Email,
                        sourceValue = "waste@city.example",
                        title = "Holiday collection",
                        sentence = "Bins collected Friday 14 Aug at 16:00.",
                        receivedAt = NOW - HOUR,
                        externalId = "jmap-101",
                        resolution = NoticeResolution.None,
                        resolvedAt = null,
                        createdAt = NOW - HOUR,
                        updatedAt = NOW - HOUR,
                    ),
                    harness.notices.findByExternalId(USER, "jmap-101"),
                )
                assertEquals(
                    listOf(
                        WatchedSource(
                            id = "ws-email",
                            userId = USER,
                            kind = SourceKind.Email,
                            value = "waste@city.example",
                            label = "City Waste",
                            createdAt = NOW - 15 * DAY,
                            updatedAt = NOW - 15 * DAY,
                        ),
                        WatchedSource(
                            id = "ws-app",
                            userId = USER,
                            kind = SourceKind.App,
                            value = "com.example.mail",
                            label = "Mail App",
                            createdAt = NOW - 5 * DAY,
                            updatedAt = NOW - 5 * DAY,
                        ),
                    ),
                    harness.watchSources.list(USER),
                )

                // Verify NotificationScheduler computes exact medication/task horizons
                val activeReminders = harness.reminders.list(USER)
                val medHorizon = selectMedicationHorizon(activeReminders, NOW, MAX_MEDICATION_TRIGGERS, ZoneOffset.UTC)
                val taskHorizon = selectTaskHorizon(activeReminders, NOW, MAX_TASK_TRIGGERS, ZoneOffset.UTC)

                // Pause on med1 suppresses 2026-08-14 09:00 & 21:00; override on task1 moves 10:00 -> 16:00
                assertFalse(medHorizon.any { it.reminderId == med1Id && it.fireAt == utcMs(2026, 8, 14, 9) })
                assertFalse(medHorizon.any { it.reminderId == med1Id && it.fireAt == utcMs(2026, 8, 14, 21) })
                assertTrue(taskHorizon.any { it.reminderId == task1Id && it.fireAt == utcMs(2026, 8, 14, 16) })
                assertFalse(taskHorizon.any { it.reminderId == task1Id && it.fireAt == utcMs(2026, 8, 14, 10) })

                val suppressedMoments =
                    setOf(
                        med1Id to utcMs(2026, 8, 15, 9), // completed early
                        task2Id to (NOW + 4 * HOUR), // future snoozed task
                    )
                val expectedDesired = desiredNotifications(activeReminders, NOW, ZoneOffset.UTC, suppressedMoments, emptyMap())
                val expectedMedIds = expectedDesired.filter { it.tier == Tier.Medication }.map { it.id }.sorted()
                val expectedTaskIds = expectedDesired.filter { it.tier == Tier.Task }.map { it.id }.sorted()

                harness.scheduler.rescheduleAll(USER)

                assertEquals(expectedMedIds, harness.alarmIds().sorted())
                assertEquals(expectedTaskIds, harness.workIds().sorted())
                // Scheduler must not touch or drop any database rows
                assertEquals(preSnapshot, snapshotAll(db))

                // Adherence & Refill verification
                val period = adherencePeriod(NOW, ADHERENCE_PERIOD_DAYS, ZoneOffset.UTC)
                assertTrue(period.fromMs < period.toMs)
                val adherenceReading = harness.adherence.read(USER, NOW)
                assertTrue(adherenceReading.stats.completed >= 1)
                assertTrue(adherenceReading.stats.snoozed >= 1)
                assertTrue(adherenceReading.stats.skipped >= 1)
                assertTrue(adherenceReading.stats.missed >= 1)

                val refillReading = harness.refills.read(USER, NOW)
                assertEquals(listOf("Refill Warfarin"), refillReading.raised)
                assertEquals(setOf(med1Id, med2Id, medPrnId), refillReading.rows.map { it.medication.id }.toSet())
                // Legacy Room DB and all EventStore entities survive intact; zero pill double-deduction
                assertEquals(40.0, harness.reminders.get(med1Id)!!.pillsRemaining)
                assertEquals(2, db.syncQueueDao().deadLettered().size)
                assertEquals(3, harness.notices.list(USER).size)
                assertEquals(2, harness.watchSources.list(USER).size)
                assertTrue(dbFile.exists())

                // Completing a brand-new post-migration dose spends once (40.0 -> 39.0) cleanly
                val newDose = harness.instances.create(
                    CreateReminderInstanceInput(
                        userId = USER,
                        reminderId = med1Id,
                        reminderKind = ReminderKind.Medication,
                        scheduledTime = NOW + 60_000,
                    ),
                )
                harness.instances.markCompleted(newDose.id, NOW + 60_000)
                assertEquals(39.0, harness.reminders.get(med1Id)!!.pillsRemaining)
                harness.close()
            }
        } finally {
            db.close()
            context.deleteDatabase(dbName)
        }
    }
}

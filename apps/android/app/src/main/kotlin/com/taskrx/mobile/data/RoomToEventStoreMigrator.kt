package com.taskrx.mobile.data

import android.content.Context
import com.taskrx.core.events.EventImportReport
import com.taskrx.core.events.EventStore
import com.taskrx.mobile.Session
import com.taskrx.mobile.data.db.NoticeEntity
import com.taskrx.mobile.data.db.ReminderEntity
import com.taskrx.mobile.data.db.ReminderInstanceEntity
import com.taskrx.mobile.data.db.TaskRxDatabase
import com.taskrx.mobile.data.db.WatchedSourceEntity
import java.io.File
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * Non-destructive one-time migration from legacy Room (`taskrx.db` v1/v2/v3/v4) into the encrypted
 * [EventStore] log.
 *
 * Opening `taskrx.db` via [TaskRxDatabase.open] automatically runs Room's v1->v4 schema migrations
 * so upgrades from any historical version preserve every row before exporting a deterministic
 * `LegacySnapshot` into [EventStore.importLegacySnapshotJson]. `taskrx.db` is never deleted.
 */
class RoomToEventStoreMigrator(
    private val dbFile: File,
    private val openDatabase: () -> TaskRxDatabase,
    private val eventStore: EventStore,
    private val clock: () -> Long = System::currentTimeMillis,
) {
    constructor(
        context: Context,
        eventStore: EventStore,
        clock: () -> Long = System::currentTimeMillis,
    ) : this(
        dbFile = context.getDatabasePath(TaskRxDatabase.FILE_NAME),
        openDatabase = { TaskRxDatabase.open(context) },
        eventStore = eventStore,
        clock = clock,
    )

    sealed interface Result {
        data object AlreadyMigrated : Result

        data object NoLegacyDatabase : Result

        data class Migrated(
            val report: EventImportReport,
            val legacyUserIds: List<String>,
        ) : Result
    }

    suspend fun migrateIfNeeded(): Result {
        if (eventStore.metaGet(META_MIGRATED_ROOM_V4) == "1") {
            return Result.AlreadyMigrated
        }
        if (!dbFile.exists()) {
            return Result.NoLegacyDatabase
        }
        val db = openDatabase()
        return try {
            migrateFromDatabase(db)
        } finally {
            db.close()
        }
    }

    suspend fun migrateFromDatabase(db: TaskRxDatabase): Result.Migrated {
        val reminders = db.reminderDao().all()
        val instances = db.reminderInstanceDao().all()
        val notices = db.noticeDao().all()
        val watchSources = db.watchedSourceDao().all()

        val legacyUserIds =
            (reminders.map { it.userId } +
                instances.map { it.userId } +
                notices.map { it.userId } +
                watchSources.map { it.userId })
                .filter { it.isNotBlank() && it != Session.LOCAL_USER_ID }
                .distinct()
                .sorted()

        val snapshotJson = buildSnapshotJson(reminders, instances, notices, watchSources).toString()
        val report = eventStore.importLegacySnapshotJson(snapshotJson, clock())

        verifyImportedCounts(
            report = report,
            reminders = reminders,
            instances = instances,
            notices = notices,
            watchSources = watchSources,
        )

        if (legacyUserIds.isNotEmpty()) {
            val merged = (readLegacyUserIds(eventStore) + legacyUserIds).distinct().sorted()
            eventStore.metaSet(META_LEGACY_ROOM_USER_IDS, JSON.encodeToString(merged))
        }
        eventStore.metaSet(META_MIGRATED_ROOM_V4, "1")
        return Result.Migrated(report = report, legacyUserIds = legacyUserIds)
    }

    private fun verifyImportedCounts(
        report: EventImportReport,
        reminders: List<ReminderEntity>,
        instances: List<ReminderInstanceEntity>,
        notices: List<NoticeEntity>,
        watchSources: List<WatchedSourceEntity>,
    ) {
        val exactMatch =
            report.remindersImported == reminders.size &&
                report.instancesImported == instances.size &&
                report.noticesImported == notices.size &&
                report.watchSourcesImported == watchSources.size
        if (exactMatch) return

        val allProjected =
            reminders.all { eventStore.getReminder(it.id) != null } &&
                instances.all { eventStore.getInstance(it.id) != null } &&
                notices.all { eventStore.getNotice(it.id) != null } &&
                watchSources.all { eventStore.getWatchSource(it.id) != null }
        check(allProjected) {
            "Room->EventStore migration count mismatch: report=$report " +
                "expected=(${reminders.size}, ${instances.size}, ${notices.size}, ${watchSources.size})"
        }
    }

    companion object {
        const val META_MIGRATED_ROOM_V4 = "migrated_room_v4"
        const val META_LEGACY_ROOM_USER_IDS = "legacy_room_user_ids"
        private val JSON = Json { ignoreUnknownKeys = true }

        fun readLegacyUserIds(eventStore: EventStore): List<String> {
            val raw = eventStore.metaGet(META_LEGACY_ROOM_USER_IDS) ?: return emptyList()
            return runCatching { JSON.decodeFromString<List<String>>(raw) }
                .getOrDefault(emptyList())
                .filter { it.isNotBlank() && it != Session.LOCAL_USER_ID }
                .distinct()
        }

        internal fun buildSnapshotJson(
            reminders: List<ReminderEntity>,
            instances: List<ReminderInstanceEntity>,
            notices: List<NoticeEntity>,
            watchSources: List<WatchedSourceEntity>,
        ): JsonObject =
            buildJsonObject {
                put("reminders", remindersJson(reminders))
                put("instances", instancesJson(instances))
                put("notices", noticesJson(notices))
                put("watchSources", watchSourcesJson(watchSources))
            }

        private fun remindersJson(rows: List<ReminderEntity>): JsonArray =
            buildJsonArray {
                for (r in rows) {
                    add(
                        buildJsonObject {
                            put("id", r.id)
                            put("userId", r.userId)
                            put("kind", r.kind)
                            put("name", r.name)
                            put("rxcui", r.rxcui)
                            put("dosage", r.dosage)
                            put("instructions", r.instructions)
                            put("schedule", r.schedule)
                            put("priority", r.priority)
                            put("tags", r.tags)
                            put("pillsRemaining", r.pillsRemaining)
                            put("pillsPerDose", r.pillsPerDose)
                            put("refillReminderDays", r.refillReminderDays)
                            put("caregiverIds", r.caregiverIds)
                            put("active", r.active)
                            put("createdAt", r.createdAt)
                            put("updatedAt", r.updatedAt)
                            put("pauses", r.pauses)
                            put("overrides", r.overrides)
                            put("noticeRules", r.noticeRules)
                        },
                    )
                }
            }

        private fun instancesJson(rows: List<ReminderInstanceEntity>): JsonArray =
            buildJsonArray {
                for (i in rows) {
                    add(
                        buildJsonObject {
                            put("id", i.id)
                            put("reminderId", i.reminderId)
                            put("userId", i.userId)
                            put("reminderKind", i.reminderKind)
                            put("scheduledTime", i.scheduledTime)
                            put("status", i.status)
                            put("completedAt", i.completedAt)
                            put("snoozedUntil", i.snoozedUntil)
                            put("snoozeCount", i.snoozeCount)
                            put("notes", i.notes)
                            put("createdAt", i.createdAt)
                            put("updatedAt", i.updatedAt)
                        },
                    )
                }
            }

        private fun noticesJson(rows: List<NoticeEntity>): JsonArray =
            buildJsonArray {
                for (n in rows) {
                    add(
                        buildJsonObject {
                            put("id", n.id)
                            put("userId", n.userId)
                            put("sourceKind", n.sourceKind)
                            put("sourceValue", n.sourceValue)
                            put("title", n.title)
                            put("sentence", n.sentence)
                            put("receivedAt", n.receivedAt)
                            put("externalId", n.externalId)
                            put("resolution", n.resolution)
                            put("resolvedAt", n.resolvedAt)
                            put("createdAt", n.createdAt)
                            put("updatedAt", n.updatedAt)
                        },
                    )
                }
            }

        private fun watchSourcesJson(rows: List<WatchedSourceEntity>): JsonArray =
            buildJsonArray {
                for (w in rows) {
                    add(
                        buildJsonObject {
                            put("id", w.id)
                            put("userId", w.userId)
                            put("kind", w.kind)
                            put("value", w.value)
                            put("label", w.label)
                            put("createdAt", w.createdAt)
                            put("updatedAt", w.updatedAt)
                        },
                    )
                }
            }
    }
}

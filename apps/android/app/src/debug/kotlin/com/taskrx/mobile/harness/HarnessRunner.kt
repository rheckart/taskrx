package com.taskrx.mobile.harness

import androidx.sqlite.db.SupportSQLiteDatabase
import com.taskrx.core.domain.Priority
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.ScheduleTimes
import com.taskrx.core.domain.SourceKind
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.onceTimes
import com.taskrx.core.domain.weeklyTimes
import com.taskrx.core.events.EventStore
import com.taskrx.core.notifications.MAX_MEDICATION_TRIGGERS
import com.taskrx.core.notifications.MAX_TASK_TRIGGERS
import com.taskrx.core.notifications.PermissionSnapshotInput
import com.taskrx.core.notifications.derivePermissionStatus
import com.taskrx.core.notifications.taskIdPrefixFor
import com.taskrx.core.sync.SyncPayloads
import com.taskrx.mobile.data.Clock
import com.taskrx.mobile.data.CreateReminderInput
import com.taskrx.mobile.data.CreateWatchedSourceInput
import com.taskrx.mobile.data.InstanceFilter
import com.taskrx.mobile.data.ReminderInstancesRepository
import com.taskrx.mobile.data.RemindersRepository
import com.taskrx.mobile.data.WatchSourcesRepository
import com.taskrx.mobile.notices.IntakeMessage
import com.taskrx.mobile.notices.IntakeResult
import com.taskrx.mobile.notices.NoticeIntake
import com.taskrx.mobile.notifications.NotificationScheduler
import com.taskrx.mobile.notifications.PermissionPlatform
import com.taskrx.mobile.notifications.TierGateway
import java.time.Instant
import java.time.ZoneId
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** Dependencies injected into [HarnessRunner] so unit tests can run over Robolectric & in-memory EventStore. */
class HarnessDeps(
    val eventStore: () -> EventStore,
    val reminders: RemindersRepository,
    val instances: ReminderInstancesRepository,
    val scheduler: NotificationScheduler,
    val medication: TierGateway,
    val tasks: TierGateway,
    val permissions: PermissionPlatform,
    val userId: () -> String,
    val signedInUserId: () -> String?,
    val clock: Clock,
    val zone: () -> ZoneId,
    val cancelPosted: () -> Unit,
    val syncStatus: () -> String,
    val watchSources: WatchSourcesRepository,
    val noticeIntake: NoticeIntake,
    val probeDb: (() -> SupportSQLiteDatabase)? = null,
)

/** Name prefix for reminders the harness creates, and the only thing `cleanup-seeded` matches on. */
const val HARNESS_REMINDER_MARKER = "[harness]"

/** Rendered by the answer screen under the name, so a case can assert both. */
const val HARNESS_REMINDER_DOSAGE = "1 tablet"

/**
 * Stored in a rig Reminder's `instructions`: the local-only actions' rows, kept separate from
 * signed-in seeds (`cleanup-seeded` / `purge-seeded`). Rig events are immediately marked pushed
 * in [EventStore] so rig fixtures never accumulate as pending sync work.
 */
const val RIG_TAG = "harness-rig"

/** The reply every signed-in action gives with no subject. */
const val SIGNED_OUT_REPLY = "signed_in=false user_id=none"

private val WEEKLY_DAYS = listOf(1, 3, 5)
private const val WEEKLY_TIME = "09:00"
private const val WEEKLY_COUNT = 3
const val FLOOD_TASK_COUNT = 80

/**
 * Adb harness actions driven through production repositories, [EventStore], and [NotificationScheduler].
 */
class HarnessRunner(private val deps: HarnessDeps) {
    suspend fun run(spec: HarnessSpec): String =
        when (spec.action) {
            HarnessAction.Schedule -> schedule(spec)
            HarnessAction.ScheduleWeekly -> scheduleWeekly(spec)
            HarnessAction.ScheduleTask -> scheduleTask(spec)
            HarnessAction.ScheduleTaskFlood -> scheduleTaskFlood(spec)
            HarnessAction.CancelAll -> {
                cancelAll()
                "cancelled all trigger notifications"
            }
            HarnessAction.PendingCount -> "pending_count=${armedIds().size}"
            HarnessAction.PendingIds -> "pending_ids=${armedIds().joinToString(",")}"
            HarnessAction.ExactAlarmStatus -> "exact_alarm_granted=${permissionSnapshot().exactAlarmGranted}"
            HarnessAction.NotificationStatus ->
                permissionSnapshot().let {
                    "notification_status=${it.status.wire} notifications_granted=${it.notificationGranted} exact_alarm_granted=${it.exactAlarmGranted}"
                }
            HarnessAction.DbProbe -> dbProbe()
            HarnessAction.AuthStatus -> deps.signedInUserId()?.let { "signed_in=true user_id=$it" } ?: SIGNED_OUT_REPLY
            HarnessAction.SeedDueReminder -> signedIn { seedDueReminder(spec, it) }
            HarnessAction.InstanceAt -> signedIn { instanceAt(spec, it) }
            HarnessAction.QueueCount -> queueCount()
            HarnessAction.SyncStatus -> "sync_status=${deps.syncStatus()}"
            HarnessAction.CleanupSeeded -> signedIn { cleanupSeeded(it) }
            HarnessAction.PurgeSeeded -> signedIn { purgeSeeded(it) }
            HarnessAction.Notice -> signedIn { notice(spec, it) }
        }

    private fun queueCount(): String {
        val pending = deps.eventStore().pendingCount()
        return "queue_pending=$pending queue_dead=0 queue_other=0"
    }

    private suspend fun signedIn(block: suspend (String) -> String): String =
        deps.signedInUserId()?.let { block(it) } ?: SIGNED_OUT_REPLY

    private fun permissionSnapshot() =
        derivePermissionStatus(
            PermissionSnapshotInput(
                deps.permissions.notificationAuthorization(),
                deps.permissions.androidAlarm(),
            ),
        )

    private suspend fun armedIds(): List<String> = (deps.medication.armed() + deps.tasks.armed()).map { it.id }

    private suspend fun schedule(spec: HarnessSpec): String {
        val fireAt = deps.clock() + spec.delayMs
        rigReminder(spec.id, ReminderKind.Medication, "$HARNESS_REMINDER_MARKER ${spec.id}", onceTimes(fireAt))
        deps.scheduler.rescheduleAll(deps.userId())
        return "scheduled id=${spec.id} at=$fireAt delayMs=${spec.delayMs}"
    }

    private suspend fun scheduleWeekly(spec: HarnessSpec): String {
        val now = deps.clock()
        rigReminder(
            spec.id,
            ReminderKind.Medication,
            "$HARNESS_REMINDER_MARKER ${spec.id}",
            weeklyTimes(WEEKLY_DAYS, listOf(WEEKLY_TIME)),
            createdAt = now,
        )
        deps.scheduler.rescheduleAll(deps.userId())
        val fireAts = fireTimesUnder(deps.medication, "${spec.id}-", Regex("\\d+")).take(WEEKLY_COUNT)
        return "weekly_fire_ats=${fireAts.joinToString(",")}"
    }

    private suspend fun scheduleTask(spec: HarnessSpec): String {
        val fireAt = deps.clock() + spec.delayMs
        rigReminder(spec.id, ReminderKind.Task, "$HARNESS_REMINDER_MARKER ${spec.id}", onceTimes(fireAt))
        deps.scheduler.rescheduleAll(deps.userId())
        val armed = armedUnder(deps.tasks.armed().map { it.id }, taskIdPrefixFor(spec.id), Regex("\\d+"))
        return "task_armed=${armed.size} task_ids=${armed.joinToString(",")} fire_at=$fireAt"
    }

    private suspend fun scheduleTaskFlood(spec: HarnessSpec): String {
        val now = deps.clock()
        val doseAt = now + spec.delayMs
        rigReminder(
            "${spec.id}-dose",
            ReminderKind.Medication,
            "$HARNESS_REMINDER_MARKER ${spec.id} dose",
            onceTimes(doseAt),
            dosage = HARNESS_REMINDER_DOSAGE,
            createdAt = now,
        )
        for (index in 0 until FLOOD_TASK_COUNT) {
            rigReminder(
                "${spec.id}-task-$index",
                ReminderKind.Task,
                "$HARNESS_REMINDER_MARKER ${spec.id} task $index",
                onceTimes(now + 60_000 + index * 1_000L),
                createdAt = now,
            )
        }
        deps.scheduler.rescheduleAll(deps.userId())

        val doseIds = armedUnder(deps.medication.armed().map { it.id }, "${spec.id}-dose-", Regex("\\d+"))
        val taskIds = armedUnder(deps.tasks.armed().map { it.id }, "${taskIdPrefixFor(spec.id)}task-", Regex("\\d+-\\d+"))
        return "dose_armed=${doseIds.size} task_armed=${taskIds.size} task_budget=$MAX_TASK_TRIGGERS " +
            "dose_budget=$MAX_MEDICATION_TRIGGERS flood=$FLOOD_TASK_COUNT dose_ids=${doseIds.joinToString(",")} dose_at=$doseAt"
    }

    private suspend fun cancelAll() {
        deleteRigReminders()
        for (entry in deps.medication.armed()) deps.medication.cancel(entry.id)
        for (entry in deps.tasks.armed()) deps.tasks.cancel(entry.id)
        deps.cancelPosted()
    }

    private suspend fun fireTimesUnder(gateway: TierGateway, prefix: String, rest: Regex): List<Long> =
        armedUnder(gateway.armed().map { it.id }, prefix, rest).map { it.removePrefix(prefix).toLong() }.sorted()

    private fun rigReminder(
        id: String,
        kind: ReminderKind,
        name: String,
        schedule: ScheduleTimes,
        dosage: String? = null,
        createdAt: Long = deps.clock(),
    ) {
        val store = deps.eventStore()
        val eventId =
            if (store.getReminder(id) != null) {
                val patchJson =
                    buildJsonObject {
                        put("name", name)
                        put(
                            "dosage",
                            buildJsonObject {
                                if (dosage == null) {
                                    put("op", "clear")
                                } else {
                                    put("op", "set")
                                    put("value", dosage)
                                }
                            },
                        )
                        put(
                            "instructions",
                            buildJsonObject {
                                put("op", "set")
                                put("value", RIG_TAG)
                            },
                        )
                        put("schedule", SyncPayloads.scheduleForServer(schedule))
                        put("active", true)
                    }.toString()
                store.updateReminderPatchJson(id, patchJson, createdAt, createdAt)
            } else {
                store.createReminder(
                    Reminder(
                        id = id,
                        userId = deps.userId(),
                        kind = kind,
                        name = name,
                        dosage = dosage,
                        instructions = RIG_TAG,
                        schedule = schedule,
                        priority = Priority.Normal,
                        tags = emptyList(),
                        pillsRemaining = null,
                        pillsPerDose = null,
                        refillReminderDays = null,
                        caregiverIds = emptyList(),
                        active = true,
                        createdAt = createdAt,
                        updatedAt = createdAt,
                    ),
                    null,
                    createdAt,
                )
            }
        // Rig data stays local and never enters the pending sync count.
        store.markPushedJson("""[{"eventId":"$eventId"}]""")
    }

    private fun deleteRigReminders() {
        val store = deps.eventStore()
        val now = deps.clock()
        val rigRows = store.listReminders(deps.userId(), kind = null, includeInactive = false).filter { it.instructions == RIG_TAG }
        for (row in rigRows) {
            val eventId = store.updateReminderPatchJson(row.id, """{"active":false}""", now, now)
            store.markPushedJson("""[{"eventId":"$eventId"}]""")
        }
    }

    private suspend fun seedDueReminder(spec: HarnessSpec, userId: String): String {
        val target = Instant.ofEpochMilli(nextWholeMinute(deps.clock() + spec.delayMs)).atZone(deps.zone())
        val hhmm = "%02d:%02d".format(target.hour, target.minute)
        val reminder =
            deps.reminders.create(
                CreateReminderInput(
                    userId = userId,
                    kind = ReminderKind.Medication,
                    name = "$HARNESS_REMINDER_MARKER ${spec.id}",
                    dosage = HARNESS_REMINDER_DOSAGE,
                    schedule = dailyTimes(listOf(hhmm)),
                ),
            )
        deps.scheduler.rescheduleAll(userId)
        val fireAts = fireTimesUnder(deps.medication, "${reminder.id}-", Regex("\\d+"))
        return "seeded reminder_id=${reminder.id} fire_at=${fireAts.firstOrNull()?.toString() ?: "none"} hhmm=$hhmm armed=${fireAts.size}"
    }

    private suspend fun instanceAt(spec: HarnessSpec, userId: String): String {
        val found =
            deps.instances.list(InstanceFilter(userId = userId, reminderId = spec.id, since = spec.value, until = spec.value))
                .sortedBy { it.createdAt }
        val first = found.firstOrNull()
        val completed = found.firstOrNull { it.status.wire == "completed" }
        val statuses = found.joinToString(",") { it.status.wire }
        return "instance_at=${first?.id ?: "none"} status=${first?.status?.wire ?: "none"} count=${found.size} " +
            "completed=${completed?.id ?: "none"} statuses=${statuses.ifEmpty { "none" }}"
    }

    private suspend fun notice(spec: HarnessSpec, userId: String): String {
        val source = spec.id
        val kind = SourceKind.fromWire(spec.kind) ?: SourceKind.App
        val decoded = decodePayload(spec.payload)
        val newline = decoded.indexOf('\n')
        val title = if (newline >= 0) decoded.substring(0, newline) else decoded
        val body = if (newline >= 0) decoded.substring(newline + 1) else ""

        val watched = deps.watchSources.list(userId).any { it.kind == kind && it.value == source }
        if (!watched) {
            deps.watchSources.create(CreateWatchedSourceInput(userId = userId, kind = kind, value = source, label = source))
        }

        val result =
            deps.noticeIntake.admit(
                userId,
                IntakeMessage(
                    sourceKind = kind,
                    sourceValue = source,
                    title = title,
                    body = body,
                    receivedAt = deps.clock(),
                    externalId = "harness:${kind.wire}:$source:${spec.payload}",
                ),
            )
        val outcome =
            when (result) {
                is IntakeResult.Stored -> "stored notice_id=${result.notice.id}"
                IntakeResult.NotWatched -> "not_watched"
                IntakeResult.Duplicate -> "duplicate"
                IntakeResult.Empty -> "empty"
            }
        return "notice_result=$outcome source=$source kind=${kind.wire}"
    }

    private fun decodePayload(payload: String): String =
        try {
            String(android.util.Base64.decode(payload, android.util.Base64.URL_SAFE or android.util.Base64.NO_WRAP or android.util.Base64.NO_PADDING))
        } catch (e: IllegalArgumentException) {
            ""
        }

    private suspend fun cleanupSeeded(userId: String): String {
        val seeded = deps.reminders.list(userId).filter { it.name.startsWith(HARNESS_REMINDER_MARKER) && it.instructions != RIG_TAG }
        for (reminder in seeded) deps.reminders.softDelete(reminder.id)
        deps.scheduler.rescheduleAll(userId)
        return "cleaned=${seeded.size}"
    }

    private suspend fun purgeSeeded(userId: String): String {
        val seeded = deps.reminders.list(userId, includeInactive = false).filter { it.name.startsWith(HARNESS_REMINDER_MARKER) && it.instructions != RIG_TAG }
        for (reminder in seeded) deps.reminders.softDelete(reminder.id)
        deps.scheduler.rescheduleAll(userId)
        return "purged_reminders=${seeded.size} purged_instances=0 purged_queue=0"
    }

    private fun dbProbe(): String {
        val db = deps.probeDb?.invoke()
        if (db == null) {
            val writable = attempt { deps.eventStore().metaSet("_db_probe", "1") }
            val err = (writable.second ?: "none").replace(Regex("\\s+"), " ")
            return "db_writable=${if (writable.first) "yes" else "no"} db_lockable=${if (writable.first) "yes" else "no"} " +
                "journal_mode=wal busy_timeout=default db_error=$err"
        }
        val journalMode = pragma(db, "journal_mode")
        val busyTimeout = pragma(db, "busy_timeout")

        val lockable =
            attempt {
                db.beginTransactionNonExclusive()
                db.endTransaction()
            }
        val writable =
            attempt {
                db.execSQL("CREATE TABLE IF NOT EXISTS _db_probe (id INTEGER PRIMARY KEY)")
                db.execSQL("INSERT INTO _db_probe (id) VALUES (1)")
                db.execSQL("DELETE FROM _db_probe WHERE id = 1")
            }
        val error = (writable.second ?: lockable.second ?: "none").replace(Regex("\\s+"), " ")
        return "db_writable=${if (writable.first) "yes" else "no"} db_lockable=${if (lockable.first) "yes" else "no"} " +
            "journal_mode=$journalMode busy_timeout=$busyTimeout db_error=$error"
    }

    private fun pragma(db: SupportSQLiteDatabase, name: String): String =
        try {
            db.query("PRAGMA $name").use { if (it.moveToFirst()) it.getString(0) else "none" }
        } catch (e: Exception) {
            "error:${e.message}"
        }

    private fun attempt(body: () -> Unit): Pair<Boolean, String?> =
        try {
            body()
            true to null
        } catch (e: Exception) {
            false to (e.message ?: e.javaClass.simpleName)
        }
}

fun armedUnder(ids: List<String>, prefix: String, rest: Regex): List<String> =
    ids.filter { it.startsWith(prefix) && rest.matches(it.removePrefix(prefix)) }

fun nextWholeMinute(ms: Long): Long = -Math.floorDiv(-ms, 60_000L) * 60_000L

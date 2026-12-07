package com.taskrx.mobile.data

import com.taskrx.core.domain.ANSWERABLE_STATUSES
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.allowsInstanceTransition
import com.taskrx.core.domain.instanceIdFor
import com.taskrx.core.domain.instanceTransitionProblem
import com.taskrx.core.events.AnswerOccurrenceInput
import com.taskrx.core.events.EventStore
import com.taskrx.core.sweep.GRACE_PERIOD_MS
import com.taskrx.core.sweep.snoozeRanOut
import com.taskrx.core.undo.UNDOABLE_STATUSES

data class CreateReminderInstanceInput(
    val userId: String,
    val reminderId: String,
    val reminderKind: ReminderKind,
    val scheduledTime: Long,
    val status: InstanceStatus = InstanceStatus.Pending,
    val completedAt: Long? = null,
    val unitsConsumed: Double? = null,
)

/** Units consumed when completing [reminder] at its configured dose size, or null when unrecorded/task. */
fun consumedUnitsFor(reminder: Reminder): Double? =
    if (reminder.kind == ReminderKind.Medication) {
        reminder.pillsPerDose?.takeIf { it.isFinite() && it > 0.0 }
    } else {
        null
    }

data class InstanceFilter(
    val userId: String,
    val reminderId: String? = null,
    val reminderKind: ReminderKind? = null,
    val since: Long? = null,
    val until: Long? = null,
    val status: InstanceStatus? = null,
)

/**
 * Local repository for Reminder Instances backed by the E2EE [EventStore] log.
 */
class ReminderInstancesRepository(
    private val eventStoreProvider: () -> EventStore,
    private val clock: Clock = SystemClock,
    private val onWrite: () -> Unit = {},
) {
    constructor(
        eventStore: EventStore,
        clock: Clock = SystemClock,
        onWrite: () -> Unit = {},
    ) : this({ eventStore }, clock, onWrite)

    private val store: EventStore get() = eventStoreProvider()

    suspend fun create(input: CreateReminderInstanceInput): ReminderInstance {
        val id = instanceIdFor(input.reminderId, input.scheduledTime)
        store.getInstance(id)?.let { return it }
        val now = clock()
        store.answerOccurrence(
            AnswerOccurrenceInput(
                instanceId = id,
                reminderId = input.reminderId,
                userId = input.userId,
                reminderKind = input.reminderKind,
                scheduledTime = input.scheduledTime,
                status = input.status,
                completedAt = input.completedAt,
                snoozedUntil = null,
                snoozeCountDelta = 0,
                notes = null,
                createdAt = now,
                updatedAt = now,
                unitsConsumed = input.unitsConsumed,
            ),
            now,
        )
        onWrite()
        return requireNotNull(get(id)) { "Failed to read inserted reminder instance" }
    }

    suspend fun list(filter: InstanceFilter): List<ReminderInstance> =
        store.listInstances(
            userId = filter.userId,
            reminderId = filter.reminderId,
            reminderKind = filter.reminderKind,
            since = filter.since,
            until = filter.until,
            status = filter.status,
        )

    suspend fun get(id: String): ReminderInstance? = store.getInstance(id)

    suspend fun pendingThrough(userId: String, through: Long): List<ReminderInstance> =
        store.pendingInstancesThrough(userId, through)

    private fun updateStatus(
        id: String,
        status: InstanceStatus,
        completedAt: Long? = null,
        snoozedUntil: Long? = null,
        notes: String? = null,
        unitsConsumed: Double? = null,
        incrementSnooze: Boolean = false,
    ): ReminderInstance {
        val existing = checkNotNull(store.getInstance(id)) { "Reminder instance $id not found" }
        val from = existing.status
        require(allowsInstanceTransition(from, status)) {
            instanceTransitionProblem(from, status) ?: "Illegal Reminder Instance transition"
        }
        val now = clock()
        store.answerOccurrence(
            AnswerOccurrenceInput(
                instanceId = id,
                reminderId = existing.reminderId,
                userId = existing.userId,
                reminderKind = existing.reminderKind,
                scheduledTime = existing.scheduledTime,
                status = status,
                completedAt = completedAt,
                snoozedUntil = snoozedUntil,
                snoozeCountDelta = if (incrementSnooze) 1 else 0,
                notes = notes,
                createdAt = existing.createdAt,
                updatedAt = now,
                unitsConsumed = unitsConsumed,
            ),
            now,
        )
        onWrite()
        return requireNotNull(store.getInstance(id)) { "Reminder instance $id disappeared after update" }
    }

    suspend fun markCompleted(
        id: String,
        completedAt: Long,
        notes: String? = null,
        unitsConsumed: Double? = null,
    ): ReminderInstance =
        updateStatus(
            id = id,
            status = InstanceStatus.Completed,
            completedAt = completedAt,
            notes = notes,
            unitsConsumed = unitsConsumed,
        )

    suspend fun changeCompletedAt(id: String, completedAt: Long): ReminderInstance {
        val existing = checkNotNull(get(id)) { "Reminder instance $id not found" }
        check(existing.status == InstanceStatus.Completed) { "Only a completed instance has a time taken to change" }
        return updateStatus(
            id = id,
            status = InstanceStatus.Completed,
            completedAt = completedAt,
            unitsConsumed = existing.unitsConsumed,
        )
    }

    suspend fun reopen(id: String): ReminderInstance {
        val existing = checkNotNull(get(id)) { "Reminder instance $id not found" }
        check(existing.status in UNDOABLE_STATUSES) { "Only an answered instance can be reopened" }
        val now = clock()
        store.reopenOccurrence(id, now, now)
        onWrite()
        return requireNotNull(get(id)) { "Reminder instance $id disappeared after reopen" }
    }

    suspend fun allForOccurrence(userId: String, reminderId: String, scheduledTime: Long): List<ReminderInstance> =
        store.allInstancesForOccurrence(userId, reminderId, scheduledTime)

    suspend fun markSnoozed(id: String, snoozedUntil: Long): ReminderInstance =
        updateStatus(id, InstanceStatus.Snoozed, snoozedUntil = snoozedUntil, incrementSnooze = true)

    suspend fun markSkipped(id: String, notes: String? = null): ReminderInstance =
        updateStatus(id, InstanceStatus.Skipped, notes = notes)

    suspend fun markMissed(id: String): ReminderInstance {
        val current = checkNotNull(get(id)) { "Reminder instance $id not found" }
        val now = clock()
        val unanswered =
            current.status == InstanceStatus.Pending ||
                (current.status == InstanceStatus.Snoozed && snoozeRanOut(current, now, GRACE_PERIOD_MS))
        if (!unanswered) return current
        if (current.status == InstanceStatus.Snoozed) {
            store.reopenOccurrence(id, now, now)
        }
        return updateStatus(id, InstanceStatus.Missed)
    }

    suspend fun findAnswerableForOccurrence(
        userId: String,
        reminderId: String,
        scheduledTime: Long,
    ): ReminderInstance? =
        store.allInstancesForOccurrence(userId, reminderId, scheduledTime)
            .filter { it.status in ANSWERABLE_STATUSES }
            .maxWithOrNull(compareBy<ReminderInstance> { it.createdAt }.thenByDescending { it.id })

    suspend fun findAnyForOccurrence(userId: String, reminderId: String, scheduledTime: Long): ReminderInstance? =
        store.allInstancesForOccurrence(userId, reminderId, scheduledTime)
            .maxWithOrNull(compareBy<ReminderInstance> { it.createdAt }.thenByDescending { it.id })

    suspend fun lastCompletedFor(userId: String, reminderId: String): ReminderInstance? =
        store.lastCompletedFor(userId, reminderId)
}

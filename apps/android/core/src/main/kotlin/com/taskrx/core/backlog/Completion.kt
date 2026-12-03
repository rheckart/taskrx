package com.taskrx.core.backlog

import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.ScheduleTimes
import com.taskrx.core.domain.scheduleToEventJson
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import kotlinx.serialization.json.jsonPrimitive
import uniffi.taskrx_core.isBacklog as ffiIsBacklog
import uniffi.taskrx_core.planBacklogCompletion as ffiPlanBacklogCompletion

data class BacklogCompletion(
    val reminderId: String,
    val reminderKind: ReminderKind,
    /** Unix ms; equal to [completedAt] (ADR 0002). */
    val scheduledTime: Long,
    val status: InstanceStatus,
    /** Unix ms. */
    val completedAt: Long,
)

/** Whether [reminder] belongs to the Backlog. */
fun isBacklog(reminder: Reminder): Boolean = ffiIsBacklog(reminder.toFfi())

/** The Instance to mint when a Backlog Reminder is completed at [completedAt]. */
fun planBacklogCompletion(reminder: Reminder, completedAt: Long): BacklogCompletion =
    ffiCall { ffiPlanBacklogCompletion(reminder.toFfi(), completedAt) }.let {
        BacklogCompletion(
            reminderId = it.reminderId,
            reminderKind = it.reminderKind.toDomain(),
            scheduledTime = it.scheduledTime,
            status = it.status.toDomain(),
            completedAt = it.completedAt,
        )
    }

/** The wire spelling of a schedule's variant, as event JSON `schedule.type`, read from `taskrx_core`. */
internal fun scheduleTypeName(schedule: ScheduleTimes): String =
    scheduleToEventJson(schedule)["type"]!!.jsonPrimitive.content

package com.taskrx.core.tasks

import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toFfi
import com.taskrx.core.sweep.GRACE_PERIOD_MS
import java.time.ZoneId
import uniffi.taskrx_core.TaskRescheduleOutcome as FfiOutcome
import uniffi.taskrx_core.TaskReschedulePlan as FfiPlan
import uniffi.taskrx_core.TaskRescheduleRefusal as FfiRefusal
import uniffi.taskrx_core.planTaskReschedule as ffiPlanTaskReschedule
import uniffi.taskrx_core.plusDaysAtSameTime as ffiPlusDaysAtSameTime
import uniffi.taskrx_core.tomorrowAtSameTime as ffiTomorrowAtSameTime

/** What write will reschedule the occurrence to the chosen instant. */
sealed interface TaskReschedulePlan {
    data class MoveOverride(val from: Long, val to: Long) : TaskReschedulePlan
    data class RescheduleOnce(val to: Long) : TaskReschedulePlan
    data class DeferInstance(val scheduledTime: Long, val until: Long) : TaskReschedulePlan
}

/** Why rescheduling to the target instant is refused. */
sealed interface TaskRescheduleRefusal {
    data object NotATask : TaskRescheduleRefusal
    data object AlreadyAnswered : TaskRescheduleRefusal
    data object Unchanged : TaskRescheduleRefusal
    data object InThePast : TaskRescheduleRefusal
    data object NotAfter : TaskRescheduleRefusal
    data object InAPause : TaskRescheduleRefusal
}

/** Result of planning a task occurrence reschedule. */
sealed interface TaskRescheduleOutcome {
    data class Allowed(val plan: TaskReschedulePlan) : TaskRescheduleOutcome
    data class Refused(val reason: TaskRescheduleRefusal) : TaskRescheduleOutcome
}

private fun FfiPlan.toDomain(): TaskReschedulePlan =
    when (this) {
        is FfiPlan.MoveOverride -> TaskReschedulePlan.MoveOverride(from, to)
        is FfiPlan.RescheduleOnce -> TaskReschedulePlan.RescheduleOnce(to)
        is FfiPlan.DeferInstance -> TaskReschedulePlan.DeferInstance(scheduledTime, until)
    }

private fun FfiRefusal.toDomain(): TaskRescheduleRefusal =
    when (this) {
        FfiRefusal.NOT_A_TASK -> TaskRescheduleRefusal.NotATask
        FfiRefusal.ALREADY_ANSWERED -> TaskRescheduleRefusal.AlreadyAnswered
        FfiRefusal.UNCHANGED -> TaskRescheduleRefusal.Unchanged
        FfiRefusal.IN_THE_PAST -> TaskRescheduleRefusal.InThePast
        FfiRefusal.NOT_AFTER -> TaskRescheduleRefusal.NotAfter
        FfiRefusal.IN_A_PAUSE -> TaskRescheduleRefusal.InAPause
    }

/** Decides whether [reminder]'s occurrence at [scheduledTime] may be rescheduled to [target] as of [now]. */
fun planTaskReschedule(
    reminder: Reminder,
    scheduledTime: Long,
    target: Long,
    now: Long,
    instances: List<ReminderInstance> = emptyList(),
    gracePeriodMs: Long = GRACE_PERIOD_MS,
): TaskRescheduleOutcome =
    when (
        val outcome =
            ffiPlanTaskReschedule(
                reminder = reminder.toFfi(),
                scheduledTime = scheduledTime,
                target = target,
                now = now,
                instances = instances.map(ReminderInstance::toFfi),
                gracePeriodMs = gracePeriodMs,
            )
    ) {
        is FfiOutcome.Allowed -> TaskRescheduleOutcome.Allowed(outcome.plan.toDomain())
        is FfiOutcome.Refused -> TaskRescheduleOutcome.Refused(outcome.reason.toDomain())
    }

/** Tomorrow's local date (relative to [now] in [zone]) at the wall-clock time of [referenceMoment]. */
fun tomorrowAtSameTime(referenceMoment: Long, now: Long, zone: ZoneId = ZoneId.systemDefault()): Long =
    ffiCall { ffiTomorrowAtSameTime(referenceMoment, now, zone.id) }

/** The local calendar date [days] after [referenceMoment] in [zone], at the same wall-clock time. */
fun plusDaysAtSameTime(referenceMoment: Long, days: Long, zone: ZoneId = ZoneId.systemDefault()): Long =
    ffiCall { ffiPlusDaysAtSameTime(referenceMoment, days, zone.id) }

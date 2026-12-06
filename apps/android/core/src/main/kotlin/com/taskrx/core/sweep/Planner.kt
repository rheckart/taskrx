package com.taskrx.core.sweep

import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import java.time.ZoneId
import uniffi.taskrx_core.planMissedSweep as ffiPlanMissedSweep
import uniffi.taskrx_core.snoozeRanOut as ffiSnoozeRanOut

/** How long an Occurrence stays answerable after its moment passes - ADR 0005. */
const val GRACE_PERIOD_MS: Long = 2 * 3_600_000L

/** How far back one sweep reaches - ADR 0005. */
const val SWEEP_LOOKBACK_MS: Long = 7 * 86_400_000L

/** The most Occurrences one Reminder may contribute to one sweep. */
const val MAX_MISSED_PER_REMINDER: Int = 1000

/** Whether a snoozed Instance was left unanswered past its deferral and Grace Period. */
fun snoozeRanOut(instance: ReminderInstance, now: Long, gracePeriodMs: Long): Boolean =
    ffiSnoozeRanOut(instance.toFfi(), now, gracePeriodMs)

/** One moment the sweep judged Missed. */
data class MissedVerdict(
    val reminderId: String,
    val reminderKind: ReminderKind,
    /** Unix ms. */
    val scheduledTime: Long,
    val instanceId: String?,
)

data class PlanMissedSweepInput(
    val reminders: List<Reminder>,
    val instances: List<ReminderInstance>,
    val now: Long,
    val gracePeriodMs: Long,
    val lookbackMs: Long,
    val zone: ZoneId = ZoneId.systemDefault(),
)

/** Plans which open occurrences and expired snoozes should be marked missed via `taskrx_core`. */
fun planMissedSweep(input: PlanMissedSweepInput): List<MissedVerdict> =
    ffiCall {
        ffiPlanMissedSweep(
            reminders = input.reminders.map(Reminder::toFfi),
            instances = input.instances.map(ReminderInstance::toFfi),
            now = input.now,
            gracePeriodMs = input.gracePeriodMs,
            lookbackMs = input.lookbackMs,
            zoneId = input.zone.id,
        )
    }.map {
        MissedVerdict(
            reminderId = it.reminderId,
            reminderKind = it.reminderKind.toDomain(),
            scheduledTime = it.scheduledTime,
            instanceId = it.instanceId,
        )
    }

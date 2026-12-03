package com.taskrx.core.undo

import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.instanceUndoableStatuses
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toFfi
import com.taskrx.core.sweep.GRACE_PERIOD_MS
import com.taskrx.core.timeline.TimelineRow
import java.time.ZoneId
import uniffi.taskrx_core.UndoVerdict as FfiUndoVerdict
import uniffi.taskrx_core.isScheduledOccurrence as ffiIsScheduledOccurrence
import uniffi.taskrx_core.undoVerdict as ffiUndoVerdict
import uniffi.taskrx_core.undoWillBeMissed as ffiUndoWillBeMissed
import uniffi.taskrx_core.undoableInstanceIds as ffiUndoableInstanceIds

/** The answers that can be taken back. `missed` is the app's guess and is answered, not undone. */
val UNDOABLE_STATUSES: Set<InstanceStatus> = instanceUndoableStatuses

/** Why an undo is not offered, or that it is. */
enum class UndoVerdict {
    Allowed,
    NotAnAnswer,
    NotScheduled,
    MomentOpenAgain,
}

private fun FfiUndoVerdict.toDomain(): UndoVerdict =
    when (this) {
        FfiUndoVerdict.ALLOWED -> UndoVerdict.Allowed
        FfiUndoVerdict.NOT_AN_ANSWER -> UndoVerdict.NotAnAnswer
        FfiUndoVerdict.NOT_SCHEDULED -> UndoVerdict.NotScheduled
        FfiUndoVerdict.MOMENT_OPEN_AGAIN -> UndoVerdict.MomentOpenAgain
    }

/** Whether an answer on [reminder] at [scheduledTime] can be taken back. */
fun undoVerdict(
    status: InstanceStatus,
    reminder: Reminder,
    scheduledTime: Long,
    otherOpenAtMoment: Boolean,
    zone: ZoneId = ZoneId.systemDefault(),
): UndoVerdict =
    ffiCall { ffiUndoVerdict(status.toFfi(), reminder.toFfi(), scheduledTime, otherOpenAtMoment, zone.id) }.toDomain()

/** Whether [scheduledTime] is exactly one of [reminder]'s Occurrences. */
fun isScheduledOccurrence(reminder: Reminder, scheduledTime: Long, zone: ZoneId = ZoneId.systemDefault()): Boolean =
    ffiCall { ffiIsScheduledOccurrence(reminder.toFfi(), scheduledTime, zone.id) }

/** Whether the next sweep will record the moment as Missed straight away once reopened. */
fun undoWillBeMissed(scheduledTime: Long, now: Long, gracePeriodMs: Long = GRACE_PERIOD_MS): Boolean =
    ffiUndoWillBeMissed(scheduledTime, now, gracePeriodMs)

/** The Instances whose answer a screen offers to take back from the row itself. */
fun undoableInstanceIds(rows: Iterable<TimelineRow>, reminders: List<Reminder>, zone: ZoneId): Set<String> =
    ffiCall {
        ffiUndoableInstanceIds(
            rows = rows.map(TimelineRow::toFfi),
            reminders = reminders.map(Reminder::toFfi),
            zoneId = zone.id,
        )
    }.toSet()

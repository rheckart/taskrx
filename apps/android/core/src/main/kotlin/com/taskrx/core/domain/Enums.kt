package com.taskrx.core.domain

import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import uniffi.taskrx_core.instanceStatusFromWire
import uniffi.taskrx_core.isAnswerable as ffiIsAnswerable
import uniffi.taskrx_core.isMomentAnswered as ffiIsMomentAnswered
import uniffi.taskrx_core.notificationTypeFromWire
import uniffi.taskrx_core.priorityFromWire
import uniffi.taskrx_core.reminderKindFromWire

/** `TaskRx.Core.ReminderKind`. The axis the POC's medication-only types lack. */
enum class ReminderKind(val wire: String) {
    Medication("medication"),
    Task("task"),
    ;

    companion object {
        fun fromWire(wire: String): ReminderKind? = reminderKindFromWire(wire)?.toDomain()
    }
}

/** `TaskRx.Core.Priority`, ordered most to least urgent, as in the C# enum. */
enum class Priority(val wire: String) {
    Critical("critical"),
    High("high"),
    Normal("normal"),
    Low("low"),
    ;

    companion object {
        fun fromWire(wire: String): Priority? = priorityFromWire(wire)?.toDomain()
    }
}

/**
 * `TaskRx.Core.InstanceStatus`, with one member renamed.
 *
 * Delegated to the shared Rust domain core (`taskrx_core`).
 */
enum class InstanceStatus(val wire: String) {
    Pending("pending"),
    Completed("completed"),
    Snoozed("snoozed"),
    Skipped("skipped"),
    Missed("missed"),
    ;

    companion object {
        fun fromWire(wire: String): InstanceStatus? = instanceStatusFromWire(wire)?.toDomain()
    }
}

/** The statuses a person can still act on. */
val ANSWERABLE_STATUSES: Set<InstanceStatus> = instanceAnswerableStatuses

fun isAnswerable(status: InstanceStatus): Boolean = ffiIsAnswerable(status.toFfi())

/** Whether a moment, given the statuses of its rows, is answered. */
fun isMomentAnswered(statuses: Collection<InstanceStatus>): Boolean =
    ffiIsMomentAnswered(statuses.map(InstanceStatus::toFfi))

/**
 * `TaskRx.Core.NotificationType`, used by the notification log.
 */
enum class NotificationType(val wire: String) {
    Fired("fired"),
    Taken("taken"),
    Snoozed("snoozed"),
    Skipped("skipped"),
    Missed("missed"),
    CaregiverPinged("caregiver_pinged"),
    ;

    companion object {
        fun fromWire(wire: String): NotificationType? = notificationTypeFromWire(wire)?.toDomain()
    }
}

package com.taskrx.core.domain

import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import uniffi.taskrx_core.actionTarget as ffiActionTarget
import uniffi.taskrx_core.allowsInstanceTransition as ffiAllowsInstanceTransition
import uniffi.taskrx_core.availableActions as ffiAvailableActions
import uniffi.taskrx_core.instanceTransitionProblem as ffiInstanceTransitionProblem
import uniffi.taskrx_core.isAnswerable as ffiIsAnswerable
import uniffi.taskrx_core.isUndoable as ffiIsUndoable

/** What a person may do to an Instance. The sweep's Missed verdict is not an action. */
enum class InstanceAction(val wire: String) {
    /** Record it as done. The single word for both Kinds (ADR 0001). */
    Complete("complete"),

    /** Record that the person deliberately chose not to do it. */
    Skip("skip"),

    /** Defer it to a later moment. A deferral, not an answer. */
    Snooze("snooze"),

    /** Take an answer back, returning the row to [InstanceStatus.Pending] (ADR 0008). */
    Undo("undo"),

    /** Correct when a completed dose was taken. Only a completed row has such a time. */
    ChangeCompletedTime("change-completed-time"),
}

internal val instanceAnswerableStatuses: Set<InstanceStatus> =
    InstanceStatus.entries.filterTo(LinkedHashSet()) { ffiIsAnswerable(it.toFfi()) }

internal val instanceUndoableStatuses: Set<InstanceStatus> =
    InstanceStatus.entries.filterTo(LinkedHashSet()) { ffiIsUndoable(it.toFfi()) }

/** What [status] offers the person, delegated to `taskrx_core`. */
fun availableActions(status: InstanceStatus): Set<InstanceAction> =
    ffiAvailableActions(status.toFfi()).mapTo(LinkedHashSet()) { it.toDomain() }

/** The status [action] leaves [from] in, or null when the action is not offered. */
fun actionTarget(action: InstanceAction, from: InstanceStatus): InstanceStatus? =
    ffiActionTarget(action.toFfi(), from.toFfi())?.toDomain()

/** Whether an Instance may be rewritten from [from] to [to]. */
fun allowsInstanceTransition(from: InstanceStatus?, to: InstanceStatus): Boolean =
    ffiAllowsInstanceTransition(from?.toFfi(), to.toFfi())

/** Why [from] cannot become [to], or null when it can. */
fun instanceTransitionProblem(from: InstanceStatus, to: InstanceStatus): String? =
    ffiInstanceTransitionProblem(from.toFfi(), to.toFfi())

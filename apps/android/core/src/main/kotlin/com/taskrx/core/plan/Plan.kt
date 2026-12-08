package com.taskrx.core.plan

import com.taskrx.core.domain.MoveRefusal
import com.taskrx.core.domain.OccurrenceOverride
import com.taskrx.core.domain.Plan
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.ScheduleTimes
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import java.time.ZoneId
import uniffi.taskrx_core.PlanProposal as FfiPlanProposal
import uniffi.taskrx_core.planProposalApplies as ffiPlanProposalApplies
import uniffi.taskrx_core.planProposalRefusalWire as ffiPlanProposalRefusalWire
import uniffi.taskrx_core.planProposals as ffiPlanProposals

sealed interface PlanProposedChange {
    data class UpdateSchedule(val schedule: ScheduleTimes) : PlanProposedChange

    data class AddOverride(val occurrenceOverride: OccurrenceOverride) : PlanProposedChange
}

sealed interface PlanProposalRefusal {
    data object ReminderNotFound : PlanProposalRefusal

    data object ReminderStopped : PlanProposalRefusal

    data object ProfileMismatch : PlanProposalRefusal

    data object InvalidOffset : PlanProposalRefusal

    data object UnsupportedSchedule : PlanProposalRefusal

    data object NoChange : PlanProposalRefusal

    data object InThePast : PlanProposalRefusal

    data object NoOccurrence : PlanProposalRefusal

    data class Move(val reason: MoveRefusal) : PlanProposalRefusal
}

val PlanProposalRefusal.wire: String
    get() = ffiPlanProposalRefusalWire(this.toFfi())

data class PlanProposal(
    val planId: String,
    val profileId: String,
    val stepId: String,
    val reminderId: String,
    val reminderName: String?,
    val reminderKind: ReminderKind?,
    val label: String?,
    val proposedAt: Long?,
    val proposedDate: String?,
    val change: PlanProposedChange?,
    val refusal: PlanProposalRefusal?,
) {
    val applies: Boolean
        get() = ffiPlanProposalApplies(this.toFfi())
}

fun planProposals(
    plan: Plan,
    reminders: List<Reminder>,
    instances: List<ReminderInstance>,
    now: Long,
    zone: ZoneId = ZoneId.systemDefault(),
): List<PlanProposal> =
    ffiCall {
        ffiPlanProposals(
            plan = plan.toFfi(),
            reminders = reminders.map(Reminder::toFfi),
            instances = instances.map(ReminderInstance::toFfi),
            now = now,
            zoneId = zone.id,
        )
    }.map(FfiPlanProposal::toDomain)

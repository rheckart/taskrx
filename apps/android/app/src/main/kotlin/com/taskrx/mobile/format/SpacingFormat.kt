package com.taskrx.mobile.format

import com.taskrx.core.domain.MoveRefusal
import com.taskrx.core.plan.PlanProposalRefusal
import com.taskrx.core.spacing.SpacingStatus
import java.time.ZoneId
import java.util.Locale

/**
 * Pure user-declared gap arithmetic for a waiting [SpacingStatus] (ADR 0024).
 * Never emits clinical or medical safety claims.
 */
fun spacingStatusLine(
    status: SpacingStatus,
    now: Long,
    reminderNamesById: Map<String, String> = emptyMap(),
    zone: ZoneId = ZoneId.systemDefault(),
    locale: Locale = Locale.getDefault(),
): String? {
    val readyAt = status.readyAt ?: return null
    if (!status.isWaiting(now)) return null
    val wait = status.activeWaits.firstOrNull() ?: return null
    val partner = reminderNamesById[wait.partnerReminderId] ?: wait.partnerReminderId
    val remaining = formatCountdown(readyAt - now)
    val labelSuffix = wait.label?.trim()?.takeIf { it.isNotEmpty() }?.let { " · $it" } ?: ""
    return "Spacing rule: $remaining until ${formatTime(readyAt, zone, locale)} after $partner$labelSuffix"
}

/** Plain-language explanation when a [PlanProposalRefusal] prevents applying a step. */
fun planRefusalText(refusal: PlanProposalRefusal): String =
    when (refusal) {
        PlanProposalRefusal.ReminderNotFound -> "Linked reminder was not found."
        PlanProposalRefusal.ReminderStopped -> "Linked reminder is stopped."
        PlanProposalRefusal.ProfileMismatch -> "Linked reminder belongs to another profile."
        PlanProposalRefusal.InvalidOffset -> "Offset does not produce a valid date or time."
        PlanProposalRefusal.UnsupportedSchedule -> "This reminder's schedule type cannot be updated by a plan step."
        PlanProposalRefusal.NoChange -> "Already matches this anchor."
        PlanProposalRefusal.InThePast -> "Target moment is in the past."
        PlanProposalRefusal.NoOccurrence -> "No occurrence found near the target date."
        is PlanProposalRefusal.Move ->
            when (refusal.reason) {
                MoveRefusal.NotATask -> "Occurrence overrides apply to tasks only; use Update schedule for medications."
                MoveRefusal.NotAfter -> "Target time is not after the scheduled moment."
                MoveRefusal.InThePast -> "Target moment is in the past."
                MoveRefusal.TooLate -> "That occurrence is past its grace period."
                MoveRefusal.AlreadyAnswered -> "That occurrence is already answered."
                MoveRefusal.InProgress -> "That occurrence is open."
                MoveRefusal.InAPause -> "A pause covers that moment."
            }
    }

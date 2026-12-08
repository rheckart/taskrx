package com.taskrx.core.spacing

import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.domain.SpacingRule
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import uniffi.taskrx_core.SpacingStatus as FfiSpacingStatus
import uniffi.taskrx_core.batchGroupForReminder as ffiBatchGroupForReminder
import uniffi.taskrx_core.spacingIsWaiting as ffiSpacingIsWaiting
import uniffi.taskrx_core.spacingStatus as ffiSpacingStatus
import uniffi.taskrx_core.spacingStatusesForProfile as ffiSpacingStatusesForProfile

data class SpacingWait(
    val ruleId: String,
    val partnerReminderId: String,
    val minGapMinutes: Int,
    val label: String?,
    val partnerCompletedAt: Long,
    val readyAt: Long,
)

data class SpacingStatus(
    val reminderId: String,
    val profileId: String,
    val readyAt: Long?,
    val activeWaits: List<SpacingWait>,
) {
    fun isWaiting(now: Long): Boolean = ffiSpacingIsWaiting(this.toFfi(), now)
}

fun batchGroupForReminder(
    profileId: String,
    reminderId: String,
    spacingRules: List<SpacingRule>,
): String? = ffiBatchGroupForReminder(profileId, reminderId, spacingRules.map(SpacingRule::toFfi))

fun spacingStatus(
    reminderId: String,
    profileId: String,
    rules: List<SpacingRule>,
    instances: List<ReminderInstance>,
    now: Long,
): SpacingStatus =
    ffiSpacingStatus(
        reminderId = reminderId,
        profileId = profileId,
        rules = rules.map(SpacingRule::toFfi),
        instances = instances.map(ReminderInstance::toFfi),
        now = now,
    ).toDomain()

fun spacingStatusesForProfile(
    reminders: List<Reminder>,
    profileId: String,
    rules: List<SpacingRule>,
    instances: List<ReminderInstance>,
    now: Long,
): List<SpacingStatus> =
    ffiSpacingStatusesForProfile(
        reminders = reminders.map(Reminder::toFfi),
        profileId = profileId,
        rules = rules.map(SpacingRule::toFfi),
        instances = instances.map(ReminderInstance::toFfi),
        now = now,
    ).map(FfiSpacingStatus::toDomain)

package com.taskrx.core.notifications

import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.Profile
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.SpacingRule
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import com.taskrx.core.schedule.ScheduledOccurrence
import java.time.ZoneId
import uniffi.taskrx_core.FfiOccurrenceKey
import uniffi.taskrx_core.NotificationSpec as FfiNotificationSpec
import uniffi.taskrx_core.asNeededReadySpec as ffiAsNeededReadySpec
import uniffi.taskrx_core.belongsToReminder as ffiBelongsToReminder
import uniffi.taskrx_core.deliveryFor as ffiDeliveryFor
import uniffi.taskrx_core.desiredNotifications as ffiDesiredNotifications
import uniffi.taskrx_core.desiredNotificationsForProfiles as ffiDesiredNotificationsForProfiles
import uniffi.taskrx_core.desiredNotificationsWithSpacing as ffiDesiredNotificationsWithSpacing
import uniffi.taskrx_core.medicationNotificationId as ffiMedicationNotificationId
import uniffi.taskrx_core.medicationSpec as ffiMedicationSpec
import uniffi.taskrx_core.readyNotificationId as ffiReadyNotificationId
import uniffi.taskrx_core.snoozeNotificationId as ffiSnoozeNotificationId
import uniffi.taskrx_core.snoozeSpec as ffiSnoozeSpec
import uniffi.taskrx_core.snoozeSpecForProfiles as ffiSnoozeSpecForProfiles
import uniffi.taskrx_core.snoozeSpecWithSpacing as ffiSnoozeSpecWithSpacing
import uniffi.taskrx_core.taskIdPrefixFor as ffiTaskIdPrefixFor
import uniffi.taskrx_core.taskNotificationId as ffiTaskNotificationId
import uniffi.taskrx_core.taskSpec as ffiTaskSpec

/** Frozen notification channel ids and display names. */
const val MEDICATION_CHANNEL_ID: String = "medication_reminders"
const val MEDICATION_CHANNEL_NAME: String = "Medication Reminders"
const val TASK_CHANNEL_ID: String = "task_reminders"
const val TASK_CHANNEL_NAME: String = "Task Reminders"

/** The medication Horizon's budget: a rolling 64. */
const val MAX_MEDICATION_TRIGGERS: Int = 64

/** The task Horizon's budget. */
const val MAX_TASK_TRIGGERS: Int = 32

const val TASK_ID_PREFIX: String = "task-"
const val SNOOZE_ID_PREFIX: String = "snooze-"
const val READY_ID_PREFIX: String = "ready-"

fun medicationNotificationId(reminderId: String, scheduledTime: Long): String =
    ffiMedicationNotificationId(reminderId, scheduledTime)

fun taskIdPrefixFor(reminderId: String): String = ffiTaskIdPrefixFor(reminderId)

fun taskNotificationId(reminderId: String, scheduledTime: Long): String =
    ffiTaskNotificationId(reminderId, scheduledTime)

fun snoozeNotificationId(reminderId: String, scheduledTime: Long, snoozeUntil: Long): String =
    ffiSnoozeNotificationId(reminderId, scheduledTime, snoozeUntil)

fun readyNotificationId(reminderId: String, readyAt: Long): String =
    ffiReadyNotificationId(reminderId, readyAt)

fun belongsToReminder(id: String, reminderId: String): Boolean = ffiBelongsToReminder(id, reminderId)

enum class Mechanism {
    AlarmClock,
    WorkRequest,
}

enum class ChannelImportance { High, Default }

data class TierDelivery(
    val channelId: String,
    val channelName: String,
    val importance: ChannelImportance,
    val mechanism: Mechanism,
)

fun deliveryFor(tier: Tier): TierDelivery =
    ffiDeliveryFor(tier.toFfi()).let {
        TierDelivery(
            channelId = it.channelId,
            channelName = it.channelName,
            importance = it.importance.toDomain(),
            mechanism = it.mechanism.toDomain(),
        )
    }

data class NotificationSpec(
    val id: String,
    val tier: Tier,
    val fireAt: Long,
    val title: String,
    val body: String,
    val reminderId: String,
    val scheduledTime: Long,
    val snoozed: Boolean = false,
    val asNeeded: Boolean = false,
    val profileId: String = DEFAULT_PROFILE_ID,
    val batchGroup: String? = null,
)

fun medicationSpec(occurrence: ScheduledOccurrence): NotificationSpec =
    ffiMedicationSpec(occurrence.toFfi()).toDomain()

fun taskSpec(occurrence: ScheduledOccurrence): NotificationSpec =
    ffiTaskSpec(occurrence.toFfi()).toDomain()

fun asNeededReadySpec(reminder: Reminder, readyAt: Long): NotificationSpec =
    ffiAsNeededReadySpec(reminder.toFfi(), readyAt).toDomain()

fun snoozeSpec(reminder: Reminder, scheduledTime: Long, snoozeUntil: Long, now: Long): NotificationSpec =
    ffiSnoozeSpec(reminder.toFfi(), scheduledTime, snoozeUntil, now).toDomain()

fun snoozeSpecForProfiles(
    reminder: Reminder,
    profiles: List<Profile>,
    scheduledTime: Long,
    snoozeUntil: Long,
    now: Long,
): NotificationSpec =
    ffiSnoozeSpecForProfiles(
        reminder.toFfi(),
        profiles.map(Profile::toFfi),
        scheduledTime,
        snoozeUntil,
        now,
    ).toDomain()

fun snoozeSpecWithSpacing(
    reminder: Reminder,
    profiles: List<Profile>,
    spacingRules: List<SpacingRule>,
    scheduledTime: Long,
    snoozeUntil: Long,
    now: Long,
): NotificationSpec =
    ffiSnoozeSpecWithSpacing(
        reminder.toFfi(),
        profiles.map(Profile::toFfi),
        spacingRules.map(SpacingRule::toFfi),
        scheduledTime,
        snoozeUntil,
        now,
    ).toDomain()

private fun Set<Pair<String, Long>>.toFfiKeys(): List<FfiOccurrenceKey> =
    map { FfiOccurrenceKey(it.first, it.second) }

fun desiredNotifications(
    reminders: List<Reminder>,
    now: Long,
    zone: ZoneId = ZoneId.systemDefault(),
    answered: Set<Pair<String, Long>> = emptySet(),
    takings: Map<String, List<Long>> = emptyMap(),
): List<NotificationSpec> =
    ffiCall {
        ffiDesiredNotifications(
            reminders = reminders.map(Reminder::toFfi),
            now = now,
            zoneId = zone.id,
            answered = answered.toFfiKeys(),
            takings = takings,
        )
    }.map(FfiNotificationSpec::toDomain)

fun desiredNotificationsForProfiles(
    reminders: List<Reminder>,
    profiles: List<Profile>,
    now: Long,
    zone: ZoneId = ZoneId.systemDefault(),
    answered: Set<Pair<String, Long>> = emptySet(),
    takings: Map<String, List<Long>> = emptyMap(),
): List<NotificationSpec> =
    ffiCall {
        ffiDesiredNotificationsForProfiles(
            reminders = reminders.map(Reminder::toFfi),
            profiles = profiles.map(Profile::toFfi),
            now = now,
            zoneId = zone.id,
            answered = answered.toFfiKeys(),
            takings = takings,
        )
    }.map(FfiNotificationSpec::toDomain)

fun desiredNotificationsWithSpacing(
    reminders: List<Reminder>,
    profiles: List<Profile>,
    spacingRules: List<SpacingRule>,
    now: Long,
    zone: ZoneId = ZoneId.systemDefault(),
    answered: Set<Pair<String, Long>> = emptySet(),
    takings: Map<String, List<Long>> = emptyMap(),
): List<NotificationSpec> =
    ffiCall {
        ffiDesiredNotificationsWithSpacing(
            reminders = reminders.map(Reminder::toFfi),
            profiles = profiles.map(Profile::toFfi),
            spacingRules = spacingRules.map(SpacingRule::toFfi),
            now = now,
            zoneId = zone.id,
            answered = answered.toFfiKeys(),
            takings = takings,
        )
    }.map(FfiNotificationSpec::toDomain)

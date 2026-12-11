package com.taskrx.core.domain

/*
 * The unified reminder aggregate, ported from `TaskRx.Core/Reminder.cs`,
 * `ReminderInstance.cs`, and `Caregiver.cs` in the retired .NET app.
 *
 * "Unified" is the point: a single [Reminder] carries a [ReminderKind] of
 * medication or task, where the POC's `Medication` type can only express the
 * former.
 *
 * C# `Guid` is a `String`, and `DateTimeOffset` is Unix epoch milliseconds
 * (`Long`), matching how the local SQLite schema and the Convex payloads store
 * identifiers and instants.
 */

import com.taskrx.core.internal.toFfi
import uniffi.taskrx_core.isAppointment as ffiIsAppointment
import uniffi.taskrx_core.normalizeProfileId as ffiNormalizeProfileId

/** Anything with a last-write timestamp; what the sync conflict rules read. */
interface Timestamped {
    val updatedAt: Long
}

/** A row with a last-write timestamp and an answer status. */
interface StatusTracked : Timestamped {
    val status: InstanceStatus
}

const val DEFAULT_PROFILE_ID: String = "self"
const val DEFAULT_PROFILE_NAME: String = "Me"

/** Canonical tag marking a Task [Reminder] as an appointment (strictly no third Kind, ADR 0001). */
const val APPOINTMENT_TAG: String = "appointment"

fun normalizeProfileId(raw: String?): String = ffiNormalizeProfileId(raw)

/** Returns true if [reminder] is a Task carrying the [APPOINTMENT_TAG] tag (never true for Medications). */
fun isAppointment(reminder: Reminder): Boolean = ffiIsAppointment(reminder.toFfi())

data class Profile(
    val id: String,
    val userId: String,
    val name: String,
    val active: Boolean,
    val createdAt: Long,
    override val updatedAt: Long,
) : Timestamped

sealed interface TimezonePolicy {
    data object FollowLocalClock : TimezonePolicy

    data class FixedZone(val zoneId: String) : TimezonePolicy
}

data class SpacingRule(
    val id: String,
    val userId: String,
    val profileId: String,
    val reminderAId: String,
    val reminderBId: String,
    val minGapMinutes: Int,
    val label: String?,
    val active: Boolean,
    val createdAt: Long,
    override val updatedAt: Long,
) : Timestamped

sealed interface PlanStepOffset {
    data class MinutesFromAnchor(val offsetMinutes: Long) : PlanStepOffset

    data class CivilDayTime(val offsetDays: Int, val time: String) : PlanStepOffset
}

enum class PlanStepAction {
    UpdateSchedule,
    OverrideOccurrence,
}

data class PlanStep(
    val id: String,
    val reminderId: String,
    val offset: PlanStepOffset,
    val action: PlanStepAction,
    val label: String?,
)

data class Plan(
    val id: String,
    val userId: String,
    val profileId: String,
    val name: String,
    val anchorAt: Long,
    val anchorDate: String?,
    val steps: List<PlanStep>,
    val active: Boolean,
    val createdAt: Long,
    override val updatedAt: Long,
) : Timestamped

data class Reminder(
    val id: String,
    val userId: String,
    val kind: ReminderKind,
    val name: String,
    val dosage: String?,
    val instructions: String?,
    val schedule: ScheduleTimes,
    val priority: Priority,
    val tags: List<String>,
    val pillsRemaining: Double?,
    val pillsPerDose: Double?,
    val refillReminderDays: Int?,
    val caregiverIds: List<String>,
    val active: Boolean,
    val createdAt: Long,
    override val updatedAt: Long,
    /** Stretches in which this Reminder is paused; see `Pause.kt`. Empty for almost every Reminder. */
    val pauses: List<PauseWindow> = emptyList(),
    /**
     * Occurrences of this Reminder that moved off the moment its Schedule produces; see
     * `OccurrenceOverride.kt`. Empty for every Reminder that has never had one.
     */
    val overrides: List<OccurrenceOverride> = emptyList(),
    /**
     * Which Notices may be proposed against this Reminder; see `Notice.kt`. Empty means
     * nothing is proposed, and the person can still apply a notice by hand.
     */
    val noticeRules: List<NoticeRule> = emptyList(),
    val profileId: String = DEFAULT_PROFILE_ID,
    val timezonePolicy: TimezonePolicy = TimezonePolicy.FollowLocalClock,
) : Timestamped

/**
 * Builds a [Reminder], applying the defaults `ReminderParser.BuildReminder`
 * uses rather than C#'s accidental zero-value defaults: priority is `normal`
 * (not the enum's zero value `critical`) and a new reminder is `active`.
 *
 * Collections are copied, so a later mutation of the caller's list cannot reach
 * into the constructed reminder.
 */
fun createReminder(
    id: String,
    userId: String,
    kind: ReminderKind,
    name: String,
    createdAt: Long,
    updatedAt: Long,
    dosage: String? = null,
    instructions: String? = null,
    schedule: ScheduleTimes = dailyTimes(emptyList()),
    priority: Priority = Priority.Normal,
    tags: List<String> = emptyList(),
    pillsRemaining: Double? = null,
    pillsPerDose: Double? = null,
    refillReminderDays: Int? = null,
    caregiverIds: List<String> = emptyList(),
    active: Boolean = true,
    pauses: List<PauseWindow> = emptyList(),
    overrides: List<OccurrenceOverride> = emptyList(),
    noticeRules: List<NoticeRule> = emptyList(),
    profileId: String = DEFAULT_PROFILE_ID,
    timezonePolicy: TimezonePolicy = TimezonePolicy.FollowLocalClock,
): Reminder =
    Reminder(
        id = id,
        userId = userId,
        kind = kind,
        name = name,
        dosage = dosage,
        instructions = instructions,
        schedule = schedule,
        priority = priority,
        tags = tags.toList(),
        pillsRemaining = pillsRemaining,
        pillsPerDose = pillsPerDose,
        refillReminderDays = refillReminderDays,
        caregiverIds = caregiverIds.toList(),
        active = active,
        createdAt = createdAt,
        updatedAt = updatedAt,
        pauses = pauses.toList(),
        overrides = overrides.toList(),
        noticeRules = noticeRules.toList(),
        profileId = profileId,
        timezonePolicy = timezonePolicy,
    )

data class ReminderInstance(
    val id: String,
    val reminderId: String,
    val userId: String,
    val reminderKind: ReminderKind,
    val scheduledTime: Long,
    override val status: InstanceStatus,
    val completedAt: Long?,
    val snoozedUntil: Long?,
    val snoozeCount: Int,
    val notes: String?,
    val createdAt: Long,
    override val updatedAt: Long,
    val unitsConsumed: Double? = null,
) : StatusTracked

/**
 * Builds a [ReminderInstance]. A freshly materialized instance is `pending`
 * with no snoozes, which is the state the adherence calculator excludes from
 * its denominator.
 */
fun createReminderInstance(
    id: String,
    reminderId: String,
    userId: String,
    reminderKind: ReminderKind,
    scheduledTime: Long,
    createdAt: Long,
    updatedAt: Long,
    status: InstanceStatus = InstanceStatus.Pending,
    completedAt: Long? = null,
    snoozedUntil: Long? = null,
    snoozeCount: Int = 0,
    notes: String? = null,
    unitsConsumed: Double? = null,
): ReminderInstance =
    ReminderInstance(
        id = id,
        reminderId = reminderId,
        userId = userId,
        reminderKind = reminderKind,
        scheduledTime = scheduledTime,
        status = status,
        completedAt = completedAt,
        snoozedUntil = snoozedUntil,
        snoozeCount = snoozeCount,
        notes = notes,
        createdAt = createdAt,
        updatedAt = updatedAt,
        unitsConsumed = unitsConsumed,
    )

data class Caregiver(
    val id: String,
    val userId: String,
    val caregiverUserId: String,
    val relationship: String?,
    val notifyForMissedMedication: Boolean,
    val notifyForMissedTask: Boolean,
    val channels: List<String>,
    val deviceTokens: List<String>,
    val createdAt: Long,
)

/**
 * Builds a [Caregiver] link. Both notification opt-ins default to off: sending
 * a third party someone's medication activity is opt-in, never inherited from
 * a default.
 */
fun createCaregiver(
    id: String,
    userId: String,
    caregiverUserId: String,
    createdAt: Long,
    relationship: String? = null,
    notifyForMissedMedication: Boolean = false,
    notifyForMissedTask: Boolean = false,
    channels: List<String> = emptyList(),
    deviceTokens: List<String> = emptyList(),
): Caregiver =
    Caregiver(
        id = id,
        userId = userId,
        caregiverUserId = caregiverUserId,
        relationship = relationship,
        notifyForMissedMedication = notifyForMissedMedication,
        notifyForMissedTask = notifyForMissedTask,
        channels = channels.toList(),
        deviceTokens = deviceTokens.toList(),
        createdAt = createdAt,
    )

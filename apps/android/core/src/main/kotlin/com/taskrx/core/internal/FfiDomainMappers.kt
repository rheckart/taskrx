package com.taskrx.core.internal

import com.taskrx.core.domain.AsNeededTimes
import com.taskrx.core.domain.CycleTimes
import com.taskrx.core.domain.DailyTimes
import com.taskrx.core.domain.InstanceAction
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.IntervalTimes
import com.taskrx.core.domain.MonthlyTimes
import com.taskrx.core.domain.MoveRefusal
import com.taskrx.core.domain.NoneTimes
import com.taskrx.core.domain.Notice
import com.taskrx.core.domain.NoticeResolution
import com.taskrx.core.domain.NoticeRule
import com.taskrx.core.domain.NotificationType
import com.taskrx.core.domain.OccurrenceOverride
import com.taskrx.core.domain.OnceTimes
import com.taskrx.core.domain.PauseWindow
import com.taskrx.core.domain.PhaseRule
import com.taskrx.core.domain.PhasedTimes
import com.taskrx.core.domain.Plan
import com.taskrx.core.domain.PlanStep
import com.taskrx.core.domain.PlanStepAction
import com.taskrx.core.domain.PlanStepOffset
import com.taskrx.core.domain.Priority
import com.taskrx.core.domain.Profile
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderAction
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.ReminderPhase
import com.taskrx.core.domain.ScheduleTimes
import com.taskrx.core.domain.SourceKind
import com.taskrx.core.domain.SpacingRule
import com.taskrx.core.domain.TimezonePolicy
import com.taskrx.core.domain.WatchedSource
import com.taskrx.core.domain.WeeklyTimes
import com.taskrx.core.events.AnswerOccurrenceInput
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import uniffi.taskrx_core.FfiAnswerOccurrenceInput
import uniffi.taskrx_core.FfiReminderPhase
import uniffi.taskrx_core.InstanceAction as FfiInstanceAction
import uniffi.taskrx_core.InstanceStatus as FfiInstanceStatus
import uniffi.taskrx_core.MoveRefusal as FfiMoveRefusal
import uniffi.taskrx_core.Notice as FfiNotice
import uniffi.taskrx_core.NoticeResolution as FfiNoticeResolution
import uniffi.taskrx_core.NoticeRule as FfiNoticeRule
import uniffi.taskrx_core.NotificationType as FfiNotificationType
import uniffi.taskrx_core.OccurrenceOverride as FfiOccurrenceOverride
import uniffi.taskrx_core.PauseWindow as FfiPauseWindow
import uniffi.taskrx_core.PhaseRule as FfiPhaseRule
import uniffi.taskrx_core.Plan as FfiPlan
import uniffi.taskrx_core.PlanStep as FfiPlanStep
import uniffi.taskrx_core.PlanStepAction as FfiPlanStepAction
import uniffi.taskrx_core.PlanStepOffset as FfiPlanStepOffset
import uniffi.taskrx_core.Priority as FfiPriority
import uniffi.taskrx_core.Profile as FfiProfile
import uniffi.taskrx_core.Reminder as FfiReminder
import uniffi.taskrx_core.ReminderAction as FfiReminderAction
import uniffi.taskrx_core.ReminderInstance as FfiReminderInstance
import uniffi.taskrx_core.ReminderKind as FfiReminderKind
import uniffi.taskrx_core.ScheduleTimes as FfiScheduleTimes
import uniffi.taskrx_core.SourceKind as FfiSourceKind
import uniffi.taskrx_core.SpacingRule as FfiSpacingRule
import uniffi.taskrx_core.TaskRxCoreException
import uniffi.taskrx_core.TimezonePolicy as FfiTimezonePolicy
import uniffi.taskrx_core.WatchedSource as FfiWatchedSource

internal val bridgeJson = Json { ignoreUnknownKeys = true }

internal fun parseJsonArray(raw: String): JsonArray = bridgeJson.parseToJsonElement(raw).jsonArray

internal fun parseJsonObject(raw: String): JsonObject = bridgeJson.parseToJsonElement(raw).jsonObject

internal fun ffiMessage(e: TaskRxCoreException): String =
    when (e) {
        is TaskRxCoreException.InvalidTimezone -> "Invalid timezone: ${e.zoneId}"
        is TaskRxCoreException.InvalidArgument -> e.detail
        is TaskRxCoreException.InvalidJson -> e.detail
        is TaskRxCoreException.Rejected -> e.detail
    }

internal fun <T> ffiCall(block: () -> T): T =
    try {
        block()
    } catch (e: TaskRxCoreException) {
        throw IllegalArgumentException(ffiMessage(e), e)
    }

internal fun ReminderKind.toFfi(): FfiReminderKind =
    when (this) {
        ReminderKind.Medication -> FfiReminderKind.MEDICATION
        ReminderKind.Task -> FfiReminderKind.TASK
    }

internal fun FfiReminderKind.toDomain(): ReminderKind =
    when (this) {
        FfiReminderKind.MEDICATION -> ReminderKind.Medication
        FfiReminderKind.TASK -> ReminderKind.Task
    }

internal fun Priority.toFfi(): FfiPriority =
    when (this) {
        Priority.Critical -> FfiPriority.CRITICAL
        Priority.High -> FfiPriority.HIGH
        Priority.Normal -> FfiPriority.NORMAL
        Priority.Low -> FfiPriority.LOW
    }

internal fun FfiPriority.toDomain(): Priority =
    when (this) {
        FfiPriority.CRITICAL -> Priority.Critical
        FfiPriority.HIGH -> Priority.High
        FfiPriority.NORMAL -> Priority.Normal
        FfiPriority.LOW -> Priority.Low
    }

internal fun InstanceStatus.toFfi(): FfiInstanceStatus =
    when (this) {
        InstanceStatus.Pending -> FfiInstanceStatus.PENDING
        InstanceStatus.Completed -> FfiInstanceStatus.COMPLETED
        InstanceStatus.Snoozed -> FfiInstanceStatus.SNOOZED
        InstanceStatus.Skipped -> FfiInstanceStatus.SKIPPED
        InstanceStatus.Missed -> FfiInstanceStatus.MISSED
    }

internal fun FfiInstanceStatus.toDomain(): InstanceStatus =
    when (this) {
        FfiInstanceStatus.PENDING -> InstanceStatus.Pending
        FfiInstanceStatus.COMPLETED -> InstanceStatus.Completed
        FfiInstanceStatus.SNOOZED -> InstanceStatus.Snoozed
        FfiInstanceStatus.SKIPPED -> InstanceStatus.Skipped
        FfiInstanceStatus.MISSED -> InstanceStatus.Missed
    }

internal fun FfiNotificationType.toDomain(): NotificationType =
    when (this) {
        FfiNotificationType.FIRED -> NotificationType.Fired
        FfiNotificationType.TAKEN -> NotificationType.Taken
        FfiNotificationType.SNOOZED -> NotificationType.Snoozed
        FfiNotificationType.SKIPPED -> NotificationType.Skipped
        FfiNotificationType.MISSED -> NotificationType.Missed
        FfiNotificationType.CAREGIVER_PINGED -> NotificationType.CaregiverPinged
    }

internal fun FfiInstanceAction.toDomain(): InstanceAction =
    when (this) {
        FfiInstanceAction.COMPLETE -> InstanceAction.Complete
        FfiInstanceAction.SKIP -> InstanceAction.Skip
        FfiInstanceAction.SNOOZE -> InstanceAction.Snooze
        FfiInstanceAction.UNDO -> InstanceAction.Undo
        FfiInstanceAction.CHANGE_COMPLETED_TIME -> InstanceAction.ChangeCompletedTime
    }

internal fun InstanceAction.toFfi(): FfiInstanceAction =
    when (this) {
        InstanceAction.Complete -> FfiInstanceAction.COMPLETE
        InstanceAction.Skip -> FfiInstanceAction.SKIP
        InstanceAction.Snooze -> FfiInstanceAction.SNOOZE
        InstanceAction.Undo -> FfiInstanceAction.UNDO
        InstanceAction.ChangeCompletedTime -> FfiInstanceAction.CHANGE_COMPLETED_TIME
    }

internal fun SourceKind.toFfi(): FfiSourceKind =
    when (this) {
        SourceKind.Email -> FfiSourceKind.EMAIL
        SourceKind.App -> FfiSourceKind.APP
        SourceKind.Share -> FfiSourceKind.SHARE
    }

internal fun FfiSourceKind.toDomain(): SourceKind =
    when (this) {
        FfiSourceKind.EMAIL -> SourceKind.Email
        FfiSourceKind.APP -> SourceKind.App
        FfiSourceKind.SHARE -> SourceKind.Share
    }

internal fun NoticeResolution.toFfi(): FfiNoticeResolution =
    when (this) {
        NoticeResolution.None -> FfiNoticeResolution.NONE
        NoticeResolution.Applied -> FfiNoticeResolution.APPLIED
        NoticeResolution.NewTask -> FfiNoticeResolution.NEW_TASK
        NoticeResolution.Dismissed -> FfiNoticeResolution.DISMISSED
    }

internal fun FfiNoticeResolution.toDomain(): NoticeResolution =
    when (this) {
        FfiNoticeResolution.NONE -> NoticeResolution.None
        FfiNoticeResolution.APPLIED -> NoticeResolution.Applied
        FfiNoticeResolution.NEW_TASK -> NoticeResolution.NewTask
        FfiNoticeResolution.DISMISSED -> NoticeResolution.Dismissed
    }

internal fun PauseWindow.toFfi(): FfiPauseWindow = FfiPauseWindow(from = from, until = until)

internal fun FfiPauseWindow.toDomain(): PauseWindow = PauseWindow(from = from, until = until)

internal fun OccurrenceOverride.toFfi(): FfiOccurrenceOverride =
    FfiOccurrenceOverride(from = from, to = to, noticeId = noticeId)

internal fun FfiOccurrenceOverride.toDomain(): OccurrenceOverride =
    OccurrenceOverride(from = from, to = to, noticeId = noticeId)

internal fun NoticeRule.toFfi(): FfiNoticeRule =
    FfiNoticeRule(sourceKind = sourceKind.toFfi(), sourceValue = sourceValue, terms = terms)

internal fun FfiNoticeRule.toDomain(): NoticeRule =
    NoticeRule(sourceKind = sourceKind.toDomain(), sourceValue = sourceValue, terms = terms)

internal fun PhaseRule.toFfi(): FfiPhaseRule =
    FfiPhaseRule(durationDays = durationDays, times = times, doseUnits = doseUnits)

internal fun FfiPhaseRule.toDomain(): PhaseRule =
    PhaseRule(durationDays = durationDays, times = times, doseUnits = doseUnits)

internal fun ScheduleTimes.toFfi(): FfiScheduleTimes =
    when (this) {
        is DailyTimes -> FfiScheduleTimes.Daily(times)
        is IntervalTimes -> FfiScheduleTimes.Interval(hours, startAt)
        is WeeklyTimes -> FfiScheduleTimes.Weekly(daysOfWeek, times)
        is MonthlyTimes -> FfiScheduleTimes.Monthly(daysOfMonth, times)
        is OnceTimes -> FfiScheduleTimes.Once(at)
        NoneTimes -> FfiScheduleTimes.None
        is AsNeededTimes -> FfiScheduleTimes.AsNeeded(minGapMinutes, maxPer24h)
        is CycleTimes -> FfiScheduleTimes.Cycle(anchorDate, activeDays, offDays, times, doseUnits)
        is PhasedTimes -> FfiScheduleTimes.Phased(anchorDate, phases.map(PhaseRule::toFfi))
    }

internal fun FfiScheduleTimes.toDomain(): ScheduleTimes =
    when (this) {
        is FfiScheduleTimes.Daily -> DailyTimes(times)
        is FfiScheduleTimes.Interval -> IntervalTimes(hours, startAt)
        is FfiScheduleTimes.Weekly -> WeeklyTimes(daysOfWeek, times)
        is FfiScheduleTimes.Monthly -> MonthlyTimes(daysOfMonth, times)
        is FfiScheduleTimes.Once -> OnceTimes(at)
        FfiScheduleTimes.None -> NoneTimes
        is FfiScheduleTimes.AsNeeded -> AsNeededTimes(minGapMinutes, maxPer24h)
        is FfiScheduleTimes.Cycle -> CycleTimes(anchorDate, activeDays, offDays, times, doseUnits)
        is FfiScheduleTimes.Phased -> PhasedTimes(anchorDate, phases.map(FfiPhaseRule::toDomain))
    }

internal fun FfiMoveRefusal.toDomain(): MoveRefusal =
    when (this) {
        FfiMoveRefusal.NOT_A_TASK -> MoveRefusal.NotATask
        FfiMoveRefusal.NOT_AFTER -> MoveRefusal.NotAfter
        FfiMoveRefusal.IN_THE_PAST -> MoveRefusal.InThePast
        FfiMoveRefusal.TOO_LATE -> MoveRefusal.TooLate
        FfiMoveRefusal.ALREADY_ANSWERED -> MoveRefusal.AlreadyAnswered
        FfiMoveRefusal.IN_PROGRESS -> MoveRefusal.InProgress
        FfiMoveRefusal.IN_A_PAUSE -> MoveRefusal.InAPause
    }

internal fun MoveRefusal.toFfi(): FfiMoveRefusal =
    when (this) {
        MoveRefusal.NotATask -> FfiMoveRefusal.NOT_A_TASK
        MoveRefusal.NotAfter -> FfiMoveRefusal.NOT_AFTER
        MoveRefusal.InThePast -> FfiMoveRefusal.IN_THE_PAST
        MoveRefusal.TooLate -> FfiMoveRefusal.TOO_LATE
        MoveRefusal.AlreadyAnswered -> FfiMoveRefusal.ALREADY_ANSWERED
        MoveRefusal.InProgress -> FfiMoveRefusal.IN_PROGRESS
        MoveRefusal.InAPause -> FfiMoveRefusal.IN_A_PAUSE
    }

internal fun TimezonePolicy.toFfi(): FfiTimezonePolicy =
    when (this) {
        TimezonePolicy.FollowLocalClock -> FfiTimezonePolicy.FollowLocalClock
        is TimezonePolicy.FixedZone -> FfiTimezonePolicy.FixedZone(zoneId)
    }

internal fun FfiTimezonePolicy.toDomain(): TimezonePolicy =
    when (this) {
        FfiTimezonePolicy.FollowLocalClock -> TimezonePolicy.FollowLocalClock
        is FfiTimezonePolicy.FixedZone -> TimezonePolicy.FixedZone(zoneId)
    }

internal fun FfiReminderPhase.toDomain(): ReminderPhase =
    when (this) {
        FfiReminderPhase.Active -> ReminderPhase.Active
        is FfiReminderPhase.Paused -> ReminderPhase.Paused(window.toDomain())
        FfiReminderPhase.CourseCompleted -> ReminderPhase.CourseCompleted
        FfiReminderPhase.Stopped -> ReminderPhase.Stopped
    }

internal fun ReminderPhase.toFfi(): FfiReminderPhase =
    when (this) {
        ReminderPhase.Active -> FfiReminderPhase.Active
        is ReminderPhase.Paused -> FfiReminderPhase.Paused(window.toFfi())
        ReminderPhase.CourseCompleted -> FfiReminderPhase.CourseCompleted
        ReminderPhase.Stopped -> FfiReminderPhase.Stopped
    }

internal fun FfiReminderAction.toDomain(): ReminderAction =
    when (this) {
        FfiReminderAction.PAUSE -> ReminderAction.Pause
        FfiReminderAction.RESUME -> ReminderAction.Resume
        FfiReminderAction.STOP -> ReminderAction.Stop
    }

internal fun Reminder.toFfi(): FfiReminder =
    FfiReminder(
        id = id,
        userId = userId,
        profileId = profileId,
        kind = kind.toFfi(),
        name = name,
        dosage = dosage,
        instructions = instructions,
        schedule = schedule.toFfi(),
        timezonePolicy = timezonePolicy.toFfi(),
        priority = priority.toFfi(),
        tags = tags,
        pillsRemaining = pillsRemaining,
        pillsPerDose = pillsPerDose,
        refillReminderDays = refillReminderDays,
        caregiverIds = caregiverIds,
        active = active,
        createdAt = createdAt,
        updatedAt = updatedAt,
        pauses = pauses.map(PauseWindow::toFfi),
        overrides = overrides.map(OccurrenceOverride::toFfi),
        noticeRules = noticeRules.map(NoticeRule::toFfi),
    )

internal fun FfiReminder.toDomain(): Reminder =
    Reminder(
        id = id,
        userId = userId,
        kind = kind.toDomain(),
        name = name,
        dosage = dosage,
        instructions = instructions,
        schedule = schedule.toDomain(),
        priority = priority.toDomain(),
        tags = tags,
        pillsRemaining = pillsRemaining,
        pillsPerDose = pillsPerDose,
        refillReminderDays = refillReminderDays,
        caregiverIds = caregiverIds,
        active = active,
        createdAt = createdAt,
        updatedAt = updatedAt,
        pauses = pauses.map(FfiPauseWindow::toDomain),
        overrides = overrides.map(FfiOccurrenceOverride::toDomain),
        noticeRules = noticeRules.map(FfiNoticeRule::toDomain),
        profileId = profileId,
        timezonePolicy = timezonePolicy.toDomain(),
    )

internal fun ReminderInstance.toFfi(): FfiReminderInstance =
    FfiReminderInstance(
        id = id,
        reminderId = reminderId,
        userId = userId,
        reminderKind = reminderKind.toFfi(),
        scheduledTime = scheduledTime,
        status = status.toFfi(),
        completedAt = completedAt,
        snoozedUntil = snoozedUntil,
        snoozeCount = snoozeCount,
        notes = notes,
        unitsConsumed = unitsConsumed,
        createdAt = createdAt,
        updatedAt = updatedAt,
    )

internal fun FfiReminderInstance.toDomain(): ReminderInstance =
    ReminderInstance(
        id = id,
        reminderId = reminderId,
        userId = userId,
        reminderKind = reminderKind.toDomain(),
        scheduledTime = scheduledTime,
        status = status.toDomain(),
        completedAt = completedAt,
        snoozedUntil = snoozedUntil,
        snoozeCount = snoozeCount,
        notes = notes,
        createdAt = createdAt,
        updatedAt = updatedAt,
        unitsConsumed = unitsConsumed,
    )

internal fun AnswerOccurrenceInput.toFfi(): FfiAnswerOccurrenceInput =
    FfiAnswerOccurrenceInput(
        instanceId = instanceId,
        reminderId = reminderId,
        userId = userId,
        reminderKind = reminderKind.toFfi(),
        scheduledTime = scheduledTime,
        status = status.toFfi(),
        completedAt = completedAt,
        snoozedUntil = snoozedUntil,
        snoozeCountDelta = snoozeCountDelta,
        notes = notes,
        unitsConsumed = unitsConsumed,
        createdAt = createdAt,
        updatedAt = updatedAt,
    )

internal fun Notice.toFfi(): FfiNotice =
    FfiNotice(
        id = id,
        userId = userId,
        sourceKind = sourceKind.toFfi(),
        sourceValue = sourceValue,
        title = title,
        sentence = sentence,
        receivedAt = receivedAt,
        externalId = externalId,
        resolution = resolution.toFfi(),
        resolvedAt = resolvedAt,
        createdAt = createdAt,
        updatedAt = updatedAt,
    )

internal fun FfiNotice.toDomain(): Notice =
    Notice(
        id = id,
        userId = userId,
        sourceKind = sourceKind.toDomain(),
        sourceValue = sourceValue,
        title = title,
        sentence = sentence,
        receivedAt = receivedAt,
        externalId = externalId,
        resolution = resolution.toDomain(),
        resolvedAt = resolvedAt,
        createdAt = createdAt,
        updatedAt = updatedAt,
    )

internal fun WatchedSource.toFfi(): FfiWatchedSource =
    FfiWatchedSource(
        id = id,
        userId = userId,
        kind = kind.toFfi(),
        value = value,
        label = label,
        createdAt = createdAt,
        updatedAt = updatedAt,
    )

internal fun FfiWatchedSource.toDomain(): WatchedSource =
    WatchedSource(
        id = id,
        userId = userId,
        kind = kind.toDomain(),
        value = value,
        label = label,
        createdAt = createdAt,
        updatedAt = updatedAt,
    )

internal fun Profile.toFfi(): FfiProfile =
    FfiProfile(
        id = id,
        userId = userId,
        name = name,
        active = active,
        createdAt = createdAt,
        updatedAt = updatedAt,
    )

internal fun FfiProfile.toDomain(): Profile =
    Profile(
        id = id,
        userId = userId,
        name = name,
        active = active,
        createdAt = createdAt,
        updatedAt = updatedAt,
    )

internal fun SpacingRule.toFfi(): FfiSpacingRule =
    FfiSpacingRule(
        id = id,
        userId = userId,
        profileId = profileId,
        reminderAId = reminderAId,
        reminderBId = reminderBId,
        minGapMinutes = minGapMinutes,
        label = label,
        active = active,
        createdAt = createdAt,
        updatedAt = updatedAt,
    )

internal fun FfiSpacingRule.toDomain(): SpacingRule =
    SpacingRule(
        id = id,
        userId = userId,
        profileId = profileId,
        reminderAId = reminderAId,
        reminderBId = reminderBId,
        minGapMinutes = minGapMinutes,
        label = label,
        active = active,
        createdAt = createdAt,
        updatedAt = updatedAt,
    )

internal fun PlanStepOffset.toFfi(): FfiPlanStepOffset =
    when (this) {
        is PlanStepOffset.MinutesFromAnchor -> FfiPlanStepOffset.MinutesFromAnchor(offsetMinutes)
        is PlanStepOffset.CivilDayTime -> FfiPlanStepOffset.CivilDayTime(offsetDays, time)
    }

internal fun FfiPlanStepOffset.toDomain(): PlanStepOffset =
    when (this) {
        is FfiPlanStepOffset.MinutesFromAnchor -> PlanStepOffset.MinutesFromAnchor(offsetMinutes)
        is FfiPlanStepOffset.CivilDayTime -> PlanStepOffset.CivilDayTime(offsetDays, time)
    }

internal fun PlanStepAction.toFfi(): FfiPlanStepAction =
    when (this) {
        PlanStepAction.UpdateSchedule -> FfiPlanStepAction.UPDATE_SCHEDULE
        PlanStepAction.OverrideOccurrence -> FfiPlanStepAction.OVERRIDE_OCCURRENCE
    }

internal fun FfiPlanStepAction.toDomain(): PlanStepAction =
    when (this) {
        FfiPlanStepAction.UPDATE_SCHEDULE -> PlanStepAction.UpdateSchedule
        FfiPlanStepAction.OVERRIDE_OCCURRENCE -> PlanStepAction.OverrideOccurrence
    }

internal fun PlanStep.toFfi(): FfiPlanStep =
    FfiPlanStep(
        id = id,
        reminderId = reminderId,
        offset = offset.toFfi(),
        action = action.toFfi(),
        label = label,
    )

internal fun FfiPlanStep.toDomain(): PlanStep =
    PlanStep(
        id = id,
        reminderId = reminderId,
        offset = offset.toDomain(),
        action = action.toDomain(),
        label = label,
    )

internal fun Plan.toFfi(): FfiPlan =
    FfiPlan(
        id = id,
        userId = userId,
        profileId = profileId,
        name = name,
        anchorAt = anchorAt,
        anchorDate = anchorDate,
        steps = steps.map(PlanStep::toFfi),
        active = active,
        createdAt = createdAt,
        updatedAt = updatedAt,
    )

internal fun FfiPlan.toDomain(): Plan =
    Plan(
        id = id,
        userId = userId,
        profileId = profileId,
        name = name,
        anchorAt = anchorAt,
        anchorDate = anchorDate,
        steps = steps.map(FfiPlanStep::toDomain),
        active = active,
        createdAt = createdAt,
        updatedAt = updatedAt,
    )

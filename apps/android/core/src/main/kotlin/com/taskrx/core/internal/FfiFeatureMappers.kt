package com.taskrx.core.internal

import com.taskrx.core.barcode.NdcBarcodeFormat
import com.taskrx.core.barcode.NdcErrorKind
import com.taskrx.core.barcode.NdcNormalization
import com.taskrx.core.barcode.NdcParseResult
import com.taskrx.core.notices.DEFAULT_NOTICE_TIME
import com.taskrx.core.notices.Proposal
import com.taskrx.core.notices.ProposalRefusal
import com.taskrx.core.notices.UnreadReason
import com.taskrx.core.notifications.ArmedNotification
import com.taskrx.core.notifications.ChannelImportance
import com.taskrx.core.notifications.Mechanism
import com.taskrx.core.notifications.NagPolicy
import com.taskrx.core.notifications.NagSlot
import com.taskrx.core.notifications.NotificationSpec
import com.taskrx.core.notifications.ParsedNagId
import com.taskrx.core.notifications.PermissionGap
import com.taskrx.core.notifications.PermissionGateInput
import com.taskrx.core.notifications.PermissionRemedy
import com.taskrx.core.notifications.PermissionSeverity
import com.taskrx.core.notifications.PermissionSnapshot
import com.taskrx.core.notifications.PermissionSnapshotInput
import com.taskrx.core.notifications.PermissionStatus
import com.taskrx.core.notifications.RearmCause
import com.taskrx.core.notifications.TapOutcome
import com.taskrx.core.notifications.TapTarget
import com.taskrx.core.notifications.Tier
import com.taskrx.core.parser.ReminderDraft
import com.taskrx.core.plan.PlanProposal
import com.taskrx.core.plan.PlanProposalRefusal
import com.taskrx.core.plan.PlanProposedChange
import com.taskrx.core.refill.SupplyNeed
import com.taskrx.core.schedule.ScheduledOccurrence
import com.taskrx.core.spacing.SpacingStatus
import com.taskrx.core.spacing.SpacingWait
import com.taskrx.core.template.Template
import com.taskrx.core.template.TemplateDraft
import com.taskrx.core.timeline.TimelineRow
import java.time.LocalDate
import java.time.LocalTime
import uniffi.taskrx_core.ArmedNotification as FfiArmedNotification
import uniffi.taskrx_core.ChannelImportance as FfiChannelImportance
import uniffi.taskrx_core.FfiLocalDate
import uniffi.taskrx_core.FfiLocalTime
import uniffi.taskrx_core.FfiProposal
import uniffi.taskrx_core.FfiProposalRefusal
import uniffi.taskrx_core.Mechanism as FfiMechanism
import uniffi.taskrx_core.NagPolicy as FfiNagPolicy
import uniffi.taskrx_core.NagSlot as FfiNagSlot
import uniffi.taskrx_core.NdcBarcodeFormat as FfiNdcBarcodeFormat
import uniffi.taskrx_core.NdcErrorKind as FfiNdcErrorKind
import uniffi.taskrx_core.NdcNormalization as FfiNdcNormalization
import uniffi.taskrx_core.NdcParseResult as FfiNdcParseResult
import uniffi.taskrx_core.NotificationSpec as FfiNotificationSpec
import uniffi.taskrx_core.ParsedNagId as FfiParsedNagId
import uniffi.taskrx_core.PermissionGap as FfiPermissionGap
import uniffi.taskrx_core.PermissionGateInput as FfiPermissionGateInput
import uniffi.taskrx_core.PermissionRemedy as FfiPermissionRemedy
import uniffi.taskrx_core.PermissionSeverity as FfiPermissionSeverity
import uniffi.taskrx_core.PermissionSnapshot as FfiPermissionSnapshot
import uniffi.taskrx_core.PermissionSnapshotInput as FfiPermissionSnapshotInput
import uniffi.taskrx_core.PermissionStatus as FfiPermissionStatus
import uniffi.taskrx_core.PlanProposal as FfiPlanProposal
import uniffi.taskrx_core.PlanProposalRefusal as FfiPlanProposalRefusal
import uniffi.taskrx_core.PlanProposedChange as FfiPlanProposedChange
import uniffi.taskrx_core.RearmCause as FfiRearmCause
import uniffi.taskrx_core.Reminder as FfiReminder
import uniffi.taskrx_core.ReminderDraft as FfiReminderDraft
import uniffi.taskrx_core.ScheduledOccurrence as FfiScheduledOccurrence
import uniffi.taskrx_core.SpacingStatus as FfiSpacingStatus
import uniffi.taskrx_core.SpacingWait as FfiSpacingWait
import uniffi.taskrx_core.SupplyNeed as FfiSupplyNeed
import uniffi.taskrx_core.TapOutcome as FfiTapOutcome
import uniffi.taskrx_core.TapTarget as FfiTapTarget
import uniffi.taskrx_core.Template as FfiTemplate
import uniffi.taskrx_core.TemplateDraft as FfiTemplateDraft
import uniffi.taskrx_core.Tier as FfiTier
import uniffi.taskrx_core.TimelineRow as FfiTimelineRow
import uniffi.taskrx_core.UnreadReason as FfiUnreadReason

internal fun FfiLocalDate.toDomain(): LocalDate = LocalDate.of(year, month, day)

internal fun LocalDate.toFfi(): FfiLocalDate = FfiLocalDate(year, monthValue, dayOfMonth)

internal fun FfiLocalTime.toDomain(): LocalTime = LocalTime.of(hour, minute)

internal fun LocalTime.toFfi(): FfiLocalTime = FfiLocalTime(hour, minute)

internal fun FfiScheduledOccurrence.toDomain(): ScheduledOccurrence =
    ScheduledOccurrence(
        occurrenceId = occurrenceId,
        reminderId = reminderId,
        name = name,
        dosage = dosage,
        fireAt = fireAt,
        doseUnits = doseUnits,
        profileId = profileId,
    )

internal fun ScheduledOccurrence.toFfi(): FfiScheduledOccurrence =
    FfiScheduledOccurrence(
        occurrenceId = occurrenceId,
        reminderId = reminderId,
        profileId = profileId,
        name = name,
        dosage = dosage,
        fireAt = fireAt,
        doseUnits = doseUnits,
    )

internal fun FfiSupplyNeed.toDomain(): SupplyNeed =
    SupplyNeed(
        reminderId = reminderId,
        name = name,
        dosage = dosage,
        occurrenceCount = occurrenceCount,
        unitsNeeded = unitsNeeded,
        pillsRemaining = pillsRemaining,
        shortfallUnits = shortfallUnits,
        profileId = profileId,
    )

internal fun TimelineRow.toFfi(): FfiTimelineRow =
    FfiTimelineRow(
        reminderId = reminderId,
        instanceId = instanceId,
        profileId = profileId,
        name = name,
        dosage = dosage,
        kind = kind.toFfi(),
        scheduledTime = scheduledTime,
        status = status.toFfi(),
        snoozedUntil = snoozedUntil,
        isNext = isNext,
        completedAt = completedAt,
        doseUnits = doseUnits,
    )

internal fun FfiTimelineRow.toDomain(): TimelineRow =
    TimelineRow(
        reminderId = reminderId,
        instanceId = instanceId,
        name = name,
        dosage = dosage,
        kind = kind.toDomain(),
        scheduledTime = scheduledTime,
        status = status.toDomain(),
        snoozedUntil = snoozedUntil,
        isNext = isNext,
        completedAt = completedAt,
        doseUnits = doseUnits,
        profileId = profileId,
    )

internal fun Tier.toFfi(): FfiTier =
    when (this) {
        Tier.Medication -> FfiTier.MEDICATION
        Tier.Task -> FfiTier.TASK
    }

internal fun FfiTier.toDomain(): Tier =
    when (this) {
        FfiTier.MEDICATION -> Tier.Medication
        FfiTier.TASK -> Tier.Task
    }

internal fun FfiChannelImportance.toDomain(): ChannelImportance =
    when (this) {
        FfiChannelImportance.HIGH -> ChannelImportance.High
        FfiChannelImportance.DEFAULT -> ChannelImportance.Default
    }

internal fun FfiMechanism.toDomain(): Mechanism =
    when (this) {
        FfiMechanism.ALARM_CLOCK -> Mechanism.AlarmClock
        FfiMechanism.WORK_REQUEST -> Mechanism.WorkRequest
    }

internal fun FfiNotificationSpec.toDomain(): NotificationSpec =
    NotificationSpec(
        id = id,
        tier = tier.toDomain(),
        fireAt = fireAt,
        title = title,
        body = body,
        reminderId = reminderId,
        scheduledTime = scheduledTime,
        snoozed = snoozed,
        asNeeded = asNeeded,
        profileId = profileId,
        batchGroup = batchGroup,
    )

internal fun NotificationSpec.toFfi(): FfiNotificationSpec =
    FfiNotificationSpec(
        id = id,
        tier = tier.toFfi(),
        fireAt = fireAt,
        title = title,
        body = body,
        reminderId = reminderId,
        profileId = profileId,
        scheduledTime = scheduledTime,
        snoozed = snoozed,
        asNeeded = asNeeded,
        batchGroup = batchGroup,
    )

internal fun ArmedNotification.toFfi(): FfiArmedNotification =
    FfiArmedNotification(id = id, tier = tier.toFfi(), degraded = degraded)

internal fun RearmCause.toFfi(): FfiRearmCause =
    when (this) {
        RearmCause.Boot -> FfiRearmCause.BOOT
        RearmCause.PackageReplaced -> FfiRearmCause.PACKAGE_REPLACED
        RearmCause.TimeChanged -> FfiRearmCause.TIME_CHANGED
        RearmCause.ExactAlarmPermissionChanged -> FfiRearmCause.EXACT_ALARM_PERMISSION_CHANGED
    }

internal fun FfiRearmCause.toDomain(): RearmCause =
    when (this) {
        FfiRearmCause.BOOT -> RearmCause.Boot
        FfiRearmCause.PACKAGE_REPLACED -> RearmCause.PackageReplaced
        FfiRearmCause.TIME_CHANGED -> RearmCause.TimeChanged
        FfiRearmCause.EXACT_ALARM_PERMISSION_CHANGED -> RearmCause.ExactAlarmPermissionChanged
    }

internal fun TapTarget.toFfi(): FfiTapTarget = FfiTapTarget(reminderId, scheduledTime)

internal fun FfiTapTarget.toDomain(): TapTarget = TapTarget(reminderId, scheduledTime)

internal fun TapOutcome.toFfi(): FfiTapOutcome =
    when (this) {
        is TapOutcome.Ignored -> FfiTapOutcome.Ignored(action)
        TapOutcome.NoUsableData -> FfiTapOutcome.NoUsableData
        is TapOutcome.Navigate -> FfiTapOutcome.Navigate(target.toFfi(), route)
        is TapOutcome.Open -> FfiTapOutcome.Open(route)
    }

internal fun FfiTapOutcome.toDomain(): TapOutcome =
    when (this) {
        is FfiTapOutcome.Ignored -> TapOutcome.Ignored(action)
        FfiTapOutcome.NoUsableData -> TapOutcome.NoUsableData
        is FfiTapOutcome.Navigate -> TapOutcome.Navigate(target.toDomain(), route)
        is FfiTapOutcome.Open -> TapOutcome.Open(route)
    }

internal fun PermissionStatus.toFfi(): FfiPermissionStatus =
    when (this) {
        PermissionStatus.Authorized -> FfiPermissionStatus.AUTHORIZED
        PermissionStatus.Denied -> FfiPermissionStatus.DENIED
        PermissionStatus.Partial -> FfiPermissionStatus.PARTIAL
        PermissionStatus.Undetermined -> FfiPermissionStatus.UNDETERMINED
    }

internal fun FfiPermissionStatus.toDomain(): PermissionStatus =
    when (this) {
        FfiPermissionStatus.AUTHORIZED -> PermissionStatus.Authorized
        FfiPermissionStatus.DENIED -> PermissionStatus.Denied
        FfiPermissionStatus.PARTIAL -> PermissionStatus.Partial
        FfiPermissionStatus.UNDETERMINED -> PermissionStatus.Undetermined
    }

internal fun PermissionSnapshotInput.toFfi(): FfiPermissionSnapshotInput =
    FfiPermissionSnapshotInput(notificationAuthorization, androidAlarm)

internal fun PermissionSnapshot.toFfi(): FfiPermissionSnapshot =
    FfiPermissionSnapshot(status.toFfi(), notificationGranted, exactAlarmGranted)

internal fun FfiPermissionSnapshot.toDomain(): PermissionSnapshot =
    PermissionSnapshot(status.toDomain(), notificationGranted, exactAlarmGranted)

internal fun PermissionGateInput.toFfi(): FfiPermissionGateInput =
    FfiPermissionGateInput(snapshot.toFfi(), asked)

internal fun FfiPermissionSeverity.toDomain(): PermissionSeverity =
    when (this) {
        FfiPermissionSeverity.BLOCKING -> PermissionSeverity.Blocking
        FfiPermissionSeverity.DEGRADED -> PermissionSeverity.Degraded
    }

internal fun FfiPermissionRemedy.toDomain(): PermissionRemedy =
    when (this) {
        FfiPermissionRemedy.REQUEST -> PermissionRemedy.Request
        FfiPermissionRemedy.NOTIFICATION_SETTINGS -> PermissionRemedy.NotificationSettings
        FfiPermissionRemedy.ALARM_SETTINGS -> PermissionRemedy.AlarmSettings
    }

internal fun FfiPermissionGap.toDomain(): PermissionGap =
    PermissionGap(
        severity = severity.toDomain(),
        title = title,
        body = body,
        remedy = remedy.toDomain(),
        remedyLabel = remedyLabel,
    )

internal fun FfiUnreadReason.toDomain(): UnreadReason =
    when (this) {
        FfiUnreadReason.NO_DATE -> UnreadReason.NoDate
        FfiUnreadReason.AMBIGUOUS -> UnreadReason.Ambiguous
        FfiUnreadReason.COMPETING -> UnreadReason.Competing
        FfiUnreadReason.IMPOSSIBLE -> UnreadReason.Impossible
    }

internal fun FfiProposalRefusal.toDomain(): ProposalRefusal =
    when (this) {
        FfiProposalRefusal.NoOccurrence -> ProposalRefusal.NoOccurrence
        is FfiProposalRefusal.Move -> ProposalRefusal.Move(reason.toDomain())
    }

internal fun FfiProposal.toDomain(reminder: com.taskrx.core.domain.Reminder): Proposal =
    Proposal(
        reminder = reminder,
        from = from,
        to = to,
        date = date.toDomain(),
        time = time?.toDomain(),
        matchedText = matchedText,
        refusal = refusal?.toDomain(),
    )

internal fun ReminderDraft.toFfi(): FfiReminderDraft =
    FfiReminderDraft(
        kind = kind.toFfi(),
        name = name,
        schedule = schedule.toFfi(),
        priority = priority.toFfi(),
        dosage = dosage,
        instructions = instructions,
        pillsRemaining = pillsRemaining,
        pillsPerDose = pillsPerDose,
        refillReminderDays = refillReminderDays,
        rxcui = rxcui,
        unparsedTokens = unparsedTokens,
    )

internal fun FfiReminderDraft.toDomain(): ReminderDraft =
    ReminderDraft(
        kind = kind.toDomain(),
        name = name,
        schedule = schedule.toDomain(),
        priority = priority.toDomain(),
        dosage = dosage,
        instructions = instructions,
        pillsRemaining = pillsRemaining,
        pillsPerDose = pillsPerDose,
        refillReminderDays = refillReminderDays,
        rxcui = rxcui,
        unparsedTokens = unparsedTokens,
    )

internal fun SpacingWait.toFfi(): FfiSpacingWait =
    FfiSpacingWait(
        ruleId = ruleId,
        partnerReminderId = partnerReminderId,
        minGapMinutes = minGapMinutes,
        label = label,
        partnerCompletedAt = partnerCompletedAt,
        readyAt = readyAt,
    )

internal fun FfiSpacingWait.toDomain(): SpacingWait =
    SpacingWait(
        ruleId = ruleId,
        partnerReminderId = partnerReminderId,
        minGapMinutes = minGapMinutes,
        label = label,
        partnerCompletedAt = partnerCompletedAt,
        readyAt = readyAt,
    )

internal fun SpacingStatus.toFfi(): FfiSpacingStatus =
    FfiSpacingStatus(
        reminderId = reminderId,
        profileId = profileId,
        readyAt = readyAt,
        activeWaits = activeWaits.map(SpacingWait::toFfi),
    )

internal fun FfiSpacingStatus.toDomain(): SpacingStatus =
    SpacingStatus(
        reminderId = reminderId,
        profileId = profileId,
        readyAt = readyAt,
        activeWaits = activeWaits.map(FfiSpacingWait::toDomain),
    )

internal fun PlanProposedChange.toFfi(): FfiPlanProposedChange =
    when (this) {
        is PlanProposedChange.UpdateSchedule -> FfiPlanProposedChange.UpdateSchedule(schedule.toFfi())
        is PlanProposedChange.AddOverride -> FfiPlanProposedChange.AddOverride(occurrenceOverride.toFfi())
    }

internal fun FfiPlanProposedChange.toDomain(): PlanProposedChange =
    when (this) {
        is FfiPlanProposedChange.UpdateSchedule -> PlanProposedChange.UpdateSchedule(schedule.toDomain())
        is FfiPlanProposedChange.AddOverride -> PlanProposedChange.AddOverride(occurrenceOverride.toDomain())
    }

internal fun PlanProposalRefusal.toFfi(): FfiPlanProposalRefusal =
    when (this) {
        PlanProposalRefusal.ReminderNotFound -> FfiPlanProposalRefusal.ReminderNotFound
        PlanProposalRefusal.ReminderStopped -> FfiPlanProposalRefusal.ReminderStopped
        PlanProposalRefusal.ProfileMismatch -> FfiPlanProposalRefusal.ProfileMismatch
        PlanProposalRefusal.InvalidOffset -> FfiPlanProposalRefusal.InvalidOffset
        PlanProposalRefusal.UnsupportedSchedule -> FfiPlanProposalRefusal.UnsupportedSchedule
        PlanProposalRefusal.NoChange -> FfiPlanProposalRefusal.NoChange
        PlanProposalRefusal.InThePast -> FfiPlanProposalRefusal.InThePast
        PlanProposalRefusal.NoOccurrence -> FfiPlanProposalRefusal.NoOccurrence
        is PlanProposalRefusal.Move -> FfiPlanProposalRefusal.Move(reason.toFfi())
    }

internal fun FfiPlanProposalRefusal.toDomain(): PlanProposalRefusal =
    when (this) {
        FfiPlanProposalRefusal.ReminderNotFound -> PlanProposalRefusal.ReminderNotFound
        FfiPlanProposalRefusal.ReminderStopped -> PlanProposalRefusal.ReminderStopped
        FfiPlanProposalRefusal.ProfileMismatch -> PlanProposalRefusal.ProfileMismatch
        FfiPlanProposalRefusal.InvalidOffset -> PlanProposalRefusal.InvalidOffset
        FfiPlanProposalRefusal.UnsupportedSchedule -> PlanProposalRefusal.UnsupportedSchedule
        FfiPlanProposalRefusal.NoChange -> PlanProposalRefusal.NoChange
        FfiPlanProposalRefusal.InThePast -> PlanProposalRefusal.InThePast
        FfiPlanProposalRefusal.NoOccurrence -> PlanProposalRefusal.NoOccurrence
        is FfiPlanProposalRefusal.Move -> PlanProposalRefusal.Move(reason.toDomain())
    }

internal fun PlanProposal.toFfi(): FfiPlanProposal =
    FfiPlanProposal(
        planId = planId,
        profileId = profileId,
        stepId = stepId,
        reminderId = reminderId,
        reminderName = reminderName,
        reminderKind = reminderKind?.toFfi(),
        label = label,
        proposedAt = proposedAt,
        proposedDate = proposedDate,
        change = change?.toFfi(),
        refusal = refusal?.toFfi(),
    )

internal fun FfiPlanProposal.toDomain(): PlanProposal =
    PlanProposal(
        planId = planId,
        profileId = profileId,
        stepId = stepId,
        reminderId = reminderId,
        reminderName = reminderName,
        reminderKind = reminderKind?.toDomain(),
        label = label,
        proposedAt = proposedAt,
        proposedDate = proposedDate,
        change = change?.toDomain(),
        refusal = refusal?.toDomain(),
    )

internal fun NagPolicy.toFfi(): FfiNagPolicy =
    FfiNagPolicy(
        offsetsMinutes = offsetsMinutes,
        maxNags = maxNags,
        gracePeriodMs = gracePeriodMs,
    )

internal fun FfiNagPolicy.toDomain(): NagPolicy =
    NagPolicy(
        offsetsMinutes = offsetsMinutes,
        maxNags = maxNags,
        gracePeriodMs = gracePeriodMs,
    )

internal fun FfiParsedNagId.toDomain(): ParsedNagId =
    ParsedNagId(
        reminderId = reminderId,
        scheduledTime = scheduledTime,
        index = index,
    )

internal fun FfiNagSlot.toDomain(): NagSlot =
    NagSlot(
        index = index,
        total = total,
        fireAt = fireAt,
    )

internal fun FfiNdcBarcodeFormat.toDomain(): NdcBarcodeFormat =
    when (this) {
        FfiNdcBarcodeFormat.NDC11 -> NdcBarcodeFormat.Ndc11
        FfiNdcBarcodeFormat.NDC11_HYPHENATED -> NdcBarcodeFormat.Ndc11Hyphenated
        FfiNdcBarcodeFormat.NDC10_HYPHENATED442 -> NdcBarcodeFormat.Ndc10Hyphenated442
        FfiNdcBarcodeFormat.NDC10_HYPHENATED532 -> NdcBarcodeFormat.Ndc10Hyphenated532
        FfiNdcBarcodeFormat.NDC10_HYPHENATED541 -> NdcBarcodeFormat.Ndc10Hyphenated541
        FfiNdcBarcodeFormat.NDC10_RAW -> NdcBarcodeFormat.Ndc10Raw
        FfiNdcBarcodeFormat.UPC_A -> NdcBarcodeFormat.UpcA
        FfiNdcBarcodeFormat.EAN13 -> NdcBarcodeFormat.Ean13
        FfiNdcBarcodeFormat.GTIN14 -> NdcBarcodeFormat.Gtin14
        FfiNdcBarcodeFormat.GS1_DATA_MATRIX -> NdcBarcodeFormat.Gs1DataMatrix
    }

internal fun FfiNdcErrorKind.toDomain(): NdcErrorKind =
    when (this) {
        FfiNdcErrorKind.EMPTY -> NdcErrorKind.Empty
        FfiNdcErrorKind.INVALID_FORMAT -> NdcErrorKind.InvalidFormat
        FfiNdcErrorKind.INVALID_CHECK_DIGIT -> NdcErrorKind.InvalidCheckDigit
        FfiNdcErrorKind.NOT_US_NDC_PREFIX -> NdcErrorKind.NotUsNdcPrefix
    }

internal fun FfiNdcNormalization.toDomain(): NdcNormalization =
    NdcNormalization(
        format = format.toDomain(),
        canonicalNdc11 = canonicalNdc11,
        candidatesNdc11 = candidatesNdc11,
        formattedCandidates = formattedCandidates,
        rawNdc10 = rawNdc10,
    )

internal fun FfiNdcParseResult.toDomain(): NdcParseResult =
    when (this) {
        is FfiNdcParseResult.Valid -> NdcParseResult.Valid(normalization.toDomain())
        is FfiNdcParseResult.Invalid -> NdcParseResult.Invalid(kind.toDomain(), reason)
    }

internal fun Template.toFfi(): FfiTemplate =
    FfiTemplate(
        id = id,
        userId = userId,
        name = name,
        kind = kind.toFfi(),
        dosage = dosage,
        instructions = instructions,
        schedule = schedule.toFfi(),
        timezonePolicy = timezonePolicy.toFfi(),
        tags = tags,
        pillsPerDose = pillsPerDose,
        refillReminderDays = refillReminderDays,
        rxcui = rxcui,
        createdAt = createdAt,
        updatedAt = updatedAt,
    )

internal fun FfiTemplate.toDomain(): Template =
    Template(
        id = id,
        userId = userId,
        name = name,
        kind = kind.toDomain(),
        dosage = dosage,
        instructions = instructions,
        schedule = schedule.toDomain(),
        timezonePolicy = timezonePolicy.toDomain(),
        tags = tags,
        pillsPerDose = pillsPerDose,
        refillReminderDays = refillReminderDays,
        rxcui = rxcui,
        createdAt = createdAt,
        updatedAt = updatedAt,
    )

internal fun FfiTemplateDraft.toDomain(): TemplateDraft =
    TemplateDraft(
        name = name,
        kind = kind.toDomain(),
        priority = priority.toDomain(),
        dosage = dosage,
        instructions = instructions,
        schedule = schedule.toDomain(),
        timezonePolicy = timezonePolicy.toDomain(),
        tags = tags,
        pillsPerDose = pillsPerDose,
        refillReminderDays = refillReminderDays,
        rxcui = rxcui,
    )

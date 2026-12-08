package com.taskrx.core.internal

import com.taskrx.core.asneeded.asNeededOf
import com.taskrx.core.domain.CycleTimes
import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.MoveRefusal
import com.taskrx.core.domain.Notice
import com.taskrx.core.domain.NoticeResolution
import com.taskrx.core.domain.NoticeRule
import com.taskrx.core.domain.OccurrenceOverride
import com.taskrx.core.domain.PhaseRule
import com.taskrx.core.domain.PhasedTimes
import com.taskrx.core.domain.Plan
import com.taskrx.core.domain.PlanStep
import com.taskrx.core.domain.PlanStepAction
import com.taskrx.core.domain.PlanStepOffset
import com.taskrx.core.domain.Priority
import com.taskrx.core.domain.Profile
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.ReminderPhase
import com.taskrx.core.domain.SourceKind
import com.taskrx.core.domain.SpacingRule
import com.taskrx.core.domain.TimezonePolicy
import com.taskrx.core.domain.asNeededTimes
import com.taskrx.core.domain.createReminder
import com.taskrx.core.domain.cycleTimes
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.phasedTimes
import com.taskrx.core.events.AnswerOccurrenceInput
import com.taskrx.core.notices.DEFAULT_NOTICE_TIME
import com.taskrx.core.notices.ReadDate
import com.taskrx.core.notices.occurrenceOptionsAround
import com.taskrx.core.notices.proposalFor
import com.taskrx.core.notices.proposalsFor
import com.taskrx.core.notices.readNoticeDate
import com.taskrx.core.notifications.NotificationSpec
import com.taskrx.core.notifications.TapOutcome
import com.taskrx.core.notifications.Tier
import com.taskrx.core.notifications.asNeededReadySpec
import com.taskrx.core.notifications.taskIdPrefixFor
import com.taskrx.core.parser.jsTrim
import com.taskrx.core.plan.PlanProposal
import com.taskrx.core.plan.PlanProposalRefusal
import com.taskrx.core.plan.PlanProposedChange
import com.taskrx.core.refill.SupplyNeed
import com.taskrx.core.schedule.ScheduledOccurrence
import com.taskrx.core.schedule.effectiveZoneId
import com.taskrx.core.schedule.isValidTimezone
import com.taskrx.core.spacing.SpacingStatus
import com.taskrx.core.spacing.SpacingWait
import com.taskrx.core.timeline.TimelineRow
import com.taskrx.core.timeline.timelineRowKey
import uniffi.taskrx_core.SupplyNeed as FfiSupplyNeed
import uniffi.taskrx_core.TapOutcome as FfiTapOutcome
import uniffi.taskrx_core.TaskRxCoreException
import java.time.Instant
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneOffset
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

class FfiBridgeTest {
    @Test
    fun `ffiMessage formats all TaskRxCoreException variants`() {
        assertEquals("Invalid timezone: Bad/Zone", ffiMessage(TaskRxCoreException.InvalidTimezone("Bad/Zone")))
        assertEquals("bad arg", ffiMessage(TaskRxCoreException.InvalidArgument("bad arg")))
        assertEquals("bad json", ffiMessage(TaskRxCoreException.InvalidJson("bad json")))
        assertEquals("rejected", ffiMessage(TaskRxCoreException.Rejected("rejected")))
    }

    @Test
    fun `covers Priority High mapping and FfiTapOutcome Open mapping`() {
        assertEquals(Priority.High, Priority.High.toFfi().toDomain())
        assertEquals(TapOutcome.Open("notices"), FfiTapOutcome.Open("notices").toDomain())
    }

    @Test
    fun `covers default-argument and single-line facade helpers`() {
        assertEquals("task-r1-", taskIdPrefixFor("r1"))
        assertEquals("hello", jsTrim("\u00A0hello\u2003"))
        assertEquals("r1@1000", timelineRowKey("r1", 1000L))

        val asNeeded =
            createReminder(
                id = "r_prn",
                userId = "u1",
                kind = ReminderKind.Medication,
                name = "Ibuprofen",
                dosage = "200mg",
                schedule = asNeededTimes(240, 3),
                priority = Priority.High,
                createdAt = 0L,
                updatedAt = 0L,
            )
        val regular =
            createReminder(
                id = "r_task",
                userId = "u1",
                kind = ReminderKind.Task,
                name = "Trash",
                schedule = dailyTimes(listOf("08:00")),
                noticeRules = listOf(NoticeRule(SourceKind.Email, "city@example.com", listOf("pickup"))),
                createdAt = 0L,
                updatedAt = 0L,
            )
        assertEquals(asNeededTimes(240, 3), asNeededOf(asNeeded))
        assertNull(asNeededOf(regular))

        val readySpec = asNeededReadySpec(asNeeded, 5000L)
        assertEquals("ready-r_prn-5000", readySpec.id)
        assertTrue(readySpec.asNeeded)

        val now = Instant.parse("2026-05-01T12:00:00Z").toEpochMilli()
        assertNotNull(readNoticeDate("Pickup on May 5", now) as? ReadDate.Found)

        val readingWithTime = ReadDate.Found(LocalDate.of(2026, 5, 5), LocalTime.of(14, 30), "May 5 at 2:30pm")
        val readingDateOnly = ReadDate.Found(LocalDate.of(2026, 5, 5), null, "May 5")
        assertEquals(
            Instant.parse("2026-05-05T14:30:00Z").toEpochMilli(),
            readingWithTime.moment(ZoneOffset.UTC),
        )
        assertEquals(
            Instant.parse("2026-05-05T09:00:00Z").toEpochMilli(),
            readingDateOnly.moment(ZoneOffset.UTC, DEFAULT_NOTICE_TIME),
        )

        val notice =
            Notice(
                id = "n1",
                userId = "u1",
                sourceKind = SourceKind.Email,
                sourceValue = "city@example.com",
                title = "Holiday pickup",
                sentence = "Pickup moved to May 5",
                receivedAt = now,
                externalId = "ext1",
                resolution = NoticeResolution.None,
                resolvedAt = null,
                createdAt = now,
                updatedAt = now,
            )
        val proposals = proposalsFor(notice, listOf(regular), emptyList(), now)
        assertEquals(1, proposals.size)

        val fromReading = proposalFor(notice, regular, emptyList(), now, ZoneOffset.UTC, readingWithTime)
        assertEquals("r_task", fromReading.reminder.id)

        val options = occurrenceOptionsAround(regular, now)
        assertTrue(options.isNotEmpty())
    }

    @Test
    fun `maps doseUnits, unitsConsumed, FfiAnswerOccurrenceInput, and SupplyNeed`() {
        val occ = ScheduledOccurrence("occ-1", "r1", "Prednisone", "5mg", 1_000L, doseUnits = 2.5)
        assertEquals(occ, occ.toFfi().toDomain())

        val inst =
            ReminderInstance(
                id = "i1",
                reminderId = "r1",
                userId = "u1",
                reminderKind = ReminderKind.Medication,
                scheduledTime = 1_000L,
                status = InstanceStatus.Completed,
                completedAt = 1_100L,
                snoozedUntil = null,
                snoozeCount = 0,
                notes = null,
                createdAt = 1_000L,
                updatedAt = 1_100L,
                unitsConsumed = 2.5,
            )
        assertEquals(inst, inst.toFfi().toDomain())

        val answer =
            AnswerOccurrenceInput(
                instanceId = "i1",
                reminderId = "r1",
                userId = "u1",
                reminderKind = ReminderKind.Medication,
                scheduledTime = 1_000L,
                status = InstanceStatus.Completed,
                completedAt = 1_100L,
                snoozedUntil = null,
                snoozeCountDelta = 0,
                notes = null,
                createdAt = 1_000L,
                updatedAt = 1_100L,
                unitsConsumed = 2.5,
            )
        assertEquals(2.5, answer.toFfi().unitsConsumed)

        val need = FfiSupplyNeed("r1", DEFAULT_PROFILE_ID, "Prednisone", "5mg", 4L, 10.0, 6.0, 4.0).toDomain()
        assertEquals(
            SupplyNeed("r1", "Prednisone", "5mg", 4L, 10.0, 6.0, 4.0, DEFAULT_PROFILE_ID),
            need,
        )

        val profile = Profile(id = "mom", userId = "u1", name = "Mom", active = true, createdAt = 1L, updatedAt = 2L)
        assertEquals(profile, profile.toFfi().toDomain())

        val momRem = createReminder(id = "r_mom", userId = "u1", kind = ReminderKind.Medication, name = "Vit D", createdAt = 1L, updatedAt = 2L, profileId = "mom")
        assertEquals("mom", momRem.toFfi().toDomain().profileId)

        val momOcc = ScheduledOccurrence("occ-mom", "r_mom", "Vit D", null, 3_000L, profileId = "mom")
        assertEquals(momOcc, momOcc.toFfi().toDomain())

        val momSpec = NotificationSpec("id", Tier.Medication, 3_000L, "Vit D", "Take", "r_mom", 3_000L, profileId = "mom")
        assertEquals(momSpec, momSpec.toFfi().toDomain())

        val rowWithDose =
            TimelineRow(
                reminderId = "r1",
                instanceId = null,
                name = "Prednisone",
                dosage = "5mg",
                kind = ReminderKind.Medication,
                scheduledTime = 1_000L,
                status = InstanceStatus.Pending,
                snoozedUntil = null,
                isNext = true,
                doseUnits = 3.0,
            )
        val rowDefaultDose =
            TimelineRow(
                reminderId = "r2",
                instanceId = "i2",
                name = "Call",
                dosage = null,
                kind = ReminderKind.Task,
                scheduledTime = 2_000L,
                status = InstanceStatus.Completed,
                snoozedUntil = null,
                isNext = false,
                completedAt = 2_100L,
            )
        assertEquals(rowWithDose, rowWithDose.toFfi().toDomain())
        assertEquals(rowDefaultDose, rowDefaultDose.toFfi().toDomain())

        val cycle = cycleTimes("2026-08-01", 21, 7, listOf("09:00"), 1.5)
        assertEquals(cycle, (cycle.toFfi().toDomain() as CycleTimes))
        val phased = phasedTimes("2026-08-01", listOf(PhaseRule(5, listOf("09:00"), 2.0), PhaseRule(2, emptyList())))
        assertEquals(phased, (phased.toFfi().toDomain() as PhasedTimes))
        assertEquals(ReminderPhase.CourseCompleted, ReminderPhase.CourseCompleted.toFfi().toDomain())

        // Phase 4: TimezonePolicy, Spacing, Plan, and MoveRefusal bidirectional mapping
        assertTrue(isValidTimezone("America/New_York"))
        assertEquals(false, isValidTimezone("Not/A_Zone"))
        val followRem = createReminder("r_tz1", "u1", ReminderKind.Medication, "A", createdAt = 0, updatedAt = 0)
        val fixedRem = createReminder("r_tz2", "u1", ReminderKind.Medication, "B", createdAt = 0, updatedAt = 0, timezonePolicy = TimezonePolicy.FixedZone("America/New_York"))
        val badFixedRem = createReminder("r_tz3", "u1", ReminderKind.Medication, "C", createdAt = 0, updatedAt = 0, timezonePolicy = TimezonePolicy.FixedZone("Bad/Zone"))
        assertEquals("Z", effectiveZoneId(followRem, ZoneOffset.UTC))
        assertEquals("America/New_York", effectiveZoneId(fixedRem))
        assertEquals("Z", effectiveZoneId(badFixedRem, ZoneOffset.UTC))
        assertEquals(TimezonePolicy.FollowLocalClock, TimezonePolicy.FollowLocalClock.toFfi().toDomain())
        assertEquals(TimezonePolicy.FixedZone("UTC"), TimezonePolicy.FixedZone("UTC").toFfi().toDomain())

        for (mr in listOf(
            MoveRefusal.NotATask,
            MoveRefusal.NotAfter,
            MoveRefusal.InThePast,
            MoveRefusal.TooLate,
            MoveRefusal.AlreadyAnswered,
            MoveRefusal.InProgress,
            MoveRefusal.InAPause,
        )) {
            assertEquals(mr, mr.toFfi().toDomain())
        }

        val groupedSpec = NotificationSpec("id2", Tier.Medication, 3_000L, "Vit D", "Take", "r_mom", 3_000L, profileId = "mom", batchGroup = "g1")
        assertEquals(groupedSpec, groupedSpec.toFfi().toDomain())

        val sr = SpacingRule("sr1", "u1", DEFAULT_PROFILE_ID, "a", "b", 120, "gap", true, 1L, 2L)
        assertEquals(sr, sr.toFfi().toDomain())
        val sw = SpacingWait("sr1", "a", 120, "gap", 100L, 200L)
        assertEquals(sw, sw.toFfi().toDomain())
        val ss = SpacingStatus("b", DEFAULT_PROFILE_ID, 200L, listOf(sw))
        assertEquals(ss, ss.toFfi().toDomain())

        val step1 = PlanStep("s1", "a", PlanStepOffset.MinutesFromAnchor(-60L), PlanStepAction.UpdateSchedule, "before")
        val step2 = PlanStep("s2", "b", PlanStepOffset.CivilDayTime(1, "09:00"), PlanStepAction.OverrideOccurrence, null)
        val plan = Plan("p1", "u1", DEFAULT_PROFILE_ID, "Prep", 1_000L, "2026-08-10", listOf(step1, step2), true, 1L, 2L)
        assertEquals(plan, plan.toFfi().toDomain())

        val ch1 = PlanProposedChange.UpdateSchedule(dailyTimes(listOf("08:00")))
        val ch2 = PlanProposedChange.AddOverride(OccurrenceOverride(100L, 200L, null))
        assertEquals(ch1, ch1.toFfi().toDomain())
        assertEquals(ch2, ch2.toFfi().toDomain())

        val allRefusals =
            listOf(
                PlanProposalRefusal.ReminderNotFound,
                PlanProposalRefusal.ReminderStopped,
                PlanProposalRefusal.ProfileMismatch,
                PlanProposalRefusal.InvalidOffset,
                PlanProposalRefusal.UnsupportedSchedule,
                PlanProposalRefusal.NoChange,
                PlanProposalRefusal.InThePast,
                PlanProposalRefusal.NoOccurrence,
                PlanProposalRefusal.Move(MoveRefusal.InThePast),
            )
        for (refusal in allRefusals) {
            assertEquals(refusal, refusal.toFfi().toDomain())
        }

        val propApply = PlanProposal("p1", DEFAULT_PROFILE_ID, "s1", "a", "Med A", ReminderKind.Medication, "lbl", 1_000L, "2026-08-10", ch1, null)
        val propRefused = PlanProposal("p1", DEFAULT_PROFILE_ID, "s2", "x", null, null, null, null, null, null, PlanProposalRefusal.ReminderNotFound)
        assertEquals(propApply, propApply.toFfi().toDomain())
        assertEquals(propRefused, propRefused.toFfi().toDomain())
    }
}

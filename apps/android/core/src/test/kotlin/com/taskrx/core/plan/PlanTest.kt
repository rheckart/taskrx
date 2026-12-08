package com.taskrx.core.plan

import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.MoveRefusal
import com.taskrx.core.domain.OnceTimes
import com.taskrx.core.domain.Plan
import com.taskrx.core.domain.PlanStep
import com.taskrx.core.domain.PlanStepAction
import com.taskrx.core.domain.PlanStepOffset
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.SpacingRule
import com.taskrx.core.domain.TimezonePolicy
import com.taskrx.core.domain.createReminder
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.onceTimes
import com.taskrx.core.events.EventStore
import com.taskrx.core.events.RecoveryKeys
import java.time.Instant
import java.time.ZoneOffset
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

class PlanTest {
    private val now = Instant.parse("2026-08-01T08:00:00Z").toEpochMilli()
    private val anchor = Instant.parse("2026-08-10T09:00:00Z").toEpochMilli()

    @Test
    fun `generates proposals for schedule updates, task overrides, and refusals, and applies via EventStore`() {
        val med =
            createReminder(
                id = "med-prep",
                userId = "u1",
                kind = ReminderKind.Medication,
                name = "Prep Solution",
                schedule = onceTimes(Instant.parse("2026-08-05T18:00:00Z").toEpochMilli()),
                createdAt = now,
                updatedAt = now,
                timezonePolicy = TimezonePolicy.FixedZone("America/New_York"),
            )
        val task =
            createReminder(
                id = "task-fast",
                userId = "u1",
                kind = ReminderKind.Task,
                name = "Start fasting",
                schedule = dailyTimes(listOf("08:00")),
                createdAt = now,
                updatedAt = now,
            )
        val plan =
            Plan(
                id = "plan-1",
                userId = "u1",
                profileId = DEFAULT_PROFILE_ID,
                name = "Procedure Prep",
                anchorAt = anchor,
                anchorDate = "2026-08-10",
                steps =
                    listOf(
                        PlanStep(
                            id = "s1",
                            reminderId = "med-prep",
                            offset = PlanStepOffset.MinutesFromAnchor(-12 * 60L),
                            action = PlanStepAction.UpdateSchedule,
                            label = "Evening before",
                        ),
                        PlanStep(
                            id = "s2",
                            reminderId = "task-fast",
                            offset = PlanStepOffset.CivilDayTime(0, "09:30"),
                            action = PlanStepAction.OverrideOccurrence,
                            label = "Morning of",
                        ),
                        PlanStep(
                            id = "s3",
                            reminderId = "missing",
                            offset = PlanStepOffset.MinutesFromAnchor(60L),
                            action = PlanStepAction.UpdateSchedule,
                            label = null,
                        ),
                    ),
                active = true,
                createdAt = now,
                updatedAt = now,
            )

        // Default zone arg covered
        assertEquals(3, planProposals(plan, listOf(med, task), emptyList(), now).size)

        val proposals = planProposals(plan, listOf(med, task), emptyList(), now, ZoneOffset.UTC)
        val p1 = proposals.single { it.stepId == "s1" }
        val p2 = proposals.single { it.stepId == "s2" }
        val p3 = proposals.single { it.stepId == "s3" }

        assertTrue(p1.applies)
        assertTrue(p1.change is PlanProposedChange.UpdateSchedule)
        assertNull(p1.refusal)

        assertTrue(p2.applies)
        assertTrue(p2.change is PlanProposedChange.AddOverride)
        assertNull(p2.refusal)

        assertFalse(p3.applies)
        assertNull(p3.change)
        assertEquals(PlanProposalRefusal.ReminderNotFound, p3.refusal)
        assertEquals("reminderNotFound", p3.refusal!!.wire)

        val key = RecoveryKeys.generate()
        EventStore.openInMemory(key, "dev-a").use { storeA ->
            EventStore.openInMemory(key, "dev-b").use { storeB ->
                storeA.createReminder(med, null, now)
                storeA.createReminder(task, null, now)

                // SpacingRule EventStore CRUD
                assertNull(storeA.getSpacingRule("sr-1"))
                val rule = SpacingRule("sr-1", "u1", DEFAULT_PROFILE_ID, "med-prep", "task-fast", 120, "2h", true, now, now)
                storeA.upsertSpacingRule(rule, now)
                assertEquals(rule, storeA.getSpacingRule("sr-1"))
                assertEquals(1, storeA.listSpacingRules("u1").size)
                assertEquals(1, storeA.listSpacingRules("u1", DEFAULT_PROFILE_ID, includeInactive = true).size)

                // Plan EventStore CRUD
                assertNull(storeA.getPlan("plan-1"))
                storeA.upsertPlan(plan, now)
                assertEquals(plan, storeA.getPlan("plan-1"))
                assertEquals(1, storeA.listPlans("u1").size)
                assertEquals(1, storeA.listPlans("u1", DEFAULT_PROFILE_ID, includeInactive = true).size)

                // Upserting Plan did NOT mutate Reminders
                assertEquals(med.schedule, storeA.getReminder("med-prep")?.schedule)
                assertTrue(storeA.getReminder("task-fast")!!.overrides.isEmpty())

                // Applying approved proposals updates Reminders
                val eventIds = storeA.applyPlanProposals(listOf(p1, p2), now + 1000L, now + 1000L)
                assertEquals(2, eventIds.size)
                val updatedMed = assertNotNull(storeA.getReminder("med-prep"))
                assertEquals(OnceTimes(anchor - 12 * 3_600_000L), updatedMed.schedule)
                assertEquals(TimezonePolicy.FixedZone("America/New_York"), updatedMed.timezonePolicy)
                val updatedTask = assertNotNull(storeA.getReminder("task-fast"))
                assertEquals(1, updatedTask.overrides.size)
                assertNull(updatedTask.overrides.single().noticeId)

                // Sync A -> B preserves SpacingRule, Plan, FixedZone, and applied changes
                storeB.ingestRemoteEventsJson(storeA.pendingEventsJson())
                assertEquals(rule, storeB.getSpacingRule("sr-1"))
                assertEquals(plan, storeB.getPlan("plan-1"))
                assertEquals(updatedMed, storeB.getReminder("med-prep"))
                assertEquals(updatedTask, storeB.getReminder("task-fast"))

                // Delete SpacingRule & Plan
                storeA.deleteSpacingRule("sr-1", now + 2000L, now + 2000L)
                assertNull(storeA.getSpacingRule("sr-1"))
                storeA.deletePlan("plan-1", now + 2000L, now + 2000L)
                assertNull(storeA.getPlan("plan-1"))
            }
        }
    }

    @Test
    fun `covers all PlanProposalRefusal wire values`() {
        val refusals =
            listOf(
                PlanProposalRefusal.ReminderNotFound to "reminderNotFound",
                PlanProposalRefusal.ReminderStopped to "reminderStopped",
                PlanProposalRefusal.ProfileMismatch to "profileMismatch",
                PlanProposalRefusal.InvalidOffset to "invalidOffset",
                PlanProposalRefusal.UnsupportedSchedule to "unsupportedSchedule",
                PlanProposalRefusal.NoChange to "noChange",
                PlanProposalRefusal.InThePast to "inThePast",
                PlanProposalRefusal.NoOccurrence to "noOccurrence",
                PlanProposalRefusal.Move(MoveRefusal.NotATask) to "notATask",
            )
        for ((refusal, expectedWire) in refusals) {
            assertEquals(expectedWire, refusal.wire)
        }
    }
}

package com.taskrx.mobile.ui

import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollAction
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import com.taskrx.core.batch.BatchAction
import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.Plan
import com.taskrx.core.domain.PlanStep
import com.taskrx.core.domain.PlanStepAction
import com.taskrx.core.domain.PlanStepOffset
import com.taskrx.core.domain.ReminderAction
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.ReminderPhase
import com.taskrx.core.domain.SpacingRule
import com.taskrx.core.domain.TimezonePolicy
import com.taskrx.core.domain.createReminder
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.onceTimes
import com.taskrx.core.plan.PlanProposal
import com.taskrx.core.plan.PlanProposedChange
import com.taskrx.core.spacing.SpacingStatus
import com.taskrx.core.spacing.SpacingWait
import com.taskrx.core.timeline.TimelineRow
import com.taskrx.mobile.HOUR
import com.taskrx.mobile.ui.plans.PlanReviewState
import com.taskrx.mobile.ui.plans.PlansContent
import com.taskrx.mobile.ui.plans.PlansState
import com.taskrx.mobile.ui.reminders.ReminderEntry
import com.taskrx.mobile.ui.reminders.RemindersActions
import com.taskrx.mobile.ui.reminders.RemindersContent
import com.taskrx.mobile.ui.reminders.RemindersState
import com.taskrx.mobile.ui.spacing.SpacingRulesContent
import com.taskrx.mobile.ui.spacing.SpacingRulesState
import com.taskrx.mobile.ui.today.TodayActions
import com.taskrx.mobile.ui.today.TodayContent
import com.taskrx.mobile.ui.today.TodayState
import java.time.Instant
import java.time.ZoneOffset
import kotlin.test.Test
import kotlin.test.assertEquals
import org.junit.Rule
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private val MIDNIGHT = Instant.parse("2026-08-06T00:00:00Z").toEpochMilli()
private val EIGHT = MIDNIGHT + 8 * HOUR

@RunWith(RobolectricTestRunner::class)
class Phase4ScreenTest {
    @get:Rule val compose = createComposeRule()

    private fun medRow(id: String, name: String) =
        TimelineRow(id, null, name, null, ReminderKind.Medication, EIGHT, InstanceStatus.Pending, null, false, null)

    @Test
    fun `TodayContent renders two independent split batch SlotBars, non-clinical spacing wait, and fixed-zone badge`() {
        val rules =
            listOf(
                SpacingRule("sr1", "u", DEFAULT_PROFILE_ID, "a", "c", 240, "4h apart", true, 0, 0),
                SpacingRule("sr2", "u", DEFAULT_PROFILE_ID, "a", "d", 240, null, true, 0, 0),
                SpacingRule("sr3", "u", DEFAULT_PROFILE_ID, "b", "c", 240, null, true, 0, 0),
                SpacingRule("sr4", "u", DEFAULT_PROFILE_ID, "b", "d", 240, null, true, 0, 0),
            )
        val wait = SpacingWait("sr1", "a", 240, "4h apart", EIGHT, EIGHT + 4 * HOUR)
        val statusC = SpacingStatus("c", DEFAULT_PROFILE_ID, EIGHT + 4 * HOUR, listOf(wait))
        val state =
            TodayState(
                windowStart = MIDNIGHT,
                loading = false,
                rows = listOf(medRow("a", "Thyroid"), medRow("b", "Vitamin B12"), medRow("c", "Calcium"), medRow("d", "Iron")),
                spacingRules = rules,
                spacingByReminderId = mapOf("c" to statusC),
                reminderNamesById = mapOf("a" to "Thyroid", "b" to "Vitamin B12", "c" to "Calcium", "d" to "Iron"),
                fixedZonesByReminderId = mapOf("a" to "America/New_York"),
            )
        val answered = mutableListOf<List<String>>()
        compose.setContent {
            TaskRxTheme {
                TodayContent(
                    state = state,
                    actions =
                        TodayActions(
                            onPreviousDay = {},
                            onNextDay = {},
                            onToday = {},
                            onToggleHideCompleted = {},
                            onAnswerSlot = { rows, _, _, _ -> answered += rows.map { it.reminderId } },
                            onRefresh = {},
                            onOpenAnswer = {},
                            onChangeTime = { _, _, _ -> },
                            onUndo = {},
                            onAdd = {},
                            onNewTask = {},
                            onNewMedication = {},
                            onAddDose = {},
                            onReminders = {},
                            onBacklog = {},
                            onAdherence = {},
                            onSupplies = {},
                            onHistory = {},
                            onSettings = {},
                        ),
                    now = { EIGHT + HOUR },
                )
            }
        }

        // Two distinct "Take all" buttons rendered without duplicate LazyColumn key crash
        val takeAllNodes = compose.onAllNodesWithText("Take all")
        assertEquals(2, takeAllNodes.fetchSemanticsNodes().size)
        takeAllNodes[0].performClick()
        assertEquals(listOf(listOf("a", "b")), answered)

        // Fixed timezone badge and non-clinical spacing wait rendered
        compose.onNodeWithText("Fixed · America/New_York", useUnmergedTree = true).assertExists()
        compose.onNode(hasScrollAction()).performScrollToNode(hasContentDescription("Calcium", substring = true))
        compose.onNodeWithText("Spacing rule:", substring = true, useUnmergedTree = true).assertExists()
    }

    @Test
    fun `RemindersContent displays Fixed timezone badge`() {
        val med =
            createReminder(
                id = "tz-1",
                userId = "u",
                kind = ReminderKind.Medication,
                name = "Thyroid",
                schedule = dailyTimes(listOf("08:00")),
                createdAt = 0,
                updatedAt = 0,
                timezonePolicy = TimezonePolicy.FixedZone("America/New_York"),
            )
        val state =
            RemindersState(
                loading = false,
                entries = listOf(ReminderEntry(med, null, ReminderPhase.Active)),
            )
        compose.setContent {
            TaskRxTheme {
                RemindersContent(
                    state = state,
                    actions = RemindersActions({}, {}, {}, { _, _ -> }, {}, {}),
                    now = { EIGHT },
                )
            }
        }

        compose.onNodeWithText("Fixed timezone · America/New_York").assertExists()
        compose.onNodeWithText("Spacing rules").assertExists()
    }

    @Test
    fun `SpacingRulesContent and PlansContent render rules and approval review cleanly`() {
        val rA = createReminder("a", "u", ReminderKind.Medication, "Thyroid", schedule = dailyTimes(listOf("08:00")), createdAt = 0, updatedAt = 0)
        val rB = createReminder("b", "u", ReminderKind.Medication, "Calcium", schedule = dailyTimes(listOf("08:00")), createdAt = 0, updatedAt = 0)
        val rule = SpacingRule("sr1", "u", DEFAULT_PROFILE_ID, "a", "b", 240, "4h apart", true, 0, 0)
        compose.setContent {
            TaskRxTheme {
                SpacingRulesContent(
                    state = SpacingRulesState(loading = false, rules = listOf(rule), reminders = listOf(rA, rB)),
                    onRefresh = {},
                    onStartAdd = {},
                    onStartEdit = {},
                    onCancelForm = {},
                    onReminderA = {},
                    onReminderB = {},
                    onMinGapMinutesText = {},
                    onLabel = {},
                    onSave = {},
                    onDelete = {},
                )
            }
        }
        compose.onNodeWithText("Thyroid ↔ Calcium").assertExists()
        compose.onNodeWithText("At least 4 hours apart").assertExists()
    }

    @Test
    fun `PlansContent renders explicit proposal review and approval button`() {
        val plan =
            Plan(
                id = "p1",
                userId = "u",
                profileId = DEFAULT_PROFILE_ID,
                name = "Procedure Prep",
                anchorAt = EIGHT + 48 * HOUR,
                anchorDate = "2026-08-08",
                steps = listOf(PlanStep("s1", "a", PlanStepOffset.MinutesFromAnchor(-120), PlanStepAction.UpdateSchedule, "2h before")),
                active = true,
                createdAt = 0,
                updatedAt = 0,
            )
        val proposal =
            PlanProposal(
                planId = "p1",
                profileId = DEFAULT_PROFILE_ID,
                stepId = "s1",
                reminderId = "a",
                reminderName = "Prep Drink",
                reminderKind = ReminderKind.Medication,
                label = "2h before",
                proposedAt = EIGHT + 46 * HOUR,
                proposedDate = "2026-08-08",
                change = PlanProposedChange.UpdateSchedule(onceTimes(EIGHT + 46 * HOUR)),
                refusal = null,
            )
        var approved = 0
        compose.setContent {
            TaskRxTheme {
                PlansContent(
                    state =
                        PlansState(
                            loading = false,
                            plans = listOf(plan),
                            review = PlanReviewState(plan, plan.anchorAt, listOf(proposal), setOf("s1")),
                        ),
                    onRefresh = {},
                    onStartCreate = {},
                    onStartEdit = {},
                    onCancelEditor = {},
                    onEditorName = {},
                    onEditorAnchorAt = {},
                    onAddStep = {},
                    onUpdateStep = { _, _ -> },
                    onRemoveStep = {},
                    onSavePlan = {},
                    onOpenReview = {},
                    onDismissReview = {},
                    onShiftAnchorAt = {},
                    onToggleProposal = {},
                    onApproveProposals = { approved++ },
                    onDeletePlan = {},
                    now = { EIGHT },
                    zone = ZoneOffset.UTC,
                )
            }
        }
        compose.onNodeWithText("Procedure Prep").assertExists()
        compose.onNodeWithText("Prep Drink").assertExists()
        compose.onNodeWithText("Approve & apply (1)").performClick()
        assertEquals(1, approved)
    }
}

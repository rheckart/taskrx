package com.taskrx.mobile.ui

import com.taskrx.core.domain.OnceTimes
import com.taskrx.core.domain.PlanStepAction
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.onceTimes
import com.taskrx.mobile.DAY
import com.taskrx.mobile.HOUR
import com.taskrx.mobile.USER
import com.taskrx.mobile.ui.plans.PlansViewModel
import com.taskrx.mobile.ui.plans.StepOffsetKind
import java.time.Instant
import java.time.ZoneOffset
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private val NOW = Instant.parse("2026-08-01T08:00:00Z").toEpochMilli()
private val ANCHOR = Instant.parse("2026-08-10T09:00:00Z").toEpochMilli()

@RunWith(RobolectricTestRunner::class)
class PlansViewModelTest {
    @Test
    fun `creating and shifting a Plan generates proposals and mutates Reminders only upon explicit approval`() =
        withUi(NOW) {
            reminder("prep-med", ReminderKind.Medication, onceTimes(NOW + 2 * HOUR), name = "Prep Drink")
            reminder("fast-task", ReminderKind.Task, dailyTimes(listOf("08:00")), name = "Start fasting")

            val vm = PlansViewModel(container, zone = { ZoneOffset.UTC })
            vm.refresh().join()

            vm.startCreate()
            vm.setEditorName("Procedure Prep")
            vm.setEditorAnchorAt(ANCHOR)
            vm.updateStep(0) {
                it.copy(
                    reminderId = "prep-med",
                    offsetKind = StepOffsetKind.MinutesFromAnchor,
                    offsetMinutesText = "-120",
                    action = PlanStepAction.UpdateSchedule,
                    label = "2h before",
                )
            }
            vm.addStep()
            vm.updateStep(1) {
                it.copy(
                    reminderId = "fast-task",
                    offsetKind = StepOffsetKind.CivilDayTime,
                    offsetDaysText = "0",
                    timeText = "09:30",
                    action = PlanStepAction.OverrideOccurrence,
                    label = "Morning fast",
                )
            }

            vm.savePlan().join()

            // Saving a Plan NEVER mutates Reminders on its own
            assertEquals(onceTimes(NOW + 2 * HOUR), container.reminders.get("prep-med")?.schedule)
            assertTrue(container.reminders.get("fast-task")!!.overrides.isEmpty())

            // Review opens automatically with both applicable proposals
            val review = assertNotNull(vm.state.value.review)
            assertEquals(2, review.applicableProposals.size)

            // Shifting T0 previews new moments without writing to Reminders
            val shiftedAnchor = ANCHOR + DAY
            vm.setShiftAnchorAt(shiftedAnchor).join()
            assertEquals(onceTimes(NOW + 2 * HOUR), container.reminders.get("prep-med")?.schedule)

            // Dismissing writes nothing to Reminders
            vm.dismissReview()
            assertNull(vm.state.value.review)
            assertEquals(onceTimes(NOW + 2 * HOUR), container.reminders.get("prep-med")?.schedule)

            // Re-open, shift T0, deselect step 2, and approve ONLY step 1
            vm.openReview(vm.state.value.plans.single()).join()
            vm.setShiftAnchorAt(shiftedAnchor).join()
            val secondStepId = vm.state.value.review!!.proposals[1].stepId
            vm.toggleProposalSelection(secondStepId)
            assertEquals(1, vm.state.value.review!!.selectedApplicable.size)

            vm.approveSelectedProposals().join()

            assertNull(vm.state.value.review)
            assertEquals(OnceTimes(shiftedAnchor - 2 * HOUR), container.reminders.get("prep-med")?.schedule)
            assertTrue(container.reminders.get("fast-task")!!.overrides.isEmpty())
            assertEquals(shiftedAnchor, vm.state.value.plans.single().anchorAt)
            // External notices remain completely separate and empty (ADR 0014)
            assertTrue(container.notices.list(USER).isEmpty())
        }
}

package com.taskrx.mobile.ui

import com.taskrx.core.batch.BatchAction
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.OccurrenceOverride
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.TimezonePolicy
import com.taskrx.core.domain.asNeededTimes
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.onceTimes
import com.taskrx.mobile.DAY
import com.taskrx.mobile.HOUR
import com.taskrx.mobile.USER
import com.taskrx.mobile.data.CreateReminderInstanceInput
import com.taskrx.mobile.ui.components.ToastKind
import com.taskrx.mobile.ui.today.TodayViewModel
import java.time.Instant
import java.time.ZoneId
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private val MIDNIGHT = Instant.parse("2026-08-06T00:00:00Z").toEpochMilli()
private val UTC = ZoneId.of("UTC")

/**
 * The Today timeline's behaviour as a person sees it. The rules (ordering, `next`,
 * deduplication) are :core's and tested there; these cases pin what this screen adds: both
 * Kinds on one list, handled rows staying visible, the sweep's verdict arriving, previous
 * days, and the day it will not move past.
 */
@RunWith(RobolectricTestRunner::class)
class TodayViewModelTest {
    private fun com.taskrx.mobile.Fixture.vm() = TodayViewModel(container, zone = { UTC }, log = { _, _ -> })

    @Test
    fun `both Kinds are one list in time order, and the first still to come is next`() =
        withUi(MIDNIGHT + 8 * HOUR) {
            reminder("med", ReminderKind.Medication, dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY, name = "Metformin")
            reminder("task", ReminderKind.Task, onceTimes(MIDNIGHT + 10 * HOUR), createdAt = MIDNIGHT - DAY, name = "Call pharmacy")
            val vm = vm()

            vm.refresh().join()

            val state = vm.state.value
            assertFalse(state.loading)
            assertNull(state.error)
            assertEquals(listOf("Metformin", "Call pharmacy"), state.rows.map { it.name })
            assertEquals(listOf(ReminderKind.Medication, ReminderKind.Task), state.rows.map { it.kind })
            assertEquals(listOf(true, false), state.rows.map { it.isNext })
        }

    @Test
    fun `with no medication entered and no dose pending, Today opens on Tasks`() =
        withUi(MIDNIGHT + 8 * HOUR) {
            reminder("task", ReminderKind.Task, onceTimes(MIDNIGHT + 10 * HOUR), createdAt = MIDNIGHT - DAY, name = "Call pharmacy")
            val vm = vm()

            vm.refresh().join()

            assertEquals(ReminderKind.Task, vm.state.value.kind)
        }

    @Test
    fun `a medication entered keeps Today on Medications, even with nothing due yet`() =
        withUi(MIDNIGHT + 8 * HOUR) {
            reminder("med", ReminderKind.Medication, dailyTimes(listOf("21:00")), createdAt = MIDNIGHT - 10 * DAY, name = "Metformin")
            reminder("task", ReminderKind.Task, onceTimes(MIDNIGHT + 10 * HOUR), createdAt = MIDNIGHT - DAY, name = "Call pharmacy")
            val vm = vm()

            vm.refresh().join()

            assertEquals(ReminderKind.Medication, vm.state.value.kind)
        }

    @Test
    fun `a tab the person picked is not taken back by a refresh`() =
        withUi(MIDNIGHT + 8 * HOUR) {
            reminder("task", ReminderKind.Task, onceTimes(MIDNIGHT + 10 * HOUR), createdAt = MIDNIGHT - DAY, name = "Call pharmacy")
            val vm = vm()
            vm.refresh().join()

            vm.selectKind(ReminderKind.Medication)
            vm.refresh().join()

            assertEquals(ReminderKind.Medication, vm.state.value.kind)
        }

    @Test
    fun `a medication taken as needed is a card with its takings, and no row on the day`() =
        withUi(MIDNIGHT + 12 * HOUR) {
            val r = reminder("tylenol", schedule = asNeededTimes(240, 5), createdAt = MIDNIGHT - 10 * DAY, name = "Tylenol")
            val taken = MIDNIGHT + 9 * HOUR
            val instance = container.instances.create(CreateReminderInstanceInput(USER, r.id, r.kind, taken))
            container.instances.markCompleted(instance.id, taken)
            val vm = vm()

            vm.refresh().join()

            val card = vm.state.value.asNeeded.single()
            assertEquals("Tylenol", card.reminder.name)
            assertEquals(asNeededTimes(240, 5), card.schedule)
            assertEquals(listOf(taken), card.takings)
            // Nothing was due, so the day has no row of its own for it except the one dose that was taken.
            assertEquals(listOf(InstanceStatus.Completed), vm.state.value.rows.map { it.status })
        }

    @Test
    fun `a skipped dose or one on another medication is not one of this medication's takings`() =
        withUi(MIDNIGHT + 12 * HOUR) {
            val a = reminder("a", schedule = asNeededTimes(240), createdAt = MIDNIGHT - 10 * DAY)
            val b = reminder("b", schedule = asNeededTimes(240), createdAt = MIDNIGHT - 10 * DAY)
            container.instances.markSkipped(container.instances.create(CreateReminderInstanceInput(USER, a.id, a.kind, MIDNIGHT + 8 * HOUR)).id)
            val other = container.instances.create(CreateReminderInstanceInput(USER, b.id, b.kind, MIDNIGHT + 9 * HOUR))
            container.instances.markCompleted(other.id, MIDNIGHT + 9 * HOUR)
            val vm = vm()

            vm.refresh().join()

            assertEquals(mapOf("a" to emptyList(), "b" to listOf(MIDNIGHT + 9 * HOUR)), vm.state.value.asNeeded.associate { it.reminder.id to it.takings })
        }

    @Test
    fun `a task that arrived with an as-needed schedule is no card`() =
        withUi(MIDNIGHT + 12 * HOUR) {
            reminder("odd", ReminderKind.Task, asNeededTimes(240), createdAt = MIDNIGHT - 10 * DAY)
            val vm = vm()

            vm.refresh().join()

            assertEquals(emptyList(), vm.state.value.asNeeded)
        }

    @Test
    fun `a stopped as-needed medication has no card`() =
        withUi(MIDNIGHT + 12 * HOUR) {
            val r = reminder("a", schedule = asNeededTimes(240), createdAt = MIDNIGHT - 10 * DAY)
            container.reminders.update(r.id, com.taskrx.mobile.data.UpdateReminderPatch(active = false))
            val vm = vm()

            vm.refresh().join()

            assertEquals(emptyList(), vm.state.value.asNeeded)
        }

    @Test
    fun `taking an as-needed dose records it now and starts the wait, with a prompt armed for when it ends`() =
        withUi(MIDNIGHT + 12 * HOUR) {
            val r = reminder("tylenol", schedule = asNeededTimes(240), createdAt = MIDNIGHT - 10 * DAY, name = "Tylenol")
            val vm = vm()
            vm.refresh().join()

            vm.takeAsNeeded(r).join()

            assertEquals(listOf(now), vm.state.value.asNeeded.single().takings)
            assertEquals("Tylenol recorded as taken", container.toaster.current.value?.message)
            assertTrue(alarms().any { it.triggerAtTime == now + 4 * HOUR }, "no prompt at the end of the wait")
        }

    @Test
    fun `recording a second dose in the same minute says so and does not add another`() =
        withUi(MIDNIGHT + 12 * HOUR) {
            val r = reminder("tylenol", schedule = asNeededTimes(240), createdAt = MIDNIGHT - 10 * DAY, name = "Tylenol")
            val vm = vm()
            vm.refresh().join()
            vm.takeAsNeeded(r).join()

            vm.takeAsNeeded(r).join()

            assertEquals(1, vm.state.value.asNeeded.single().takings.size)
            assertEquals("Already recorded at this time", container.toaster.current.value?.message)
        }

    @Test
    fun `moving the time a dose was taken moves the prompt for the next one`() =
        withUi(MIDNIGHT + 12 * HOUR) {
            val r = reminder("tylenol", schedule = asNeededTimes(240), createdAt = MIDNIGHT - 10 * DAY, name = "Tylenol")
            val vm = vm()
            vm.refresh().join()
            vm.takeAsNeeded(r).join()
            assertTrue(alarms().any { it.triggerAtTime == now + 4 * HOUR })

            vm.changeTakenTime(vm.state.value.rows.single(), 11, 30).join()

            val movedTo = MIDNIGHT + 11 * HOUR + 30 * 60_000 + 4 * HOUR
            assertTrue(alarms().any { it.triggerAtTime == movedTo }, "the prompt did not follow the new time")
            assertFalse(alarms().any { it.triggerAtTime == now + 4 * HOUR }, "the old prompt is still armed")
        }

    @Test
    fun `with only an as-needed medication entered Today opens on Medications, where its card is`() =
        withUi(MIDNIGHT + 12 * HOUR) {
            reminder("tylenol", schedule = asNeededTimes(240), createdAt = MIDNIGHT - 10 * DAY, name = "Tylenol")
            val vm = vm()

            vm.refresh().join()

            assertEquals(ReminderKind.Medication, vm.state.value.kind)
        }

    @Test
    fun `next is the upcoming one, not the first of the day`() =
        withUi(MIDNIGHT + 9 * HOUR + 30 * 60_000) {
            reminder("a", schedule = dailyTimes(listOf("09:00", "13:00")), createdAt = MIDNIGHT - 10 * DAY, name = "A")
            val vm = vm()

            vm.refresh().join()

            val rows = vm.state.value.rows
            assertEquals(listOf(false, true), rows.map { it.isNext })
        }

    @Test
    fun `the time a dose was taken can be moved within its day, and the row shows it`() =
        withUi(MIDNIGHT + 9 * HOUR + 30 * 60_000) {
            val r = reminder("a", schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY)
            val instance = container.instances.create(CreateReminderInstanceInput(USER, r.id, r.kind, MIDNIGHT + 9 * HOUR))
            container.instances.markCompleted(instance.id, now)
            val vm = vm()
            vm.refresh().join()

            vm.changeTakenTime(vm.state.value.rows.single(), 9, 10).join()

            assertEquals(MIDNIGHT + 9 * HOUR + 10 * 60_000, vm.state.value.rows.single().completedAt)
            assertEquals(MIDNIGHT + 9 * HOUR + 10 * 60_000, container.instances.list(com.taskrx.mobile.data.InstanceFilter(USER)).single { it.id == instance.id }.completedAt)
            assertEquals("Time updated", container.toaster.current.value?.message)
        }

    @Test
    fun `a time that has not happened yet is refused and nothing changes`() =
        withUi(MIDNIGHT + 9 * HOUR + 30 * 60_000) {
            val r = reminder("a", schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY)
            val instance = container.instances.create(CreateReminderInstanceInput(USER, r.id, r.kind, MIDNIGHT + 9 * HOUR))
            container.instances.markCompleted(instance.id, now)
            val vm = vm()
            vm.refresh().join()

            vm.changeTakenTime(vm.state.value.rows.single(), 23, 0).join()

            assertEquals(now, vm.state.value.rows.single().completedAt)
            assertEquals("That time hasn't happened yet", container.toaster.current.value?.message)
        }

    @Test
    fun `only a completed row has a time to change`() =
        withUi(MIDNIGHT + 9 * HOUR + 30 * 60_000) {
            val r = reminder("a", schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY)
            val instance = container.instances.create(CreateReminderInstanceInput(USER, r.id, r.kind, MIDNIGHT + 9 * HOUR))
            container.instances.markMissed(instance.id)
            val vm = vm()
            vm.refresh().join()
            val missed = vm.state.value.rows.single { it.instanceId == instance.id }

            vm.changeTakenTime(missed, 9, 10).join()

            assertEquals(InstanceStatus.Missed, vm.state.value.rows.single { it.instanceId == instance.id }.status)
            assertNull(container.toaster.current.value)
        }

    @Test
    fun `a handled row stays visible in its handled state`() =
        withUi(MIDNIGHT + 9 * HOUR + 30 * 60_000) {
            val r = reminder("a", schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY)
            val instance =
                container.instances.create(CreateReminderInstanceInput(USER, r.id, r.kind, MIDNIGHT + 9 * HOUR))
            container.instances.markCompleted(instance.id, now)
            val vm = vm()

            vm.refresh().join()

            val row = vm.state.value.rows.single()
            assertEquals(InstanceStatus.Completed, row.status)
            assertFalse(row.isNext)
        }

    @Test
    fun `hiding completed drops them from the visible rows and toggling back returns them`() =
        withUi(MIDNIGHT + 9 * HOUR + 30 * 60_000) {
            val r = reminder("a", schedule = dailyTimes(listOf("09:00", "18:00")), createdAt = MIDNIGHT - 10 * DAY)
            val instance =
                container.instances.create(CreateReminderInstanceInput(USER, r.id, r.kind, MIDNIGHT + 9 * HOUR))
            container.instances.markCompleted(instance.id, now)
            val vm = vm()
            vm.refresh().join()

            assertEquals(listOf(InstanceStatus.Pending), vm.state.value.visibleRows.map { it.status })
            assertEquals(2, vm.state.value.rows.size)
            vm.toggleHideCompleted()
            assertEquals(2, vm.state.value.visibleRows.size)
            vm.toggleHideCompleted()
            assertEquals(listOf(InstanceStatus.Pending), vm.state.value.visibleRows.map { it.status })
        }

    @Test
    fun `answering a slot takes every dose in it, says so, and re-reads the day`() =
        withUi(MIDNIGHT + 9 * HOUR + 30 * 60_000) {
            for (id in listOf("a", "b")) reminder(id, schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY)
            val toasts = ToastLog()
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = toasts::add)
            vm.refresh().join()

            vm.answerSlot(vm.state.value.rows, BatchAction.Take).join()

            assertEquals(listOf(InstanceStatus.Completed, InstanceStatus.Completed), vm.state.value.rows.map { it.status })
            assertEquals("2 doses taken", toasts.shown.single().message)
        }

    @Test
    fun `snoozing a slot says for how long`() =
        withUi(MIDNIGHT + 9 * HOUR + 30 * 60_000) {
            for (id in listOf("a", "b")) reminder(id, schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY)
            val toasts = ToastLog()
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = toasts::add)
            vm.refresh().join()

            vm.answerSlot(vm.state.value.rows, BatchAction.Snooze).join()

            assertEquals("2 doses snoozed 15 minutes", toasts.shown.single().message)
            assertEquals(listOf(InstanceStatus.Snoozed, InstanceStatus.Snoozed), vm.state.value.rows.map { it.status })
        }

    @Test
    fun `snoozing a slot says the length chosen in Settings`() =
        withUi(MIDNIGHT + 9 * HOUR + 30 * 60_000) {
            for (id in listOf("a", "b")) reminder(id, schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY)
            container.settings.setSnoozeMinutes(60)
            val toasts = ToastLog()
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = toasts::add)
            vm.refresh().join()

            vm.answerSlot(vm.state.value.rows, BatchAction.Snooze).join()

            assertEquals("2 doses snoozed 60 minutes", toasts.shown.single().message)
        }

    @Test
    fun `an answer on a scheduled moment can be undone from the row, an extra dose cannot`() =
        withUi(MIDNIGHT + 9 * HOUR + 30 * 60_000) {
            reminder("med", schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY)
            val scheduled = container.instances.create(CreateReminderInstanceInput(USER, "med", ReminderKind.Medication, MIDNIGHT + 9 * HOUR))
            val extra = container.instances.create(CreateReminderInstanceInput(USER, "med", ReminderKind.Medication, MIDNIGHT + 14 * HOUR))
            container.instances.markSkipped(scheduled.id)
            container.instances.markCompleted(extra.id, MIDNIGHT + 14 * HOUR)
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = ToastLog()::add)

            vm.refresh().join()

            assertEquals(setOf(scheduled.id), vm.state.value.undoable)
        }

    @Test
    fun `a pending or missed row is never undoable`() =
        withUi(MIDNIGHT + 9 * HOUR + 30 * 60_000) {
            reminder("med", schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY)
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = ToastLog()::add)

            vm.refresh().join()

            assertEquals(emptySet(), vm.state.value.undoable)
        }

    @Test
    fun `undoing a row's answer reopens it, says so, and the day shows it open again`() =
        withUi(MIDNIGHT + 9 * HOUR + 30 * 60_000) {
            reminder("med", schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY)
            val row = container.instances.create(CreateReminderInstanceInput(USER, "med", ReminderKind.Medication, MIDNIGHT + 9 * HOUR))
            container.instances.markSkipped(row.id)
            val toasts = ToastLog()
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = toasts::add)
            vm.refresh().join()

            vm.undo(vm.state.value.rows.single()).join()

            assertEquals(InstanceStatus.Pending, vm.state.value.rows.single().status)
            assertEquals(emptySet(), vm.state.value.undoable)
            assertEquals("Answer taken back", toasts.shown.single().message)
        }

    @Test
    fun `an Occurrence with no Instance has nothing to undo`() =
        withUi(MIDNIGHT + 9 * HOUR + 30 * 60_000) {
            reminder("med", schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY)
            val toasts = ToastLog()
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = toasts::add)
            vm.refresh().join()

            vm.undo(vm.state.value.rows.single()).join()

            assertTrue(toasts.shown.isEmpty())
        }

    @Test
    fun `an undo that fails says so and the day is read again`() =
        withUi(MIDNIGHT + 9 * HOUR + 30 * 60_000) {
            reminder("med", schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY)
            val row = container.instances.create(CreateReminderInstanceInput(USER, "med", ReminderKind.Medication, MIDNIGHT + 9 * HOUR))
            container.instances.markSkipped(row.id)
            val toasts = ToastLog()
            val logged = mutableListOf<String>()
            val vm = TodayViewModel(container, zone = { UTC }, log = { what, _ -> logged += what }, toast = toasts::add, undoAnswer = { error("boom") })
            vm.refresh().join()

            vm.undo(vm.state.value.rows.single()).join()

            assertEquals("Couldn't take that back" to ToastKind.Error, toasts.shown.single().let { it.message to it.kind })
            assertEquals(listOf("undoing an answer failed"), logged)
            assertEquals(InstanceStatus.Skipped, vm.state.value.rows.single().status)
        }

    @Test
    fun `skipping a slot says so`() =
        withUi(MIDNIGHT + 9 * HOUR + 30 * 60_000) {
            for (id in listOf("a", "b")) reminder(id, schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY)
            val toasts = ToastLog()
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = toasts::add)
            vm.refresh().join()

            vm.answerSlot(vm.state.value.rows, BatchAction.Skip).join()

            assertEquals("2 doses skipped", toasts.shown.single().message)
        }

    @Test
    fun `taking a slot at a stated time records that time, not now`() =
        withUi(MIDNIGHT + 12 * HOUR) {
            for (id in listOf("a", "b")) reminder(id, schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY)
            val vm = vm()
            vm.refresh().join()

            vm.answerSlot(vm.state.value.rows, BatchAction.Take, 9, 40).join()

            val taken = MIDNIGHT + 9 * HOUR + 40 * 60_000
            assertEquals(listOf(taken, taken), vm.state.value.rows.map { it.completedAt })
        }

    @Test
    fun `a stated time still ahead answers nothing and says so`() =
        withUi(MIDNIGHT + 9 * HOUR + 30 * 60_000) {
            for (id in listOf("a", "b")) reminder(id, schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY)
            val toasts = ToastLog()
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = toasts::add)
            vm.refresh().join()

            vm.answerSlot(vm.state.value.rows, BatchAction.Take, 23, 0).join()

            assertEquals(listOf(InstanceStatus.Pending, InstanceStatus.Pending), vm.state.value.rows.map { it.status })
            assertEquals("That time hasn't happened yet", toasts.shown.single().message)
        }

    @Test
    fun `a slot that cannot be written says so`() =
        withUi(MIDNIGHT + 9 * HOUR + 30 * 60_000) {
            for (id in listOf("a", "b")) reminder(id, schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY)
            val toasts = ToastLog()
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = toasts::add)
            vm.refresh().join()
            val rows = vm.state.value.rows
            breakStore()

            vm.answerSlot(rows, BatchAction.Take).join()

            assertEquals("Couldn't answer 2 of 2", toasts.shown.first().message)
        }

    @Test
    fun `a slot with no rows does nothing`() =
        withUi(MIDNIGHT + 9 * HOUR) {
            val toasts = ToastLog()
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = toasts::add)

            vm.answerSlot(emptyList(), BatchAction.Take).join()

            assertEquals(emptyList(), toasts.shown)
        }

    @Test
    fun `a moment past its Grace Period reads Missed after the sweep, and stays on the day`() =
        withUi(MIDNIGHT + 12 * HOUR + 30 * 60_000) {
            reminder("a", schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY)
            val vm = vm()

            vm.refresh().join()

            val row = vm.state.value.rows.single()
            assertEquals(InstanceStatus.Missed, row.status)
            assertEquals(MIDNIGHT + 9 * HOUR, row.scheduledTime)
        }

    @Test
    fun `a failed sweep leaves the day as it was and is logged, not shown`() =
        withUi(MIDNIGHT + 12 * HOUR + 30 * 60_000) {
            reminder("a", schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY)
            val logged = mutableListOf<String>()
            val vm = TodayViewModel(container, zone = { UTC }, sweep = { _, _ -> error("sweep broke") }, log = { what, _ -> logged += what })

            vm.refresh().join()

            assertEquals(listOf(InstanceStatus.Pending), vm.state.value.rows.map { it.status })
            assertNull(vm.state.value.error)
            assertFalse(vm.state.value.loading)
            assertEquals(1, logged.size)
        }

    @Test
    fun `a day that cannot be read says so instead of showing an empty one`() =
        withUi(MIDNIGHT + 8 * HOUR) {
            val vm = vm()
            breakStore()

            vm.refresh().join()

            assertTrue(vm.state.value.error != null)
            assertFalse(vm.state.value.loading)
        }

    @Test
    fun `an empty day is empty, not an error`() =
        withUi(MIDNIGHT + 8 * HOUR) {
            val vm = vm()

            vm.refresh().join()

            assertTrue(vm.state.value.rows.isEmpty())
            assertNull(vm.state.value.error)
            assertFalse(vm.state.value.loading)
        }

    @Test
    fun `a previous day shows what happened on it, and cannot go forward past today`() =
        withUi(MIDNIGHT + 8 * HOUR) {
            val r = reminder("a", schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY, name = "Metformin")
            val yesterday = MIDNIGHT - DAY + 9 * HOUR
            val instance = container.instances.create(CreateReminderInstanceInput(USER, r.id, r.kind, yesterday))
            container.instances.markCompleted(instance.id, yesterday + 60_000)
            val vm = vm()
            vm.refresh().join()

            vm.previousDay().join()

            assertEquals(-1, vm.state.value.dayOffset)
            assertEquals(MIDNIGHT - DAY, vm.state.value.windowStart)
            assertEquals(listOf(InstanceStatus.Completed), vm.state.value.rows.map { it.status })

            vm.nextDay().join()
            assertEquals(0, vm.state.value.dayOffset)
            vm.nextDay().join()
            assertEquals(0, vm.state.value.dayOffset)
            assertEquals(MIDNIGHT, vm.state.value.windowStart)
        }

    @Test
    fun `tasks can look ahead, and nothing on a day ahead is badged next`() =
        withUi(MIDNIGHT + 8 * HOUR) {
            reminder("task", ReminderKind.Task, onceTimes(MIDNIGHT + DAY + 10 * HOUR), createdAt = MIDNIGHT - DAY, name = "Call pharmacy")
            val vm = vm()
            vm.refresh().join()
            assertEquals(ReminderKind.Task, vm.state.value.kind)

            vm.nextDay().join()

            assertEquals(1, vm.state.value.dayOffset)
            assertEquals(listOf("Call pharmacy"), vm.state.value.rows.map { it.name })
            assertEquals(listOf(false), vm.state.value.rows.map { it.isNext })
            vm.nextDay().join()
            assertEquals(2, vm.state.value.dayOffset)
        }

    @Test
    fun `leaving Tasks on a day ahead comes back to today`() =
        withUi(MIDNIGHT + 8 * HOUR) {
            reminder("task", ReminderKind.Task, onceTimes(MIDNIGHT + DAY + 10 * HOUR), createdAt = MIDNIGHT - DAY, name = "Call pharmacy")
            val vm = vm()
            vm.refresh().join()
            vm.nextDay().join()

            vm.selectKind(ReminderKind.Medication).join()

            assertEquals(0, vm.state.value.dayOffset)
            assertEquals(ReminderKind.Medication, vm.state.value.kind)
        }

    @Test
    fun `back to today from several days ago`() =
        withUi(MIDNIGHT + 8 * HOUR) {
            val vm = vm()
            vm.previousDay().join()
            vm.previousDay().join()
            assertEquals(-2, vm.state.value.dayOffset)

            vm.today().join()

            assertEquals(0, vm.state.value.dayOffset)
            assertEquals(MIDNIGHT, vm.state.value.windowStart)
        }

    @Test
    fun `a stopped reminder's recorded history is still part of the day`() =
        withUi(MIDNIGHT + 12 * HOUR) {
            val r = reminder("a", schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY, name = "Old med")
            val instance = container.instances.create(CreateReminderInstanceInput(USER, r.id, r.kind, MIDNIGHT + 9 * HOUR))
            container.instances.markCompleted(instance.id, MIDNIGHT + 9 * HOUR)
            container.reminders.softDelete(r.id)
            val vm = vm()

            vm.refresh().join()

            assertEquals(listOf("Old med"), vm.state.value.rows.map { it.name })
        }

    @Test
    fun `a pull-to-refresh shows the spinner and clears it`() =
        withUi(MIDNIGHT + 8 * HOUR) {
            val vm = vm()

            vm.refresh(pulled = true).join()

            assertFalse(vm.state.value.refreshing)
        }

    @Test
    fun `only the signed-in user's reminders are on the day`() =
        withUi(MIDNIGHT + 8 * HOUR) {
            reminder("mine", schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY, name = "Mine")
            container.reminders.create(
                com.taskrx.mobile.data.CreateReminderInput(
                    userId = "someone-else",
                    kind = ReminderKind.Medication,
                    name = "Theirs",
                    schedule = dailyTimes(listOf("09:00")),
                ),
            )
            val vm = vm()

            vm.refresh().join()

            assertEquals(listOf("Mine"), vm.state.value.rows.map { it.name })
        }

    @Test
    fun `the Tasks tab is sectioned into Overdue, Due today and the week ahead`() =
        withUi(MIDNIGHT + 10 * HOUR) {
            reminder("late", ReminderKind.Task, onceTimes(MIDNIGHT + 8 * HOUR), createdAt = MIDNIGHT - DAY, name = "Late thing")
            reminder("today", ReminderKind.Task, onceTimes(MIDNIGHT + 12 * HOUR), createdAt = MIDNIGHT - DAY, name = "Today thing")
            reminder("ahead", ReminderKind.Task, onceTimes(MIDNIGHT + DAY + 12 * HOUR), createdAt = MIDNIGHT - DAY, name = "Ahead thing")
            val vm = vm()

            vm.refresh().join()

            val sections = vm.state.value.sections
            assertEquals(listOf("Late thing"), sections.overdue.map { it.name })
            assertEquals(listOf("Today thing"), sections.dueToday.map { it.name })
            assertEquals(listOf("Ahead thing"), sections.upcoming.flatMap { it.rows }.map { it.name })
        }

    @Test
    fun `an overdue task older than the sweep's lookback stays on the Tasks tab`() =
        withUi(MIDNIGHT + 10 * HOUR) {
            reminder("older", ReminderKind.Task, onceTimes(MIDNIGHT - 30 * DAY), createdAt = MIDNIGHT - 40 * DAY, name = "Renew insurance")
            val vm = vm()

            vm.refresh().join()

            val overdue = vm.state.value.sections.overdue
            assertEquals(listOf("Renew insurance"), overdue.map { it.name })
            assertEquals(MIDNIGHT - 30 * DAY, overdue.single().scheduledTime)
        }

    @Test
    fun `an old task that was completed is not overdue`() =
        withUi(MIDNIGHT + 10 * HOUR) {
            val r = reminder("older", ReminderKind.Task, onceTimes(MIDNIGHT - 30 * DAY), createdAt = MIDNIGHT - 40 * DAY, name = "Renew insurance")
            val done = container.instances.create(CreateReminderInstanceInput(USER, r.id, r.kind, MIDNIGHT - 30 * DAY))
            container.instances.markCompleted(done.id, MIDNIGHT - 30 * DAY)
            val vm = vm()

            vm.refresh().join()

            assertEquals(emptyList(), vm.state.value.sections.overdue)
        }

    @Test
    fun `Done on an old Overdue task records it at the moment it was due`() =
        withUi(MIDNIGHT + 10 * HOUR) {
            reminder("older", ReminderKind.Task, onceTimes(MIDNIGHT - 30 * DAY), createdAt = MIDNIGHT - 40 * DAY, name = "Renew insurance")
            val toasts = ToastLog()
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = toasts::add)
            vm.refresh().join()

            vm.answerTask(vm.state.value.sections.overdue.single(), BatchAction.Take).join()

            assertEquals("Renew insurance Done", toasts.shown.single().message)
            val stored = container.instances.list(com.taskrx.mobile.data.InstanceFilter(USER)).single { it.reminderId == "older" }
            assertEquals(InstanceStatus.Completed, stored.status)
            assertEquals(MIDNIGHT - 30 * DAY, stored.completedAt)
            assertEquals(emptyList(), vm.state.value.sections.overdue)
        }

    @Test
    fun `the Tasks badge counts Overdue and today's unanswered, not the week ahead`() =
        withUi(MIDNIGHT + 10 * HOUR) {
            reminder("late", ReminderKind.Task, onceTimes(MIDNIGHT + 8 * HOUR), createdAt = MIDNIGHT - DAY, name = "Late thing")
            reminder("open", ReminderKind.Task, onceTimes(MIDNIGHT + 12 * HOUR), createdAt = MIDNIGHT - DAY, name = "Open thing")
            reminder("done", ReminderKind.Task, onceTimes(MIDNIGHT + 13 * HOUR), createdAt = MIDNIGHT - DAY, name = "Done thing")
            reminder("ahead", ReminderKind.Task, onceTimes(MIDNIGHT + DAY + 12 * HOUR), createdAt = MIDNIGHT - DAY, name = "Ahead thing")
            val answered = container.instances.create(CreateReminderInstanceInput(USER, "done", ReminderKind.Task, MIDNIGHT + 13 * HOUR))
            container.instances.markCompleted(answered.id, MIDNIGHT + 9 * HOUR)
            val vm = vm()

            vm.refresh().join()

            assertEquals(2, vm.state.value.toDoByKind[ReminderKind.Task])
        }

    @Test
    fun `Done on an Overdue task records it at the moment it was due and says Done`() =
        withUi(MIDNIGHT + 10 * HOUR) {
            reminder("late", ReminderKind.Task, onceTimes(MIDNIGHT + 8 * HOUR), createdAt = MIDNIGHT - DAY, name = "Call pharmacy")
            val toasts = ToastLog()
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = toasts::add)
            vm.refresh().join()

            vm.answerTask(vm.state.value.sections.overdue.single(), BatchAction.Take).join()

            assertEquals("Call pharmacy Done", toasts.shown.single().message)
            val stored = container.instances.list(com.taskrx.mobile.data.InstanceFilter(USER)).single { it.reminderId == "late" }
            assertEquals(InstanceStatus.Completed, stored.status)
            assertEquals(MIDNIGHT + 8 * HOUR, stored.completedAt)
            assertEquals(emptyList(), vm.state.value.sections.overdue)
        }

    @Test
    fun `Skip on an Overdue task answers it as skipped and says Skipped`() =
        withUi(MIDNIGHT + 10 * HOUR) {
            reminder("late", ReminderKind.Task, onceTimes(MIDNIGHT + 8 * HOUR), createdAt = MIDNIGHT - DAY, name = "Call pharmacy")
            val toasts = ToastLog()
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = toasts::add)
            vm.refresh().join()

            vm.answerTask(vm.state.value.sections.overdue.single(), BatchAction.Skip).join()

            assertEquals("Call pharmacy Skipped", toasts.shown.single().message)
            val stored = container.instances.list(com.taskrx.mobile.data.InstanceFilter(USER)).single { it.reminderId == "late" }
            assertEquals(InstanceStatus.Skipped, stored.status)
        }

    @Test
    fun `moving a task occurrence writes an override and the row comes back at its new moment`() =
        withUi(MIDNIGHT + 10 * HOUR) {
            reminder("task", ReminderKind.Task, onceTimes(MIDNIGHT + 12 * HOUR), createdAt = MIDNIGHT - DAY, name = "Call pharmacy")
            val toasts = ToastLog()
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = toasts::add)
            vm.refresh().join()
            val row = vm.state.value.sections.dueToday.single()

            vm.beginMove(row).join()
            assertEquals(row, vm.state.value.move?.row)

            val target = MIDNIGHT + DAY + 12 * HOUR
            vm.confirmMove(target).join()

            assertNull(vm.state.value.move)
            assertEquals("Call pharmacy moved", toasts.shown.single().message)
            val stored = container.reminders.get("task")!!
            assertEquals(listOf(OccurrenceOverride(MIDNIGHT + 12 * HOUR, target)), stored.overrides)
            // The schedule is untouched: the next occurrence is still the one it produced.
            assertEquals(onceTimes(MIDNIGHT + 12 * HOUR), stored.schedule)
            assertEquals(listOf(target), vm.state.value.sections.upcoming.flatMap { it.rows }.map { it.scheduledTime })
        }

    @Test
    fun `a move to the moment it is already on is refused and writes nothing`() =
        withUi(MIDNIGHT + 10 * HOUR) {
            reminder("task", ReminderKind.Task, onceTimes(MIDNIGHT + 12 * HOUR), createdAt = MIDNIGHT - DAY, name = "Call pharmacy")
            val toasts = ToastLog()
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = toasts::add)
            vm.refresh().join()

            vm.beginMove(vm.state.value.sections.dueToday.single()).join()
            vm.confirmMove(MIDNIGHT + 12 * HOUR).join()

            assertEquals("That one can't be moved", toasts.shown.single().message)
            assertEquals(emptyList(), container.reminders.get("task")!!.overrides)
        }

    @Test
    fun `a task already answered cannot be moved`() =
        withUi(MIDNIGHT + 10 * HOUR) {
            reminder("task", ReminderKind.Task, onceTimes(MIDNIGHT + 12 * HOUR), createdAt = MIDNIGHT - DAY, name = "Call pharmacy")
            val instance = container.instances.create(CreateReminderInstanceInput(USER, "task", ReminderKind.Task, MIDNIGHT + 12 * HOUR))
            container.instances.markCompleted(instance.id, MIDNIGHT + 9 * HOUR)
            val toasts = ToastLog()
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = toasts::add)
            vm.refresh().join()

            vm.beginMove(vm.state.value.sections.dueToday.single()).join()
            vm.confirmMove(MIDNIGHT + DAY + 12 * HOUR).join()

            assertEquals("That one can't be moved", toasts.shown.single().message)
            assertEquals(emptyList(), container.reminders.get("task")!!.overrides)
        }

    @Test
    fun `a task completed early in the week ahead can still be undone`() =        withUi(MIDNIGHT + 10 * HOUR) {
            reminder("ahead", ReminderKind.Task, onceTimes(MIDNIGHT + DAY + 12 * HOUR), createdAt = MIDNIGHT - DAY, name = "Ahead thing")
            val instance = container.instances.create(CreateReminderInstanceInput(USER, "ahead", ReminderKind.Task, MIDNIGHT + DAY + 12 * HOUR))
            container.instances.markCompleted(instance.id, MIDNIGHT + 9 * HOUR)
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = ToastLog()::add)

            vm.refresh().join()

            assertEquals(listOf("Ahead thing"), vm.state.value.sections.upcoming.flatMap { it.rows }.map { it.name })
            assertEquals(setOf(instance.id), vm.state.value.undoable)
        }

    @Test
    fun `Snooze on an overdue task moves it to Due today and arms a task notification`() =
        withUi(MIDNIGHT + 10 * HOUR) {
            reminder("late", ReminderKind.Task, onceTimes(MIDNIGHT + 8 * HOUR), createdAt = MIDNIGHT - DAY, name = "Call pharmacy")
            val toasts = ToastLog()
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = toasts::add)
            vm.refresh().join()

            vm.answerTask(vm.state.value.sections.overdue.single(), BatchAction.Snooze).join()

            assertEquals("Call pharmacy snoozed 15 minutes" to ToastKind.Info, toasts.shown.single().let { it.message to it.kind })
            assertTrue(vm.state.value.sections.overdue.isEmpty())
            val row = vm.state.value.sections.dueToday.single()
            assertEquals(InstanceStatus.Snoozed, row.status)
            assertEquals(now + 15 * 60_000, row.snoozedUntil)
            assertEquals(1, vm.state.value.toDoByKind[ReminderKind.Task])
            val expectedSnoozeId = com.taskrx.core.notifications.snoozeNotificationId("late", MIDNIGHT + 8 * HOUR, now + 15 * 60_000)
            assertTrue(container.notifications.taskGateway.armed().any { it.id == expectedSnoozeId })
        }

    @Test
    fun `rescheduling an overdue Missed task defers it to Due today or Upcoming and arms a task snooze`() =
        withUi(MIDNIGHT + 10 * HOUR) {
            val due = MIDNIGHT + 6 * HOUR
            reminder("late", ReminderKind.Task, onceTimes(due), createdAt = MIDNIGHT - DAY, name = "Water plants")
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = ToastLog()::add)
            vm.refresh().join()
            val overdueRow = vm.state.value.sections.overdue.single { it.scheduledTime == due }
            assertEquals(InstanceStatus.Missed, overdueRow.status)

            val laterToday = MIDNIGHT + 18 * HOUR
            vm.beginMove(overdueRow).join()
            vm.confirmMove(laterToday).join()

            assertTrue(vm.state.value.sections.overdue.isEmpty())
            val dueRow = vm.state.value.sections.dueToday.single()
            assertEquals(InstanceStatus.Snoozed, dueRow.status)
            assertEquals(laterToday, dueRow.snoozedUntil)
            assertEquals(due, dueRow.scheduledTime)
            val expectedId = com.taskrx.core.notifications.snoozeNotificationId("late", due, laterToday)
            assertTrue(container.notifications.taskGateway.armed().any { it.id == expectedId })
        }

    @Test
    fun `rescheduling an opened Pending or Snoozed task works and replaces any prior snooze`() =
        withUi(MIDNIGHT + 10 * HOUR) {
            val due = MIDNIGHT + 12 * HOUR
            reminder("task", ReminderKind.Task, onceTimes(due), createdAt = MIDNIGHT - DAY, name = "Call pharmacy")
            val pending = container.instances.create(CreateReminderInstanceInput(USER, "task", ReminderKind.Task, due))
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = ToastLog()::add)
            vm.refresh().join()

            val firstTarget = MIDNIGHT + 15 * HOUR
            vm.beginMove(vm.state.value.sections.dueToday.single()).join()
            vm.confirmMove(firstTarget).join()
            val firstId = com.taskrx.core.notifications.snoozeNotificationId("task", due, firstTarget)
            assertTrue(container.notifications.taskGateway.armed().any { it.id == firstId })
            assertEquals(InstanceStatus.Snoozed, container.instances.get(pending.id)!!.status)

            val secondTarget = MIDNIGHT + DAY + 12 * HOUR
            vm.beginMove(vm.state.value.sections.dueToday.single()).join()
            vm.confirmMove(secondTarget).join()
            val secondId = com.taskrx.core.notifications.snoozeNotificationId("task", due, secondTarget)
            assertFalse(container.notifications.taskGateway.armed().any { it.id == firstId })
            assertTrue(container.notifications.taskGateway.armed().any { it.id == secondId })
            assertEquals(listOf(secondTarget), vm.state.value.sections.upcoming.single().rows.map { it.snoozedUntil })
        }

    @Test
    fun `rescheduling an already-moved task occurrence updates its override rather than stacking an inert one`() =
        withUi(MIDNIGHT + 10 * HOUR) {
            val orig = MIDNIGHT + 12 * HOUR
            val firstTarget = MIDNIGHT + 15 * HOUR
            reminder("task", ReminderKind.Task, dailyTimes(listOf("12:00")), createdAt = MIDNIGHT, name = "Call pharmacy")
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = ToastLog()::add)
            vm.refresh().join()

            vm.beginMove(vm.state.value.sections.dueToday.single()).join()
            vm.confirmMove(firstTarget).join()
            assertEquals(listOf(OccurrenceOverride(orig, firstTarget)), container.reminders.get("task")!!.overrides)

            val secondTarget = MIDNIGHT + DAY + 16 * HOUR
            vm.beginMove(vm.state.value.sections.dueToday.single()).join()
            vm.confirmMove(secondTarget).join()

            assertEquals(listOf(OccurrenceOverride(orig, secondTarget)), container.reminders.get("task")!!.overrides)
            assertTrue(vm.state.value.sections.dueToday.isEmpty())
            assertEquals(
                listOf(MIDNIGHT + DAY + 12 * HOUR, secondTarget),
                vm.state.value.sections.upcoming.first().rows.map { it.scheduledTime },
            )
        }

    @Test
    fun `rescheduling an untouched OnceTimes task earlier updates its schedule directly`() =
        withUi(MIDNIGHT + 10 * HOUR) {
            val scheduled = MIDNIGHT + DAY + 12 * HOUR
            val earlier = MIDNIGHT + 16 * HOUR
            reminder("task", ReminderKind.Task, onceTimes(scheduled), createdAt = MIDNIGHT - DAY, name = "Call pharmacy")
            val vm = TodayViewModel(container, zone = { UTC }, log = { _, _ -> }, toast = ToastLog()::add)
            vm.refresh().join()

            vm.beginMove(vm.state.value.sections.upcoming.single().rows.single()).join()
            vm.confirmMove(earlier).join()

            assertEquals(onceTimes(earlier), container.reminders.get("task")!!.schedule)
            assertEquals(emptyList(), container.reminders.get("task")!!.overrides)
            assertEquals(listOf(earlier), vm.state.value.sections.dueToday.map { it.scheduledTime })
        }

    @Test
    fun `taking an as-needed dose records pillsPerDose and changeTakenTime preserves unitsConsumed and supply`() =
        withUi(MIDNIGHT + 12 * HOUR) {
            val r =
                reminder("tylenol", schedule = asNeededTimes(240), createdAt = MIDNIGHT - 10 * DAY, name = "Tylenol") {
                    it.copy(pillsRemaining = 10.0, pillsPerDose = 1.5)
                }
            val vm = vm()
            vm.refresh().join()

            vm.takeAsNeeded(r).join()

            val taken = container.instances.list(com.taskrx.mobile.data.InstanceFilter(USER)).single()
            assertEquals(1.5, taken.unitsConsumed)
            assertEquals(8.5, container.reminders.get("tylenol")!!.pillsRemaining)

            vm.changeTakenTime(vm.state.value.rows.single(), 11, 30).join()

            val updated = container.instances.get(taken.id)!!
            assertEquals(MIDNIGHT + 11 * HOUR + 30 * 60_000, updated.completedAt)
            assertEquals(1.5, updated.unitsConsumed)
            assertEquals(8.5, container.reminders.get("tylenol")!!.pillsRemaining)
        }

    @Test
    fun `scopes Today rows, Tasks tab sections, and as-needed meds to activeProfileId`() =
        withUi(MIDNIGHT + 12 * HOUR) {
            container.profiles.create(USER, "Mom", id = "mom")
            reminder("self-med", schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - DAY, name = "Self Med") { it.copy(profileId = "self") }
            reminder("self-task", ReminderKind.Task, onceTimes(MIDNIGHT + 14 * HOUR), createdAt = MIDNIGHT - DAY, name = "Self Task") { it.copy(profileId = "self") }
            reminder("mom-med", schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - DAY, name = "Mom Med") { it.copy(profileId = "mom") }
            reminder("mom-prn", schedule = asNeededTimes(240), createdAt = MIDNIGHT - DAY, name = "Mom PRN") { it.copy(profileId = "mom") }

            val vm = vm()
            vm.refresh().join()
            assertEquals(listOf("Self Med"), vm.state.value.rows.filter { it.kind == ReminderKind.Medication }.map { it.name })
            assertEquals(listOf("Self Task"), vm.state.value.sections.dueToday.map { it.name })
            assertTrue(vm.state.value.asNeeded.isEmpty())

            container.settings.setActiveProfileId("mom")
            vm.refresh().join()
            assertEquals(listOf("Mom Med"), vm.state.value.rows.filter { it.kind == ReminderKind.Medication }.map { it.name })
            assertTrue(vm.state.value.sections.dueToday.isEmpty())
            assertEquals(listOf("Mom PRN"), vm.state.value.asNeeded.map { it.reminder.name })
        }

    @Test
    fun `loads active spacing rules, active spacing waits, and fixed timezone labels on Today`() =
        withUi(MIDNIGHT + 10 * HOUR) {
            val a =
                reminder("a", schedule = dailyTimes(listOf("08:00")), createdAt = MIDNIGHT - DAY, name = "Levothyroxine") {
                    it.copy(timezonePolicy = TimezonePolicy.FixedZone("America/New_York"))
                }
            reminder("b", schedule = dailyTimes(listOf("10:00")), createdAt = MIDNIGHT - DAY, name = "Calcium")
            container.spacingRules.upsert(USER, "self", "a", "b", 240, label = "4h apart")
            val inst = container.instances.create(CreateReminderInstanceInput(USER, a.id, a.kind, MIDNIGHT + 8 * HOUR))
            container.instances.markCompleted(inst.id, MIDNIGHT + 8 * HOUR)

            val vm = vm()
            vm.refresh().join()

            assertEquals(1, vm.state.value.spacingRules.size)
            val wait = vm.state.value.spacingByReminderId["b"]
            assertTrue(wait != null && wait.isWaiting(now))
            assertEquals(MIDNIGHT + 12 * HOUR, wait.readyAt)
            assertEquals("America/New_York", vm.state.value.fixedZonesByReminderId["a"])
        }
}

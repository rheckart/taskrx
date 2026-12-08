package com.taskrx.mobile.ui

import com.taskrx.core.domain.DailyTimes
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.NoneTimes
import com.taskrx.core.domain.PauseWindow
import com.taskrx.core.domain.PhaseRule
import com.taskrx.core.domain.ReminderAction
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.ReminderPhase
import com.taskrx.core.domain.SourceKind
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.noneTimes
import com.taskrx.core.domain.onceTimes
import com.taskrx.core.domain.phasedTimes
import com.taskrx.mobile.DAY
import com.taskrx.mobile.HOUR
import com.taskrx.mobile.USER
import com.taskrx.mobile.data.CreateReminderInstanceInput
import com.taskrx.mobile.data.InstanceFilter
import com.taskrx.mobile.ui.components.ToastKind
import com.taskrx.mobile.ui.reminders.EditReminderViewModel
import com.taskrx.mobile.ui.reminders.EditState
import com.taskrx.mobile.ui.reminders.PauseChoice
import com.taskrx.mobile.ui.reminders.RemindersViewModel
import java.time.Instant
import java.time.ZoneId
import java.time.ZoneOffset
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private val NOW = Instant.parse("2026-08-06T12:00:00Z").toEpochMilli()

@RunWith(RobolectricTestRunner::class)
class RemindersViewModelTest {
    @Test
    fun `every live Reminder of either Kind is listed with when it was last done`() =
        withUi(NOW) {
            reminder("med", name = "Metformin", schedule = dailyTimes(listOf("09:00")))
            reminder("task", ReminderKind.Task, onceTimes(NOW + HOUR), name = "Call pharmacy")
            reminder("gone", name = "Old")
            container.reminders.softDelete("gone")
            container.instances.create(
                CreateReminderInstanceInput(USER, "med", ReminderKind.Medication, NOW - HOUR, InstanceStatus.Completed, completedAt = NOW - HOUR),
            )
            val vm = RemindersViewModel(container)

            vm.refresh().join()

            val entries = vm.state.value.entries
            assertEquals(setOf("Metformin", "Call pharmacy"), entries.map { it.reminder.name }.toSet())
            assertEquals(NOW - HOUR, entries.single { it.reminder.id == "med" }.lastCompleted?.completedAt)
            assertNull(entries.single { it.reminder.id == "task" }.lastCompleted)
        }

    @Test
    fun `stopping one keeps its history, drops it from the list and silences its alarm`() =
        withUi(NOW) {
            val r = reminder("med", name = "Metformin", schedule = onceTimes(NOW + 2 * HOUR))
            container.instances.create(
                CreateReminderInstanceInput(USER, "med", ReminderKind.Medication, NOW - HOUR, InstanceStatus.Completed, completedAt = NOW - HOUR),
            )
            container.notifications.rescheduleAfterWrite(USER)
            assertTrue(alarms().any { it.triggerAtTime == NOW + 2 * HOUR })
            val vm = RemindersViewModel(container)
            vm.refresh().join()

            vm.stop(r).join()

            assertTrue(vm.state.value.entries.isEmpty())
            assertFalse(container.reminders.get("med")!!.active)
            assertEquals(1, container.instances.list(InstanceFilter(USER)).size)
            assertTrue(alarms().none { it.triggerAtTime == NOW + 2 * HOUR })
            assertEquals("Stopped Metformin" to ToastKind.Success, container.toaster.current.value?.let { it.message to it.kind })
        }

    @Test
    fun `a stop that cannot be written says so`() =
        withUi(NOW) {
            val r = reminder("med")
            val vm = RemindersViewModel(container)
            vm.refresh().join()
            breakStore()

            vm.stop(r).join()

            assertEquals(ToastKind.Error, container.toaster.current.value?.kind)
        }

    @Test
    fun `an unreadable list says so`() =
        withUi(NOW) {
            val vm = RemindersViewModel(container)
            breakStore()

            vm.refresh().join()

            assertNotNull(vm.state.value.error)
            assertFalse(vm.state.value.loading)
        }

    // ---- pause ----

    @Test
    fun `pausing silences the alarms inside the window and keeps the Reminder listed with its pause`() =
        withUi(NOW) {
            val r = reminder("med", name = "Warfarin", schedule = onceTimes(NOW + 2 * HOUR))
            container.notifications.rescheduleAfterWrite(USER)
            assertTrue(alarms().any { it.triggerAtTime == NOW + 2 * HOUR })
            val vm = RemindersViewModel(container)
            vm.refresh().join()

            vm.pause(r, PauseChoice(NOW, NOW + 24 * HOUR)).join()

            val entry = vm.state.value.entries.single()
            assertEquals(PauseWindow(NOW, NOW + 24 * HOUR), entry.pause)
            assertTrue(entry.reminder.active)
            assertTrue(alarms().none { it.triggerAtTime == NOW + 2 * HOUR })
            assertEquals("Paused Warfarin" to ToastKind.Success, container.toaster.current.value?.let { it.message to it.kind })
        }

    @Test
    fun `a snooze already armed does not ring inside a pause that has begun`() =
        withUi(NOW) {
            val r = reminder("med", name = "Warfarin", schedule = dailyTimes(listOf("09:00")))
            container.notifications.scheduler.snooze("med", NOW - HOUR, NOW + 15 * 60_000)
            assertTrue(alarms().any { it.triggerAtTime == NOW + 15 * 60_000 })
            val vm = RemindersViewModel(container)
            vm.refresh().join()

            vm.pause(r, PauseChoice(NOW, null)).join()

            assertTrue(alarms().none { it.triggerAtTime == NOW + 15 * 60_000 }, "the snooze still rings")
            assertTrue(container.notifications.snoozes.all().isEmpty())
        }

    @Test
    fun `a snooze is left alone by a pause that starts later`() =
        withUi(NOW) {
            val r = reminder("med", name = "Warfarin", schedule = dailyTimes(listOf("09:00")))
            container.notifications.scheduler.snooze("med", NOW - HOUR, NOW + 15 * 60_000)
            val vm = RemindersViewModel(container)
            vm.refresh().join()

            vm.pause(r, PauseChoice(NOW + 2 * DAY, null)).join()

            assertTrue(alarms().any { it.triggerAtTime == NOW + 15 * 60_000 })
        }

    @Test
    fun `resuming brings the alarms back`() =
        withUi(NOW) {
            val r = reminder("med", name = "Warfarin", schedule = onceTimes(NOW + 2 * HOUR))
            val vm = RemindersViewModel(container)
            vm.refresh().join()
            vm.pause(r, PauseChoice(NOW, null)).join()
            assertTrue(alarms().none { it.triggerAtTime == NOW + 2 * HOUR })

            vm.resume(r).join()

            assertNull(vm.state.value.entries.single().pause)
            assertTrue(alarms().any { it.triggerAtTime == NOW + 2 * HOUR })
            assertEquals("Resumed Warfarin" to ToastKind.Success, container.toaster.current.value?.let { it.message to it.kind })
        }

    @Test
    fun `a pause that finished is no longer shown as one`() =
        withUi(NOW) {
            val r = reminder("med")
            container.reminders.pause("med", NOW, NOW + HOUR)
            val vm = RemindersViewModel(container)
            vm.refresh().join()
            assertNotNull(vm.state.value.entries.single().pause)

            now = NOW + 2 * HOUR
            vm.refresh().join()

            assertNull(vm.state.value.entries.single().pause)
            assertEquals(1, vm.state.value.entries.single().reminder.pauses.size, "the window is kept for the sweep")
        }

    @Test
    fun `a pause on top of a pause says so`() =
        withUi(NOW) {
            val r = reminder("med")
            val vm = RemindersViewModel(container)
            vm.refresh().join()
            vm.pause(r, PauseChoice(NOW, null)).join()

            vm.pause(r, PauseChoice(NOW + HOUR, null)).join()

            assertEquals("It is already paused." to ToastKind.Error, container.toaster.current.value?.let { it.message to it.kind })
        }

    @Test
    fun `a resume that cannot be written says so`() =
        withUi(NOW) {
            val r = reminder("med")
            val vm = RemindersViewModel(container)
            vm.refresh().join()
            breakStore()

            vm.resume(r).join()

            assertEquals(ToastKind.Error, container.toaster.current.value?.kind)
        }

    @Test
    fun `a finished phased regimen resolves to CourseCompleted in zone and offers Stop only`() {
        // 2026-08-01 + 3 days = Aug 1, 2, 3 at 09:00. At 2026-08-03T10:00:00Z, UTC is past 09:00
        // (CourseCompleted), while America/New_York is 06:00 EDT (still Active).
        val boundary = Instant.parse("2026-08-03T10:00:00Z").toEpochMilli()
        val taper = phasedTimes("2026-08-01", listOf(PhaseRule(3, listOf("09:00"), 1.0)))

        withUi(boundary) {
            reminder("taper", name = "Prednisone", schedule = taper)

            val utcVm = RemindersViewModel(container, zone = { ZoneOffset.UTC })
            utcVm.refresh().join()
            val utcEntry = utcVm.state.value.entries.single()
            assertEquals(ReminderPhase.CourseCompleted, utcEntry.phase)
            assertEquals(setOf(ReminderAction.Stop), utcEntry.actions)

            val nyVm = RemindersViewModel(container, zone = { ZoneId.of("America/New_York") })
            nyVm.refresh().join()
            val nyEntry = nyVm.state.value.entries.single()
            assertEquals(ReminderPhase.Active, nyEntry.phase)
            assertTrue(ReminderAction.Pause in nyEntry.actions)
        }
    }

    // ---- edit ----

    private suspend fun com.taskrx.mobile.Fixture.editing(id: String): Pair<EditReminderViewModel, EditState.Editing> {
        val vm = EditReminderViewModel(container)
        vm.load(id).join()
        return vm to assertIs<EditState.Editing>(vm.state.value)
    }

    @Test
    fun `the form starts from what is stored`() =
        withUi(NOW) {
            reminder("med", schedule = dailyTimes(listOf("09:00")), name = "Metformin") { it.copy(dosage = "500mg", instructions = "with food") }
            reminder("task", ReminderKind.Task, noneTimes(), name = "Call") { it.copy(instructions = "ask about repeat") }

            assertEquals("500mg", editing("med").second.detail)
            assertEquals("ask about repeat", editing("task").second.detail)
            assertEquals(dailyTimes(listOf("09:00")), editing("med").second.schedule)
        }

    @Test
    fun `an unknown, stopped or absent Reminder is not editable`() =
        withUi(NOW) {
            reminder("gone")
            container.reminders.softDelete("gone")
            for (id in listOf("nope", "gone", null)) {
                val vm = EditReminderViewModel(container)
                vm.load(id).join()
                assertEquals(EditState.NotFound, vm.state.value)
            }
        }

    @Test
    fun `another user's Reminder is not editable here`() =
        withUi(NOW) {
            container.reminders.create(
                com.taskrx.mobile.data.CreateReminderInput(id = "theirs", userId = "someone-else", kind = ReminderKind.Task, name = "Theirs", schedule = noneTimes()),
            )
            val vm = EditReminderViewModel(container)

            vm.load("theirs").join()

            assertEquals(EditState.NotFound, vm.state.value)
        }

    @Test
    fun `saving a medication changes name, dosage and Schedule, keeps its instructions and re-arms`() =
        withUi(NOW) {
            reminder("med", schedule = dailyTimes(listOf("09:00")), name = "Metformin") { it.copy(dosage = "500mg", instructions = "with food") }
            val (vm) = editing("med")

            vm.setName(" Metformin XR ")
            vm.setDetail("  ")
            vm.setSchedule(onceTimes(NOW + 3 * HOUR))
            vm.save().join()

            val row = container.reminders.get("med")!!
            assertEquals("Metformin XR", row.name)
            assertNull(row.dosage)
            assertEquals("with food", row.instructions)
            assertEquals(onceTimes(NOW + 3 * HOUR), row.schedule)
            assertTrue((vm.state.value as EditState.Editing).saved)
            assertEquals("Saved", container.toaster.current.value?.message)
            assertTrue(alarms().any { it.triggerAtTime == NOW + 3 * HOUR })
        }

    @Test
    fun `saving a task changes its notes and leaves dosage alone`() =
        withUi(NOW) {
            reminder("task", ReminderKind.Task, noneTimes(), name = "Call") { it.copy(dosage = "stray") }
            val (vm) = editing("task")

            vm.setDetail(" ask about repeat ")
            vm.save().join()

            val row = container.reminders.get("task")!!
            assertEquals("ask about repeat", row.instructions)
            assertEquals("stray", row.dosage)
        }

    @Test
    fun `an unsavable form writes nothing`() =
        withUi(NOW) {
            reminder("med", schedule = dailyTimes(listOf("09:00")), name = "Metformin")
            val (vm) = editing("med")
            val before = container.reminders.get("med")

            vm.setName(" ")
            vm.save().join()
            vm.setName("X")
            vm.setSchedule(dailyTimes(emptyList()))
            vm.save().join()

            assertEquals(before, container.reminders.get("med"))
        }

    @Test
    fun `a second save cannot write twice`() =
        withUi(NOW) {
            reminder("med", name = "A")
            val (vm) = editing("med")
            vm.setName("B")

            vm.save().join()
            val queued = pendingEventCount()
            vm.save().join()

            assertEquals(queued, pendingEventCount())
        }

    @Test
    fun `a failed save keeps the form open and can be tried again`() =
        withUi(NOW) {
            reminder("med", name = "A")
            val (vm) = editing("med")
            vm.setName("B")
            breakStore()

            vm.save().join()

            val state = vm.state.value as EditState.Editing
            assertNotNull(state.error)
            assertFalse(state.saved)
            assertTrue(state.canSave)
            assertEquals(ToastKind.Error, container.toaster.current.value?.kind)
        }

    // ---- notices about this ----

    @Test
    fun `the form offers the watched sources a rule can name`() =
        withUi(NOW) {
            reminder("task", ReminderKind.Task, noneTimes(), name = "Bins")
            container.watchSources.create(
                com.taskrx.mobile.data.CreateWatchedSourceInput(USER, SourceKind.Email, "waste@city.example", "Waste"),
            )

            val (_, state) = editing("task")

            assertEquals(listOf("Waste"), state.watchedSources.map { it.label })
        }

    @Test
    fun `adding a rule records it on the task and removes it again`() =
        withUi(NOW) {
            reminder("task", ReminderKind.Task, noneTimes(), name = "Bins")
            val source =
                container.watchSources.create(
                    com.taskrx.mobile.data.CreateWatchedSourceInput(USER, SourceKind.Email, "waste@city.example", "Waste"),
                )
            val (vm, _) = editing("task")

            vm.addNoticeRule(source, " collection , bins ").join()

            val rule = container.reminders.get("task")!!.noticeRules.single()
            assertEquals(SourceKind.Email, rule.sourceKind)
            assertEquals("waste@city.example", rule.sourceValue)
            assertEquals(listOf("collection", "bins"), rule.terms)
            assertEquals(listOf(rule), (vm.state.value as EditState.Editing).reminder.noticeRules)

            vm.removeNoticeRule(0).join()

            assertTrue(container.reminders.get("task")!!.noticeRules.isEmpty())
            assertTrue((vm.state.value as EditState.Editing).reminder.noticeRules.isEmpty())
        }

    @Test
    fun `a rule with no words matches any notice from its source`() =
        withUi(NOW) {
            reminder("task", ReminderKind.Task, noneTimes(), name = "Bins")
            val source =
                container.watchSources.create(
                    com.taskrx.mobile.data.CreateWatchedSourceInput(USER, SourceKind.App, "com.example.app", "Example"),
                )
            val (vm, _) = editing("task")

            vm.addNoticeRule(source, "  , ").join()

            assertEquals(emptyList(), container.reminders.get("task")!!.noticeRules.single().terms)
        }

    @Test
    fun `edits to a Reminder that is not loaded are ignored`() =
        withUi(NOW) {
            val vm = EditReminderViewModel(container)
            vm.setName("x")
            vm.save().join()
            assertEquals(EditState.Loading, vm.state.value)
        }

    @Test
    fun `RemindersViewModel scopes to activeProfileId and EditReminderViewModel hides single-profile label`() =
        withUi(NOW) {
            reminder("self-r", name = "Self Med") { it.copy(profileId = "self") }

            val remindersVm = RemindersViewModel(container)
            remindersVm.refresh().join()
            assertEquals(listOf("Self Med"), remindersVm.state.value.entries.map { it.reminder.name })
            assertNull(editing("self-r").second.profileName)

            container.profiles.create(USER, "Mom", id = "mom")
            reminder("mom-r", name = "Mom Med") { it.copy(profileId = "mom") }

            container.settings.setActiveProfileId("mom")
            remindersVm.refresh().join()
            assertEquals(listOf("Mom Med"), remindersVm.state.value.entries.map { it.reminder.name })
            assertEquals("Mom", editing("mom-r").second.profileName)
            assertEquals("Me", editing("self-r").second.profileName)
        }
}

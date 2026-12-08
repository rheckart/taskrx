package com.taskrx.mobile.ui

import com.taskrx.core.domain.DailyTimes
import com.taskrx.core.domain.NoneTimes
import com.taskrx.core.domain.OnceTimes
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.TimezonePolicy
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.intervalTimes
import com.taskrx.mobile.Fixture
import com.taskrx.mobile.USER
import com.taskrx.mobile.ui.components.ToastKind
import com.taskrx.mobile.ui.forms.NewReminderViewModel
import java.time.Instant
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private val NOW = Instant.parse("2026-01-15T12:00:00Z").toEpochMilli()

/** The manual new-reminder forms, one per Kind. */
@RunWith(RobolectricTestRunner::class)
class NewReminderViewModelTest {
    private fun Fixture.vm(kind: ReminderKind) = NewReminderViewModel(container, kind)

    private suspend fun Fixture.saved() = container.reminders.list(USER, includeInactive = true)

    @Test
    fun `a task starts as a one-off, a medication as daily`() =
        withUi(NOW) {
            assertIs<OnceTimes>(vm(ReminderKind.Task).state.value.schedule)
            assertEquals(NOW + 3_600_000, (vm(ReminderKind.Task).state.value.schedule as OnceTimes).at)
            assertIs<DailyTimes>(vm(ReminderKind.Medication).state.value.schedule)
        }

    @Test
    fun `nothing can be saved until it has a name and a schedule that can come due`() =
        withUi(NOW) {
            val vm = vm(ReminderKind.Medication)
            assertFalse(vm.state.value.canSave)

            vm.setName("  ")
            assertFalse(vm.state.value.canSave)

            vm.setName("Metformin")
            assertTrue(vm.state.value.canSave)

            vm.setSchedule(dailyTimes(emptyList()))
            assertFalse(vm.state.value.canSave)

            vm.setSchedule(intervalTimes(0, NOW))
            assertFalse(vm.state.value.canSave)

            vm.setSchedule(NoneTimes)
            assertTrue(vm.state.value.canSave)
        }

    @Test
    fun `an unsavable form writes nothing`() =
        withUi(NOW) {
            val vm = vm(ReminderKind.Task)

            vm.save().join()

            assertTrue(saved().isEmpty())
        }

    @Test
    fun `a medication is saved with its dosage and nothing from the task form`() =
        withUi(NOW) {
            val vm = vm(ReminderKind.Medication)
            vm.setName(" Metformin ")
            vm.setDosage(" 500mg ")
            vm.setNotes("ignored: a medication has no notes box")

            vm.save().join()

            val row = saved().single()
            assertEquals(ReminderKind.Medication, row.kind)
            assertEquals("Metformin", row.name)
            assertEquals("500mg", row.dosage)
            assertNull(row.instructions)
            assertEquals(dailyTimes(listOf("09:00")), row.schedule)
            assertTrue(vm.state.value.saved)
            assertEquals("Medication added" to ToastKind.Success, container.toaster.current.value?.let { it.message to it.kind })
        }

    @Test
    fun `a task is saved with its notes and no dosage`() =
        withUi(NOW) {
            val vm = vm(ReminderKind.Task)
            vm.setName("Call the pharmacy")
            vm.setNotes(" ask about the repeat ")
            vm.setDosage("ignored: a task has no dosage")

            vm.save().join()

            val row = saved().single()
            assertEquals(ReminderKind.Task, row.kind)
            assertEquals("ask about the repeat", row.instructions)
            assertNull(row.dosage)
            assertEquals("Task added", container.toaster.current.value?.message)
        }

    @Test
    fun `a blank optional field is absent, not stored as empty text`() =
        withUi(NOW) {
            val med = vm(ReminderKind.Medication).also { it.setName("A"); it.setDosage("   ") }
            val task = vm(ReminderKind.Task).also { it.setName("B"); it.setNotes("") }

            med.save().join()
            task.save().join()

            assertTrue(saved().all { it.dosage == null && it.instructions == null })
        }

    @Test
    fun `a saved reminder is armed straight away`() =
        withUi(NOW) {
            val vm = vm(ReminderKind.Medication)
            vm.setName("Metformin")
            vm.setSchedule(dailyTimes(listOf("13:00")))

            vm.save().join()

            val alarms =
                org.robolectric.Shadows.shadowOf(
                    androidx.test.core.app.ApplicationProvider.getApplicationContext<android.app.Application>()
                        .getSystemService(android.app.AlarmManager::class.java),
                ).scheduledAlarms
            assertTrue(alarms.any { it.triggerAtTime == NOW + 3_600_000 })
        }

    @Test
    fun `a second tap cannot write a second row`() =
        withUi(NOW) {
            val vm = vm(ReminderKind.Task)
            vm.setName("Once")

            vm.save().join()
            vm.save().join()

            assertEquals(1, saved().size)
        }

    @Test
    fun `a failed save keeps the form and can be tried again`() =
        withUi(NOW) {
            val vm = vm(ReminderKind.Task)
            vm.setName("Call")
            breakStore()

            vm.save().join()

            val state = vm.state.value
            assertNotNull(state.error)
            assertFalse(state.saved)
            assertTrue(state.canSave)
            assertEquals("Couldn't save — will retry on next sync", container.toaster.current.value?.message)
            assertEquals(ToastKind.Error, container.toaster.current.value?.kind)
        }

    @Test
    fun `initial name, notes, and moment seed a task form, while medications ignore task-only seeds`() =
        withUi(NOW) {
            val targetAt = NOW + 86_400_000L
            val task =
                NewReminderViewModel(
                    container,
                    ReminderKind.Task,
                    initialName = "Call mom",
                    initialNotes = "Ask about Sunday",
                    initialAt = targetAt,
                )
            assertEquals("Call mom", task.state.value.name)
            assertEquals("Ask about Sunday", task.state.value.notes)
            assertEquals(OnceTimes(targetAt), task.state.value.schedule)
            assertTrue(task.state.value.canSave)

            val med =
                NewReminderViewModel(
                    container,
                    ReminderKind.Medication,
                    initialName = "Metformin",
                    initialNotes = "ignored",
                    initialAt = targetAt,
                )
            assertEquals("Metformin", med.state.value.name)
            assertEquals("", med.state.value.notes)
            assertIs<DailyTimes>(med.state.value.schedule)
        }

    @Test
    fun `defaults to activeProfileId and allows overriding target profile`() =
        withUi(NOW) {
            container.profiles.create(USER, "Mom", id = "mom")
            container.settings.setActiveProfileId("mom")

            val vm = vm(ReminderKind.Medication)
            assertEquals("mom", vm.state.value.profileId)
            assertEquals(listOf("self", "mom"), vm.state.value.profiles.map { it.id })

            vm.setName("Lisinopril")
            vm.save().join()
            assertEquals("mom", saved().single().profileId)

            val selfVm = vm(ReminderKind.Task)
            selfVm.setProfileId("self")
            selfVm.setName("Order refills")
            selfVm.save().join()
            assertEquals("self", saved().single { it.name == "Order refills" }.profileId)
        }

    @Test
    fun `validates and saves TimezonePolicy FixedZone vs FollowLocalClock`() =
        withUi(NOW) {
            val vm = vm(ReminderKind.Medication)
            vm.setName("Thyroid")
            assertEquals(TimezonePolicy.FollowLocalClock, vm.state.value.timezonePolicy)
            assertTrue(vm.state.value.canSave)

            vm.setUseFixedTimezone(true)
            vm.setFixedZoneId("Not/A_Zone")
            assertFalse(vm.state.value.timezoneValid)
            assertFalse(vm.state.value.canSave)

            vm.setFixedZoneId("America/New_York")
            assertTrue(vm.state.value.timezoneValid)
            assertTrue(vm.state.value.canSave)
            vm.save().join()

            val created = saved().single()
            assertEquals(TimezonePolicy.FixedZone("America/New_York"), created.timezonePolicy)

            val editVm = com.taskrx.mobile.ui.reminders.EditReminderViewModel(container)
            editVm.load(created.id).join()
            val editing = assertIs<com.taskrx.mobile.ui.reminders.EditState.Editing>(editVm.state.value)
            assertTrue(editing.useFixedTimezone)
            assertEquals("America/New_York", editing.fixedZoneId)

            editVm.setFixedZoneId("Europe/London")
            editVm.save().join()
            assertEquals(TimezonePolicy.FixedZone("Europe/London"), container.reminders.get(created.id)?.timezonePolicy)
        }
}

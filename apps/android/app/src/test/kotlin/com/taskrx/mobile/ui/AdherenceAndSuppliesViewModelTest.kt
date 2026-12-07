package com.taskrx.mobile.ui

import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.PhaseRule
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.noneTimes
import com.taskrx.core.domain.phasedTimes
import com.taskrx.core.refill.RefillProjection
import com.taskrx.mobile.DAY
import com.taskrx.mobile.USER
import com.taskrx.mobile.data.InstanceFilter
import com.taskrx.mobile.ui.adherence.AdherenceViewModel
import com.taskrx.mobile.ui.components.ToastKind
import com.taskrx.mobile.ui.supplies.SuppliesViewModel
import com.taskrx.mobile.ui.supplies.SupplyDraft
import com.taskrx.mobile.ui.supplies.SupplyEditMode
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

/** 08:00, an hour before the day's first dose. Test JVMs run at UTC, as :core's suite does. */
private val NOW = Instant.parse("2026-08-13T12:00:00Z").toEpochMilli()

@RunWith(RobolectricTestRunner::class)
class AdherenceViewModelTest {
    @Test
    fun `the figure counts the doses nobody answered, because the sweep ran first`() =
        withUi(NOW) {
            // Due at 09:00 on each of the last three days and answered on none of them.
            reminder("med", schedule = dailyTimes(listOf("09:00")), createdAt = NOW - 3 * DAY)
            val vm = AdherenceViewModel(container)

            vm.refresh().join()

            val stats = vm.state.value.reading!!.stats
            assertEquals(0.0, stats.percent)
            assertTrue(stats.missed > 0)
            assertFalse(vm.state.value.loading)
            assertNull(vm.state.value.error)
        }

    @Test
    fun `with nothing due there is no reading to be afraid of`() =
        withUi(NOW) {
            reminder("task", ReminderKind.Task, noneTimes())
            val vm = AdherenceViewModel(container)

            vm.refresh().join()

            assertEquals(0, vm.state.value.reading!!.stats.total)
        }

    @Test
    fun `a read that fails is shown, and the figure from before it is not kept`() =
        withUi(NOW) {
            reminder("med", schedule = dailyTimes(listOf("09:00")), createdAt = NOW - 3 * DAY)
            val vm = AdherenceViewModel(container)
            vm.refresh().join()
            assertNotNull(vm.state.value.reading)
            breakStore()

            vm.refresh(pulled = true).join()

            assertNotNull(vm.state.value.error)
            assertNull(vm.state.value.reading)
            assertFalse(vm.state.value.refreshing)
        }
}

@RunWith(RobolectricTestRunner::class)
class SuppliesViewModelTest {
    private val sevenAm = Instant.parse("2026-08-13T08:00:00Z").toEpochMilli()

    private suspend fun com.taskrx.mobile.Fixture.medication(pills: Double?, perDose: Double? = 1.0) =
        reminder("med", schedule = dailyTimes(listOf("09:00")), name = "Atorvastatin") {
            it.copy(pillsRemaining = pills, pillsPerDose = perDose, refillReminderDays = 7)
        }

    @Test
    fun `opening the screen raises the Refill Reminder and says it did`() =
        withUi(sevenAm) {
            medication(3.0)
            val vm = SuppliesViewModel(container)

            vm.refresh().join()

            val state = vm.state.value
            assertEquals(listOf("Refill Atorvastatin"), state.raised)
            assertEquals(listOf("Refill Atorvastatin"), container.reminders.list(USER, ReminderKind.Task).map { it.name })
            assertEquals(listOf("Atorvastatin"), state.rows.map { it.medication.name })
            assertFalse(state.loading)
        }

    @Test
    fun `a second look raises nothing and says nothing`() =
        withUi(sevenAm) {
            medication(3.0)
            val vm = SuppliesViewModel(container)
            vm.refresh().join()

            vm.refresh().join()

            assertEquals(emptyList(), vm.state.value.raised)
            assertEquals(1, container.reminders.list(USER, ReminderKind.Task).size)
        }

    @Test
    fun `an unrecorded supply is not projected`() =
        withUi(sevenAm) {
            medication(pills = null)
            val vm = SuppliesViewModel(container)

            vm.refresh().join()

            assertIs<RefillProjection.Unprojectable>(vm.state.value.rows.single().projection)
            assertEquals(emptyList(), vm.state.value.raised)
        }

    @Test
    fun `collecting a refill re-projects and withdraws the warning, saying so`() =
        withUi(sevenAm) {
            medication(3.0)
            val vm = SuppliesViewModel(container)
            vm.refresh().join()
            vm.edit("med")
            assertEquals("med", vm.state.value.editingId)

            vm.saveSupply("med", SupplyDraft(30.0, 1.0, 7)).join()

            val state = vm.state.value
            assertNull(state.editingId)
            assertEquals(listOf("Refill Atorvastatin"), state.retired)
            assertEquals(emptyList(), container.reminders.list(USER, ReminderKind.Task))
            assertEquals(30.0, container.reminders.get("med")!!.pillsRemaining)
        }

    @Test
    fun `collecting a refill adds received amount to current supply, emits only SupplySet, retires warning and toasts`() =
        withUi(sevenAm) {
            medication(3.0)
            val vm = SuppliesViewModel(container)
            vm.refresh().join()
            vm.edit("med")
            val beforeRefill = pendingEventCount()

            vm.collectRefill("med", 30.0).join()

            val state = vm.state.value
            assertNull(state.editingId)
            assertEquals(listOf("Refill Atorvastatin"), state.retired)
            assertEquals(emptyList(), container.reminders.list(USER, ReminderKind.Task))
            val updated = container.reminders.get("med")!!
            assertEquals(33.0, updated.pillsRemaining)
            assertEquals(1.0, updated.pillsPerDose)
            assertEquals(7, updated.refillReminderDays)
            assertEquals("Added 30 — 33 remaining", container.toaster.current.value?.message)
            // SupplySet for the refill + ReminderFieldUpdated retiring the Backlog warning.
            assertEquals(beforeRefill + 2, pendingEventCount())
        }

    @Test
    fun `collecting a refill without a standing warning emits only one SupplySet event`() =
        withUi(sevenAm) {
            medication(30.0)
            val vm = SuppliesViewModel(container)
            vm.refresh().join()
            val beforeRefill = pendingEventCount()

            vm.collectRefill("med", 30.0).join()

            assertEquals(beforeRefill + 1, pendingEventCount())
            assertEquals(60.0, container.reminders.get("med")!!.pillsRemaining)
        }

    @Test
    fun `collecting a refill starts from zero when supply was not recorded`() =
        withUi(sevenAm) {
            medication(pills = null, perDose = 1.0)
            val vm = SuppliesViewModel(container)
            vm.refresh().join()

            vm.collectRefill("med", 30.0).join()

            assertEquals(30.0, container.reminders.get("med")!!.pillsRemaining)
            assertEquals("Added 30 — 30 remaining", container.toaster.current.value?.message)
        }

    @Test
    fun `collecting a refill adds onto the freshest stored count after a dose is recorded`() =
        withUi(sevenAm) {
            val med = medication(30.0)
            val vm = recordingVm()
            vm.refresh().join()
            vm.edit("med")
            vm.recordDose(med, 7, 30).join()

            vm.collectRefill("med", 30.0).join()

            assertEquals(59.0, container.reminders.get("med")!!.pillsRemaining)
        }

    @Test
    fun `collecting a zero or negative refill shows an error toast and writes nothing`() =
        withUi(sevenAm) {
            medication(30.0)
            val vm = SuppliesViewModel(container)
            vm.refresh().join()
            val initialPending = pendingEventCount()

            vm.collectRefill("med", 0.0).join()
            assertEquals(ToastKind.Error, container.toaster.current.value?.kind)
            assertEquals("Enter an amount greater than 0", container.toaster.current.value?.message)

            vm.collectRefill("med", -5.0).join()
            assertEquals(ToastKind.Error, container.toaster.current.value?.kind)
            assertEquals(initialPending, pendingEventCount())
            assertEquals(30.0, container.reminders.get("med")!!.pillsRemaining)
        }

    @Test
    fun `a refill that cannot be saved is a toast and the screen stays up`() =
        withUi(sevenAm) {
            medication(30.0)
            val vm = SuppliesViewModel(container)
            vm.refresh().join()
            breakStore()

            vm.collectRefill("med", 30.0).join()

            assertEquals(ToastKind.Error, container.toaster.current.value?.kind)
            assertNull(vm.state.value.error)
            assertEquals(1, vm.state.value.rows.size)
        }

    @Test
    fun `edit mode defaults to Refill and can be opened on or switched to Details`() =
        withUi(sevenAm) {
            medication(30.0)
            val vm = SuppliesViewModel(container)
            vm.refresh().join()

            vm.edit("med")
            assertEquals(SupplyEditMode.Refill, vm.state.value.editMode)

            vm.setEditMode(SupplyEditMode.Details)
            assertEquals(SupplyEditMode.Details, vm.state.value.editMode)

            vm.edit("med", SupplyEditMode.Details)
            assertEquals(SupplyEditMode.Details, vm.state.value.editMode)
        }

    @Test
    fun `clearing a box clears the stored value`() =
        withUi(sevenAm) {
            medication(30.0)
            val vm = SuppliesViewModel(container)
            vm.refresh().join()

            vm.saveSupply("med", SupplyDraft(null, null, null)).join()

            val row = container.reminders.get("med")!!
            assertNull(row.pillsRemaining)
            assertNull(row.pillsPerDose)
            assertNull(row.refillReminderDays)
        }

    @Test
    fun `saving with the count left as it stood does not send the count, as doses are the server's`() =
        withUi(sevenAm) {
            medication(30.0)
            val vm = SuppliesViewModel(container)
            vm.refresh().join()

            val initialPending = pendingEventCount()
            vm.saveSupply("med", SupplyDraft(30.0, 1.0, 14)).join()
            // Only ReminderFieldUpdated, no SupplySet event when count was untouched.
            assertEquals(initialPending + 1, pendingEventCount())

            vm.saveSupply("med", SupplyDraft(60.0, 1.0, 14)).join()
            // ReminderFieldUpdated + SupplySet when explicitly changed.
            assertEquals(initialPending + 3, pendingEventCount())
            assertEquals(60.0, container.reminders.get("med")!!.pillsRemaining)
        }

    @Test
    fun `cancelling the editor changes nothing`() =
        withUi(sevenAm) {
            medication(30.0)
            val vm = SuppliesViewModel(container)
            vm.refresh().join()
            vm.edit("med")

            vm.cancelEdit()

            assertNull(vm.state.value.editingId)
            assertEquals(30.0, container.reminders.get("med")!!.pillsRemaining)
        }

    @Test
    fun `a supply that cannot be saved is a toast, and the screen stays up`() =
        withUi(sevenAm) {
            medication(30.0)
            val vm = SuppliesViewModel(container)
            vm.refresh().join()
            breakStore()

            vm.saveSupply("med", SupplyDraft(5.0, 1.0, 7)).join()

            assertEquals(ToastKind.Error, container.toaster.current.value?.kind)
            assertNull(vm.state.value.error)
            assertEquals(1, vm.state.value.rows.size)
        }

    private fun com.taskrx.mobile.Fixture.recordingVm(logged: MutableList<String> = mutableListOf()) =
        SuppliesViewModel(container, zone = { java.time.ZoneOffset.UTC }, log = { what, _ -> logged += what })

    @Test
    fun `recording a dose writes it at that time, uses up the pills and shows the new count`() =
        withUi(sevenAm) {
            val med = medication(30.0)
            val vm = recordingVm()
            vm.refresh().join()

            vm.recordDose(med, 7, 30).join()

            val row = container.instances.list(InstanceFilter(USER)).single()
            assertEquals(InstanceStatus.Completed, row.status)
            assertEquals(sevenAm - 30 * 60_000, row.scheduledTime)
            assertEquals(row.scheduledTime, row.completedAt)
            assertEquals(1.0, row.unitsConsumed)
            assertEquals(29.0, vm.state.value.rows.single().medication.pillsRemaining)
            assertEquals("Recorded as taken", container.toaster.current.value?.message)
        }

    @Test
    fun `recording a fractional dose records pillsPerDose onto unitsConsumed and draws supply cleanly`() =
        withUi(sevenAm) {
            val med = medication(0.3, perDose = 0.1)
            val vm = recordingVm()
            vm.refresh().join()

            vm.recordDose(med, 7, 30).join()
            vm.recordDose(med, 7, 31).join()
            vm.recordDose(med, 7, 32).join()

            val rows = container.instances.list(InstanceFilter(USER))
            assertEquals(3, rows.size)
            assertTrue(rows.all { it.unitsConsumed == 0.1 })
            assertEquals(0.0, vm.state.value.rows.single().medication.pillsRemaining)
        }

    @Test
    fun `a time that has not happened yet is refused and nothing is written`() =
        withUi(sevenAm) {
            val med = medication(30.0)
            val vm = recordingVm()

            vm.recordDose(med, 9, 0).join()

            assertEquals(emptyList(), container.instances.list(InstanceFilter(USER)))
            assertEquals("That time hasn't happened yet", container.toaster.current.value?.message)
            assertEquals(30.0, container.reminders.get("med")!!.pillsRemaining)
        }

    @Test
    fun `the same minute twice is refused, so the pills are not used up twice`() =
        withUi(sevenAm) {
            val med = medication(30.0)
            val vm = recordingVm()
            vm.recordDose(med, 7, 30).join()

            vm.recordDose(med, 7, 30).join()

            assertEquals(1, container.instances.list(InstanceFilter(USER)).size)
            assertEquals("Already recorded at that time", container.toaster.current.value?.message)
            assertEquals(29.0, container.reminders.get("med")!!.pillsRemaining)
        }

    @Test
    fun `recording the dose that is in the shade clears it`() =
        withUi(sevenAm) {
            val med = medication(30.0)
            val context = androidx.test.core.app.ApplicationProvider.getApplicationContext<android.app.Application>()
            val manager = context.getSystemService(android.app.NotificationManager::class.java)
            val at = sevenAm - 2 * 60 * 60_000
            com.taskrx.mobile.notifications.NotificationPoster.post(
                context,
                com.taskrx.core.notifications.medicationSpec(com.taskrx.core.schedule.ScheduledOccurrence("occ", med.id, med.name, med.dosage, at)),
            )
            assertEquals(1, manager.activeNotifications.size)

            recordingVm().recordDose(med, 6, 0).join()

            assertEquals(0, manager.activeNotifications.size)
        }

    @Test
    fun `a dose that cannot be written is a toast and a log line, and the screen stays up`() =
        withUi(sevenAm) {
            val med = medication(30.0)
            val logged = mutableListOf<String>()
            val vm = recordingVm(logged)
            vm.refresh().join()
            breakStore()

            vm.recordDose(med, 7, 30).join()

            assertEquals(listOf("recording a dose failed"), logged)
            assertEquals(ToastKind.Error, container.toaster.current.value?.kind)
            assertNull(vm.state.value.error)
        }

    @Test
    fun `a read that fails is shown`() =
        withUi(sevenAm) {
            val vm = SuppliesViewModel(container)
            breakStore()

            vm.refresh(pulled = true).join()

            assertNotNull(vm.state.value.error)
            assertFalse(vm.state.value.refreshing)
            assertFalse(vm.state.value.loading)
        }

    @Test
    fun `packing calculator projects doses across preset and custom day windows`() =
        withUi(sevenAm) {
            reminder("daily", name = "Atorvastatin", schedule = dailyTimes(listOf("09:00"))) {
                it.copy(pillsRemaining = 10.0, pillsPerDose = 1.0)
            }
            reminder(
                "taper",
                name = "Prednisone",
                schedule = phasedTimes("2026-08-13", listOf(PhaseRule(3, listOf("08:00"), 2.0))),
            ) { it.copy(pillsRemaining = null, pillsPerDose = 1.0) }

            val vm = SuppliesViewModel(container)
            vm.refresh().join()
            assertFalse(vm.state.value.packingOpen)
            assertEquals(7, vm.state.value.packingDays)
            assertTrue(vm.state.value.packingNeeds.isEmpty())

            vm.togglePacking()
            assertTrue(vm.state.value.packingOpen)
            assertEquals(2, vm.state.value.packingNeeds.size)

            val daily7 = vm.state.value.packingNeeds.single { it.reminderId == "daily" }
            assertEquals(7L, daily7.occurrenceCount)
            assertEquals(7.0, daily7.unitsNeeded)
            assertEquals(0.0, daily7.shortfallUnits)

            val taper7 = vm.state.value.packingNeeds.single { it.reminderId == "taper" }
            assertEquals(3L, taper7.occurrenceCount)
            assertEquals(6.0, taper7.unitsNeeded)
            assertNull(taper7.shortfallUnits)

            vm.setPackingDays("14")
            assertEquals(14, vm.state.value.packingDays)
            val daily14 = vm.state.value.packingNeeds.single { it.reminderId == "daily" }
            assertEquals(14L, daily14.occurrenceCount)
            assertEquals(14.0, daily14.unitsNeeded)
            assertEquals(4.0, daily14.shortfallUnits)

            for (bad in listOf("", "0", "-3", "3651", "abc")) {
                vm.setPackingDays(bad)
                assertNull(vm.state.value.packingDays)
                assertTrue(vm.state.value.packingNeeds.isEmpty())
            }

            vm.setPackingDays("30")
            assertEquals(30, vm.state.value.packingDays)
            assertEquals(30.0, vm.state.value.packingNeeds.single { it.reminderId == "daily" }.unitsNeeded)

            // Refresh recomputes packingNeeds against newly collected refills.
            vm.collectRefill("daily", 30.0).join()
            assertEquals(0.0, vm.state.value.packingNeeds.single { it.reminderId == "daily" }.shortfallUnits)
        }

    @Test
    fun `recording a dose from supplies supports custom unitsConsumed and rejects non-positive amounts`() =
        withUi(sevenAm) {
            val med = medication(10.0, perDose = 1.0)
            val vm = recordingVm()
            vm.refresh().join()

            vm.recordDose(med, 7, 30, unitsConsumed = 0.0).join()
            assertEquals("Enter a dose greater than 0", container.toaster.current.value?.message)
            assertEquals(10.0, container.reminders.get("med")!!.pillsRemaining)

            vm.recordDose(med, 7, 30, unitsConsumed = 2.5).join()
            val row = container.instances.list(InstanceFilter(USER)).single()
            assertEquals(2.5, row.unitsConsumed)
            assertEquals(7.5, container.reminders.get("med")!!.pillsRemaining)
        }
}

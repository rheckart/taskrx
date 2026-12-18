package com.taskrx.mobile.batch

import android.app.AlarmManager
import android.app.Application
import android.app.NotificationManager
import androidx.test.core.app.ApplicationProvider
import com.taskrx.core.batch.BatchAction
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.PhaseRule
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.cycleTimes
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.phasedTimes
import com.taskrx.core.notifications.NotificationSpec
import com.taskrx.core.notifications.Tier
import com.taskrx.core.notifications.isNagForOccurrence
import com.taskrx.core.notifications.nagSpec
import com.taskrx.mobile.DAY
import com.taskrx.mobile.Fixture
import com.taskrx.mobile.HOUR
import com.taskrx.mobile.USER
import com.taskrx.mobile.data.Change
import com.taskrx.mobile.data.InstanceFilter
import com.taskrx.mobile.data.UpdateReminderPatch
import com.taskrx.mobile.notifications.NotificationPoster
import com.taskrx.mobile.ui.withUi
import java.time.Instant
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf

private val MIDNIGHT = Instant.parse("2026-08-06T00:00:00Z").toEpochMilli()
private val NINE = MIDNIGHT + 9 * HOUR

@RunWith(RobolectricTestRunner::class)
class BatchAnswersTest {
    private suspend fun Fixture.threeDoses(): List<String> {
        for (id in listOf("a", "b", "c")) reminder(id, schedule = dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY)
        return listOf("a", "b", "c")
    }

    private suspend fun Fixture.instances() = container.instances.list(InstanceFilter(USER))

    @Test
    fun `take all completes every dose at the moment, with one timestamp`() =
        withUi(NINE + 5 * 60_000) {
            val ids = threeDoses()

            val result = container.batch.answer(BatchAction.Take, NINE, ids)

            assertEquals(3 to 0, result.changed to result.failed)
            val rows = instances()
            assertEquals(rows.map { it.id }.toSet(), result.changedIds.toSet())
            assertEquals(3, rows.size)
            assertEquals(setOf(InstanceStatus.Completed), rows.map { it.status }.toSet())
            assertEquals(setOf(now), rows.map { it.completedAt }.toSet())
        }

    @Test
    fun `skip all skips every dose`() =
        withUi(NINE + 5 * 60_000) {
            val ids = threeDoses()

            container.batch.answer(BatchAction.Skip, NINE, ids)

            assertEquals(setOf(InstanceStatus.Skipped), instances().map { it.status }.toSet())
        }

    @Test
    fun `snooze all defers every dose to one instant and arms each`() =
        withUi(NINE + 5 * 60_000) {
            val ids = threeDoses()

            container.batch.answer(BatchAction.Snooze, NINE, ids)

            val rows = instances()
            assertEquals(setOf(InstanceStatus.Snoozed), rows.map { it.status }.toSet())
            assertEquals(setOf(now + 15 * 60_000), rows.map { it.snoozedUntil }.toSet())
            assertEquals(ids.toSet(), container.notifications.snoozes.all().map { it.reminderId }.toSet())
        }

    @Test
    fun `snooze all follows the length chosen in Settings, read when it is pressed`() =
        withUi(NINE + 5 * 60_000) {
            val ids = threeDoses()
            container.settings.setSnoozeMinutes(30)

            container.batch.answer(BatchAction.Snooze, NINE, ids)

            assertEquals(setOf(now + 30 * 60_000), instances().map { it.snoozedUntil }.toSet())
        }

    @Test
    fun `a dose already answered is left alone, not answered twice`() =
        withUi(NINE + 5 * 60_000) {
            val ids = threeDoses()
            val already = container.instances.create(com.taskrx.mobile.data.CreateReminderInstanceInput(USER, "a", com.taskrx.core.domain.ReminderKind.Medication, NINE))
            container.instances.markCompleted(already.id, NINE + 60_000)

            val result = container.batch.answer(BatchAction.Take, NINE, ids)

            assertEquals(2 to 0, result.changed to result.failed)
            val forA = instances().filter { it.reminderId == "a" }
            assertEquals(1, forA.size)
            assertEquals(NINE + 60_000, forA.single().completedAt)
        }

    @Test
    fun `a skipped dose is not taken by a later take all`() =
        withUi(NINE + 5 * 60_000) {
            val ids = threeDoses()
            container.batch.answer(BatchAction.Skip, NINE, listOf("a"))

            container.batch.answer(BatchAction.Take, NINE, ids)

            assertEquals(InstanceStatus.Skipped, instances().single { it.reminderId == "a" }.status)
            assertEquals(3, instances().size)
        }

    @Test
    fun `a snoozed dose is answered in place, not given a second row`() =
        withUi(NINE + 5 * 60_000) {
            val ids = threeDoses()
            container.batch.answer(BatchAction.Snooze, NINE, ids)

            container.batch.answer(BatchAction.Take, NINE, ids)

            val rows = instances()
            assertEquals(3, rows.size)
            assertEquals(setOf(InstanceStatus.Completed), rows.map { it.status }.toSet())
        }

    @Test
    fun `a reminder deleted since is skipped and the rest are answered`() =
        withUi(NINE + 5 * 60_000) {
            threeDoses()

            val result = container.batch.answer(BatchAction.Take, NINE, listOf("a", "gone", "b"))

            assertEquals(2 to 0, result.changed to result.failed)
            assertNull(instances().firstOrNull { it.reminderId == "gone" })
        }

    @Test
    fun `the same reminder listed twice is answered once`() =
        withUi(NINE + 5 * 60_000) {
            threeDoses()

            // Snooze is the Action a repeat would not be caught by: a snoozed dose is still answerable.
            val result = container.batch.answer(BatchAction.Snooze, NINE, listOf("a", "a"))

            assertEquals(1, result.changed)
            assertEquals(1, instances().size)
        }

    @Test
    fun `the schedule is re-read once for the batch and the shade is cleared`() =
        withUi(NINE + 5 * 60_000) {
            val ids = threeDoses()
            var reschedules = 0
            val dismissed = mutableListOf<Pair<Long, List<String>>>()
            val batch = batch(reschedule = { reschedules++ }, dismiss = { t, r -> dismissed += t to r })

            batch.answer(BatchAction.Take, NINE, ids)

            assertEquals(1, reschedules)
            assertEquals(listOf(NINE to ids), dismissed)
        }

    @Test
    fun `when the writes fail it says so and leaves the shade alone`() =
        withUi(NINE + 5 * 60_000) {
            val ids = threeDoses()
            var dismissed = false
            val logged = mutableListOf<String>()
            val batch = batch(dismiss = { _, _ -> dismissed = true }, log = { what, _ -> logged += what })
            breakStore()

            val result = batch.answer(BatchAction.Take, NINE, ids)

            assertEquals(0 to 3, result.changed to result.failed)
            assertEquals(3, logged.size)
            assertTrue(!dismissed)
        }

    @Test
    fun `a snooze that cannot be armed does not undo the answer`() =
        withUi(NINE + 5 * 60_000) {
            val ids = threeDoses()
            val logged = mutableListOf<String>()
            val batch = batch(arm = { _, _, _ -> error("no alarm") }, log = { what, _ -> logged += what })

            val result = batch.answer(BatchAction.Snooze, NINE, ids)

            assertEquals(3 to 0, result.changed to result.failed)
            assertEquals(3, logged.size)
            assertEquals(setOf(InstanceStatus.Snoozed), instances().map { it.status }.toSet())
        }

    @Test
    fun `a reschedule that fails does not read as a failed answer`() =
        withUi(NINE + 5 * 60_000) {
            val ids = threeDoses()
            val logged = mutableListOf<String>()
            val batch = batch(reschedule = { error("boom") }, log = { what, _ -> logged += what })

            val result = batch.answer(BatchAction.Take, NINE, ids)

            assertEquals(3 to 0, result.changed to result.failed)
            assertEquals(listOf("reschedule after a batch failed"), logged)
        }

    @Test
    fun `take all records each medication's pillsPerDose onto unitsConsumed and freezes past supply deductions`() =
        withUi(NINE + 5 * 60_000) {
            reminder("m1", ReminderKind.Medication, dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY) {
                it.copy(pillsRemaining = 10.0, pillsPerDose = 2.5)
            }
            reminder("m2", ReminderKind.Medication, dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY) {
                it.copy(pillsRemaining = 10.0, pillsPerDose = 0.0)
            }
            reminder("t1", ReminderKind.Task, dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY)

            val result = container.batch.answer(BatchAction.Take, NINE, listOf("m1", "m2", "t1"))

            assertEquals(3 to 0, result.changed to result.failed)
            val rows = instances().associateBy { it.reminderId }
            assertEquals(2.5, rows.getValue("m1").unitsConsumed)
            assertNull(rows.getValue("m2").unitsConsumed)
            assertNull(rows.getValue("t1").unitsConsumed)
            assertEquals(7.5, container.reminders.get("m1")!!.pillsRemaining)
            assertEquals(9.0, container.reminders.get("m2")!!.pillsRemaining)

            // Updating m1's pillsPerDose afterwards does not alter the already-frozen 2.5 deduction.
            container.reminders.update("m1", UpdateReminderPatch(pillsPerDose = Change.To(1.0)))
            assertEquals(7.5, container.reminders.get("m1")!!.pillsRemaining)
        }

    @Test
    fun `take all resolves step-specific doseUnits for phased and cycle regimens and falls back to pillsPerDose`() =
        withUi(NINE + 5 * 60_000) {
            reminder(
                "taper",
                ReminderKind.Medication,
                phasedTimes(
                    "2026-08-05",
                    listOf(
                        PhaseRule(3, listOf("09:00"), 2.5),
                        PhaseRule(3, listOf("09:00"), null),
                    ),
                ),
                createdAt = MIDNIGHT - 10 * DAY,
            ) { it.copy(pillsRemaining = 20.0, pillsPerDose = 1.0) }
            reminder(
                "cyc",
                ReminderKind.Medication,
                cycleTimes("2026-08-05", activeDays = 4, offDays = 2, times = listOf("09:00"), doseUnits = 1.5),
                createdAt = MIDNIGHT - 10 * DAY,
            ) { it.copy(pillsRemaining = 10.0, pillsPerDose = 3.0) }
            reminder(
                "fallback",
                ReminderKind.Medication,
                phasedTimes("2026-08-05", listOf(PhaseRule(5, listOf("09:00"), null))),
                createdAt = MIDNIGHT - 10 * DAY,
            ) { it.copy(pillsRemaining = 10.0, pillsPerDose = 2.0) }

            val result = container.batch.answer(BatchAction.Take, NINE, listOf("taper", "cyc", "fallback"))

            assertEquals(3 to 0, result.changed to result.failed)
            val rows = instances().associateBy { it.reminderId }
            assertEquals(2.5, rows.getValue("taper").unitsConsumed)
            assertEquals(1.5, rows.getValue("cyc").unitsConsumed)
            assertEquals(2.0, rows.getValue("fallback").unitsConsumed)
            assertEquals(17.5, container.reminders.get("taper")!!.pillsRemaining)
            assertEquals(8.5, container.reminders.get("cyc")!!.pillsRemaining)
            assertEquals(8.0, container.reminders.get("fallback")!!.pillsRemaining)
        }

    @Test
    fun `answering via Take, Skip, or Snooze cancels armed nag alarms and dismisses replaced nag card`() =
        withUi(NINE + 2 * 60_000) {
            val app = ApplicationProvider.getApplicationContext<Application>()
            val manager = app.getSystemService(NotificationManager::class.java)
            val alarmShadow = shadowOf(app.getSystemService(AlarmManager::class.java))
            fun alarmIds() = alarmShadow.scheduledAlarms.map { shadowOf(it.operation!!).savedIntent.data!!.lastPathSegment!! }

            for (id in listOf("a", "b", "c")) {
                reminder(id, ReminderKind.Medication, dailyTimes(listOf("09:00")), createdAt = MIDNIGHT - 10 * DAY)
            }
            container.notifications.scheduler.rescheduleAll(USER)
            for (id in listOf("a", "b", "c")) {
                assertEquals(3, alarmIds().count { isNagForOccurrence(it, id, NINE) }, "3 nags armed for $id")
                val base = NotificationSpec("$id-$NINE", Tier.Medication, NINE, "Reminder $id", "Time to take", id, NINE)
                NotificationPoster.post(app, base)
                NotificationPoster.post(app, nagSpec(base, NINE + 5 * 60_000, index = 1, total = 3))
            }

            container.batch.answer(BatchAction.Take, NINE, listOf("a"))
            assertTrue(alarmIds().none { isNagForOccurrence(it, "a", NINE) })
            assertTrue(manager.activeNotifications.none { it.tag == "a-$NINE" })
            assertEquals(listOf("batch-$NINE"), manager.activeNotifications.map { it.tag })
            assertEquals(3, alarmIds().count { isNagForOccurrence(it, "b", NINE) })

            container.batch.answer(BatchAction.Skip, NINE, listOf("b"))
            assertTrue(alarmIds().none { isNagForOccurrence(it, "b", NINE) })
            assertTrue(manager.activeNotifications.none { it.tag == "b-$NINE" })
            assertEquals(listOf("c-$NINE"), manager.activeNotifications.map { it.tag })
            assertEquals(3, alarmIds().count { isNagForOccurrence(it, "c", NINE) })

            container.batch.answer(BatchAction.Snooze, NINE, listOf("c"))
            assertTrue(alarmIds().none { isNagForOccurrence(it, "c", NINE) })
            assertTrue(manager.activeNotifications.none { it.tag == "c-$NINE" })
            assertTrue(manager.activeNotifications.isEmpty())
        }

    private fun Fixture.batch(
        arm: suspend (String, Long, Long) -> Boolean = { _, _, _ -> true },
        reschedule: suspend (String) -> Unit = {},
        dismiss: (Long, List<String>) -> Unit = { _, _ -> },
        log: (String, Throwable) -> Unit = { _, _ -> },
    ) = BatchAnswers(container.reminders, container.instances, { now }, { container.settings.snoozeMinutes.value }, { USER }, arm, reschedule, dismiss, log)
}

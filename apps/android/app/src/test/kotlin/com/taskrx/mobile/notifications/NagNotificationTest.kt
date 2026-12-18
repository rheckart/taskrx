package com.taskrx.mobile.notifications

import android.app.Application
import android.app.Notification
import android.app.NotificationManager
import android.content.Intent
import androidx.core.app.NotificationCompat
import androidx.test.core.app.ApplicationProvider
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.asNeededTimes
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.onceTimes
import com.taskrx.core.notifications.MAX_MEDICATION_TRIGGERS
import com.taskrx.core.notifications.NotificationSpec
import com.taskrx.core.notifications.Tier
import com.taskrx.core.notifications.isNagForOccurrence
import com.taskrx.core.notifications.isNagNotificationId
import com.taskrx.core.notifications.medicationNotificationId
import com.taskrx.core.notifications.nagNotificationId
import com.taskrx.core.notifications.nagSpec
import com.taskrx.core.notifications.taskNotificationId
import com.taskrx.mobile.HOUR
import com.taskrx.mobile.TaskRxApplication
import com.taskrx.mobile.USER
import com.taskrx.mobile.data.CreateReminderInput
import com.taskrx.mobile.data.CreateReminderInstanceInput
import com.taskrx.mobile.data.InstanceFilter
import com.taskrx.mobile.settings.AppSettings
import com.taskrx.mobile.sync.FireCheck
import com.taskrx.mobile.sync.FireGate
import java.time.Instant
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.runBlocking
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf

private val NOW = Instant.parse("2026-08-06T08:00:00Z").toEpochMilli()
private val NINE = Instant.parse("2026-08-06T09:00:00Z").toEpochMilli()
private const val MIN = 60_000L

@RunWith(RobolectricTestRunner::class)
class NagNotificationTest {
    @Test
    fun `arms nags alongside the 64-dose Medication Horizon without shrinking it`() =
        withNotifs(NOW) {
            nagEnabled = true
            fx.reminder("med", ReminderKind.Medication, dailyTimes(listOf("09:00", "13:00", "21:00")))

            scheduler.rescheduleAll(USER)

            val all = alarmIds()
            val baseDoses = all.filter { !isNagNotificationId(it) }
            val nags = all.filter { isNagNotificationId(it) }
            assertEquals(MAX_MEDICATION_TRIGGERS, baseDoses.size, "64-dose Medication Horizon must not shrink")
            assertEquals(MAX_MEDICATION_TRIGGERS * 3, nags.size, "each horizon dose gets +5/+15/+30 nags")

            val firstBase = medicationNotificationId("med", NINE)
            assertTrue(firstBase in baseDoses)
            assertEquals(NINE + 5 * MIN, alarm(nagNotificationId("med", NINE, 1)).alarmClockInfo?.triggerTime)
            assertEquals(NINE + 15 * MIN, alarm(nagNotificationId("med", NINE, 2)).alarmClockInfo?.triggerTime)
            assertEquals(NINE + 30 * MIN, alarm(nagNotificationId("med", NINE, 3)).alarmClockInfo?.triggerTime)

            // Idempotent on second run with unchanged state.
            resetRecordings()
            val second = scheduler.rescheduleAll(USER)
            assertTrue(second.create.isEmpty() && second.cancel.isEmpty())
            assertTrue(medication.armedIds.isEmpty() && medication.cancelledIds.isEmpty())
        }

    @Test
    fun `tasks and as-needed prompts never get nags`() =
        withNotifs(NOW) {
            nagEnabled = true
            fx.reminder("chore", ReminderKind.Task, dailyTimes(listOf("09:00", "15:00")))
            fx.reminder("prn", ReminderKind.Medication, asNeededTimes(minGapMinutes = 60))
            fx.container.instances.create(
                CreateReminderInstanceInput(USER, "prn", ReminderKind.Medication, NOW - 30 * MIN, InstanceStatus.Completed, NOW - 30 * MIN),
            )

            scheduler.rescheduleAll(USER)

            assertTrue(workIds().none { isNagNotificationId(it) })
            assertTrue(alarmIds().none { isNagNotificationId(it) }, "no nags for tasks or as-needed prompts: ${alarmIds()}")
            assertTrue(taskNotificationId("chore", NINE) in workIds())
        }

    @Test
    fun `nagEnabled false arms zero nags and cancels existing nags on toggle off`() =
        withNotifs(NOW) {
            nagEnabled = true
            fx.reminder("med", ReminderKind.Medication, onceTimes(NINE))
            scheduler.rescheduleAll(USER)
            assertEquals(4, alarmIds().size)
            assertEquals(3, alarmIds().count { isNagNotificationId(it) })

            nagEnabled = false
            resetRecordings()
            scheduler.rescheduleAll(USER)

            assertEquals(listOf(medicationNotificationId("med", NINE)), alarmIds())
            assertEquals(3, medication.cancelledIds.count { isNagNotificationId(it) })
            assertTrue(medication.armedIds.isEmpty())
        }

    @Test
    fun `already answered or snoozed occurrences get zero nags`() =
        withNotifs(NOW) {
            nagEnabled = true
            fx.reminder("taken", ReminderKind.Medication, onceTimes(NINE))
            fx.reminder("skipped", ReminderKind.Medication, onceTimes(NINE))
            fx.reminder("snoozed", ReminderKind.Medication, onceTimes(NINE))
            fx.reminder("open", ReminderKind.Medication, onceTimes(NINE))

            fx.container.instances.create(CreateReminderInstanceInput(USER, "taken", ReminderKind.Medication, NINE, InstanceStatus.Completed, NOW))
            fx.container.instances.create(CreateReminderInstanceInput(USER, "skipped", ReminderKind.Medication, NINE, InstanceStatus.Skipped))
            val snz = fx.container.instances.create(CreateReminderInstanceInput(USER, "snoozed", ReminderKind.Medication, NINE))
            fx.container.instances.markSnoozed(snz.id, NINE + 30 * MIN)
            fx.container.instances.create(CreateReminderInstanceInput(USER, "open", ReminderKind.Medication, NINE, InstanceStatus.Pending))

            scheduler.rescheduleAll(USER)

            assertTrue(alarmIds().none { isNagForOccurrence(it, "taken", NINE) })
            assertTrue(alarmIds().none { isNagForOccurrence(it, "skipped", NINE) })
            assertTrue(alarmIds().none { isNagForOccurrence(it, "snoozed", NINE) })
            assertEquals(3, alarmIds().count { isNagForOccurrence(it, "open", NINE) })
        }

    @Test
    fun `rescheduling after base dose fires keeps remaining nags with stable indices`() =
        withNotifs(NOW) {
            nagEnabled = true
            fx.reminder("med", ReminderKind.Medication, onceTimes(NINE), createdAt = NOW)
            scheduler.rescheduleAll(USER)

            // 2 minutes past scheduled time: base fired, all 3 nags still future.
            fx.now = NINE + 2 * MIN
            scheduler.rescheduleAll(USER)
            assertEquals(
                listOf(
                    nagNotificationId("med", NINE, 1),
                    nagNotificationId("med", NINE, 2),
                    nagNotificationId("med", NINE, 3),
                ),
                alarmIds().sorted(),
            )

            // 6 minutes past scheduled time: nag 1 fired, nag 2 and nag 3 stay armed without renumbering.
            fx.now = NINE + 6 * MIN
            scheduler.rescheduleAll(USER)
            assertEquals(
                listOf(
                    nagNotificationId("med", NINE, 2),
                    nagNotificationId("med", NINE, 3),
                ),
                alarmIds().sorted(),
            )
        }

    @Test
    fun `snooze and cancelForReminder drop nag alarms cleanly`() =
        withNotifs(NOW) {
            nagEnabled = true
            fx.reminder("med", ReminderKind.Medication, onceTimes(NINE))
            fx.reminder("other", ReminderKind.Medication, onceTimes(NINE))
            scheduler.rescheduleAll(USER)
            assertEquals(3, alarmIds().count { isNagForOccurrence(it, "med", NINE) })
            assertEquals(3, alarmIds().count { isNagForOccurrence(it, "other", NINE) })

            assertTrue(scheduler.snooze("med", NINE, NINE + 20 * MIN))
            assertTrue(alarmIds().none { isNagForOccurrence(it, "med", NINE) }, "snooze must cancel med nags")
            assertEquals(3, alarmIds().count { isNagForOccurrence(it, "other", NINE) }, "other nags remain")

            scheduler.cancelForReminder("other")
            assertTrue(alarmIds().none { isNagForOccurrence(it, "other", NINE) }, "cancelForReminder drops other nags")
        }

    @Test
    fun `firing base dose and three nags replaces same shade tag, never stacks, never batches solo dose, and never mutates status`() {
        val app = ApplicationProvider.getApplicationContext<Application>()
        val container = (app as TaskRxApplication).container
        val manager = app.getSystemService(NotificationManager::class.java)
        container.notifications.currentUser.set(USER)
        runBlocking {
            container.reminders.create(
                CreateReminderInput(
                    id = "med",
                    userId = USER,
                    kind = ReminderKind.Medication,
                    name = "Metformin",
                    dosage = "500mg",
                    schedule = onceTimes(NINE),
                ),
            )
        }

        val base =
            NotificationSpec(
                id = medicationNotificationId("med", NINE),
                tier = Tier.Medication,
                fireAt = NINE,
                title = "Metformin",
                body = "Time to take (500mg)",
                reminderId = "med",
                scheduledTime = NINE,
                profileId = "self",
                batchGroup = "g1",
            )
        val nags =
            listOf(
                nagSpec(base, NINE + 5 * MIN, index = 1, total = 3),
                nagSpec(base, NINE + 15 * MIN, index = 2, total = 3),
                nagSpec(base, NINE + 30 * MIN, index = 3, total = 3),
            )
        val gate = FireGate()

        fun fire(spec: NotificationSpec) {
            runBlocking {
                AlarmReceiver()
                    .handle(
                        app,
                        Intent(AlarmReceiver.ACTION_FIRE).putExtra(AlarmReceiver.EXTRA_SPEC, SpecCodec.encode(spec)),
                        gate = gate,
                        check = { _, _ -> FireCheck.Open },
                    )
                    .join()
            }
        }

        // Base dose fires.
        fire(base)
        assertEquals(1, manager.activeNotifications.size)
        assertEquals(base.id, manager.activeNotifications.single().tag)
        assertEquals("Time to take (500mg)", manager.activeNotifications.single().notification.extras.getString(Notification.EXTRA_TEXT))

        // Nags 1, 2, 3 fire in sequence: each replaces the base dose tag in place, never stacking.
        for ((idx, nag) in nags.withIndex()) {
            fire(nag)
            val active = manager.activeNotifications.toList()
            assertEquals(1, active.size, "nag ${idx + 1} must replace, never stack: ${active.map { it.tag }}")
            val card = active.single()
            assertEquals(base.id, card.tag, "must post under base dose tag")
            assertEquals("Metformin", card.notification.extras.getString(Notification.EXTRA_TITLE))
            assertEquals("Reminder ${idx + 1} of 3: Time to take (500mg)", card.notification.extras.getString(Notification.EXTRA_TEXT))
            assertEquals(listOf("Take", "Snooze", "Skip"), card.notification.actions.map { it.title })
            assertEquals("g1", card.notification.extras.getString("taskrx.batchGroup"))
            assertEquals("self", card.notification.extras.getString("taskrx.profileId"))
            assertTrue(card.notification.extras.getBoolean("taskrx.dose"))
            val tap = shadowOf(card.notification.contentIntent).savedIntent
            assertEquals("med", tap.getStringExtra(TapHandler.EXTRA_REMINDER_ID))
            assertEquals(NINE.toString(), tap.getStringExtra(TapHandler.EXTRA_SCHEDULED_TIME))
        }

        // Nag firing never creates or mutates an instance row.
        assertTrue(runBlocking { container.instances.list(InstanceFilter(USER)) }.isEmpty())

        // Even if a Pending row exists, firing a nag leaves it Pending.
        val pending =
            runBlocking {
                container.instances.create(CreateReminderInstanceInput(USER, "med", ReminderKind.Medication, NINE, InstanceStatus.Pending))
            }
        fire(nags.last())
        assertEquals(InstanceStatus.Pending, runBlocking { container.instances.get(pending.id)!!.status })

        // Dismiss clears the replaced nag notification automatically.
        NotificationPoster.dismiss(app, NINE, listOf("med"))
        assertTrue(manager.activeNotifications.isEmpty())
    }

    @Test
    fun `two doses at one moment collapse into one merged card and coalesce nag wave alerts`() {
        val app = ApplicationProvider.getApplicationContext<Application>()
        val manager = app.getSystemService(NotificationManager::class.java)
        val a = NotificationSpec("a-$NINE", Tier.Medication, NINE, "Alpha", "Time to take (10mg)", "a", NINE)
        val b = NotificationSpec("b-$NINE", Tier.Medication, NINE, "Beta", "Time to take (20mg)", "b", NINE)

        NotificationPoster.post(app, a, now = NINE)
        NotificationPoster.post(app, b, now = NINE)

        // Nag 1 wave: first alarm re-alerts once, sibling alarm coalesces silently.
        NotificationPoster.post(app, nagSpec(a, NINE + 5 * MIN, 1, 3), now = NINE + 5 * MIN)
        val afterNag1A = manager.activeNotifications.single()
        assertEquals("batch-$NINE", afterNag1A.tag)
        assertEquals(NotificationCompat.GROUP_ALERT_ALL, afterNag1A.notification.groupAlertBehavior)
        assertTrue(afterNag1A.notification.extras.getString(Notification.EXTRA_SUB_TEXT)!!.contains("Reminder 1 of 3"))

        NotificationPoster.post(app, nagSpec(b, NINE + 5 * MIN, 1, 3), now = NINE + 5 * MIN)
        val afterNag1B = manager.activeNotifications.single()
        assertEquals("batch-$NINE", afterNag1B.tag)
        assertEquals(NotificationCompat.GROUP_ALERT_SUMMARY, afterNag1B.notification.groupAlertBehavior)
        assertEquals("2 doses due", afterNag1B.notification.extras.getString(Notification.EXTRA_TITLE))
        assertEquals(listOf("a", "b"), NotificationPoster.doseReminderIds(app, NINE).sorted())

        // Nag 2 wave: alerts once again, sibling coalesces silently.
        NotificationPoster.post(app, nagSpec(a, NINE + 15 * MIN, 2, 3), now = NINE + 15 * MIN)
        val afterNag2A = manager.activeNotifications.single()
        assertEquals(NotificationCompat.GROUP_ALERT_ALL, afterNag2A.notification.groupAlertBehavior)
        assertTrue(afterNag2A.notification.extras.getString(Notification.EXTRA_SUB_TEXT)!!.contains("Reminder 2 of 3"))

        NotificationPoster.post(app, nagSpec(b, NINE + 15 * MIN, 2, 3), now = NINE + 15 * MIN)
        val afterNag2B = manager.activeNotifications.single()
        assertEquals(NotificationCompat.GROUP_ALERT_SUMMARY, afterNag2B.notification.groupAlertBehavior)

        // Simulating a user swipe of the base/nag card before another nag wave still coalesces cleanly.
        manager.cancel("batch-$NINE", 0)
        NotificationPoster.post(app, nagSpec(a, NINE + 30 * MIN, 3, 3), now = NINE + 30 * MIN)
        val afterSwipeA = manager.activeNotifications.single()
        assertEquals("a-$NINE", afterSwipeA.tag)
        assertEquals(NotificationCompat.GROUP_ALERT_ALL, afterSwipeA.notification.groupAlertBehavior)

        NotificationPoster.post(app, nagSpec(b, NINE + 30 * MIN, 3, 3), now = NINE + 30 * MIN)
        val afterSwipeB = manager.activeNotifications.single()
        assertEquals("batch-$NINE", afterSwipeB.tag)
        assertEquals(NotificationCompat.GROUP_ALERT_SUMMARY, afterSwipeB.notification.groupAlertBehavior)
        assertTrue(afterSwipeB.notification.extras.getString(Notification.EXTRA_SUB_TEXT)!!.contains("Reminder 3 of 3"))
    }

    @Test
    fun `stale nag firing after local Take, Skip, Missed, or Snooze stays silent without calling remote check`() {
        val app = ApplicationProvider.getApplicationContext<Application>()
        val container = (app as TaskRxApplication).container
        val manager = app.getSystemService(NotificationManager::class.java)
        container.notifications.currentUser.set(USER)

        val cases =
            listOf(
                "taken" to InstanceStatus.Completed,
                "skipped" to InstanceStatus.Skipped,
                "missed" to InstanceStatus.Missed,
                "snoozed" to InstanceStatus.Snoozed,
            )

        for ((id, status) in cases) {
            manager.cancelAll()
            runBlocking {
                container.reminders.create(
                    CreateReminderInput(id = id, userId = USER, kind = ReminderKind.Medication, name = "Med $id", schedule = onceTimes(NINE)),
                )
                val row = container.instances.create(CreateReminderInstanceInput(USER, id, ReminderKind.Medication, NINE))
                when (status) {
                    InstanceStatus.Completed -> container.instances.markCompleted(row.id, NINE + MIN)
                    InstanceStatus.Skipped -> container.instances.markSkipped(row.id)
                    InstanceStatus.Missed -> container.instances.markMissed(row.id)
                    InstanceStatus.Snoozed -> container.instances.markSnoozed(row.id, NINE + 20 * MIN)
                    InstanceStatus.Pending -> error("unused")
                }
            }

            val base = NotificationSpec("$id-$NINE", Tier.Medication, NINE, "Med $id", "Time to take", id, NINE)
            val nag = nagSpec(base, NINE + 5 * MIN, 1, 3)
            var remoteCalled = false

            runBlocking {
                AlarmReceiver()
                    .handle(
                        app,
                        Intent(AlarmReceiver.ACTION_FIRE).putExtra(AlarmReceiver.EXTRA_SPEC, SpecCodec.encode(nag)),
                        gate = FireGate(),
                        check = { _, _ ->
                            remoteCalled = true
                            FireCheck.Open
                        },
                    )
                    .join()
            }

            assertFalse(remoteCalled, "local $status should short-circuit before network")
            assertNull(shadowOf(manager).getNotification(base.id, 0), "nag must stay silent after local $status")

            // Backup alarm for a locally answered nag also stays silent.
            runBlocking {
                AlarmReceiver()
                    .handle(
                        app,
                        Intent(AlarmReceiver.ACTION_BACKUP).putExtra(AlarmReceiver.EXTRA_SPEC, SpecCodec.encode(nag)),
                    )
                    .join()
            }
            assertNull(shadowOf(manager).getNotification(base.id, 0), "nag backup must stay silent after local $status")
        }
    }

    @Test
    fun `nag stays silent when FireGate reports remote answer or ingests a remote snooze`() {
        val app = ApplicationProvider.getApplicationContext<Application>()
        val container = (app as TaskRxApplication).container
        val manager = app.getSystemService(NotificationManager::class.java)
        container.notifications.currentUser.set(USER)

        // Case 1: FireGate reports remote Completed/Skipped answer.
        val base1 = NotificationSpec("rem1-$NINE", Tier.Medication, NINE, "Med 1", "Time to take", "rem1", NINE)
        val nag1 = nagSpec(base1, NINE + 5 * MIN, 1, 3)
        runBlocking {
            AlarmReceiver()
                .handle(
                    app,
                    Intent(AlarmReceiver.ACTION_FIRE).putExtra(AlarmReceiver.EXTRA_SPEC, SpecCodec.encode(nag1)),
                    gate = FireGate(),
                    check = { _, _ -> FireCheck.Answered },
                )
                .join()
        }
        assertNull(shadowOf(manager).getNotification(base1.id, 0))

        // Case 2: Remote pull during FireGate ingests a Snoozed instance (FireCheck.Open -> post-pull local check suppresses).
        runBlocking {
            container.reminders.create(
                CreateReminderInput(id = "rem2", userId = USER, kind = ReminderKind.Medication, name = "Med 2", schedule = onceTimes(NINE)),
            )
        }
        val base2 = NotificationSpec("rem2-$NINE", Tier.Medication, NINE, "Med 2", "Time to take", "rem2", NINE)
        val nag2 = nagSpec(base2, NINE + 5 * MIN, 1, 3)
        runBlocking {
            AlarmReceiver()
                .handle(
                    app,
                    Intent(AlarmReceiver.ACTION_FIRE).putExtra(AlarmReceiver.EXTRA_SPEC, SpecCodec.encode(nag2)),
                    gate = FireGate(),
                    check = { _, _ ->
                        val row = container.instances.create(CreateReminderInstanceInput(USER, "rem2", ReminderKind.Medication, NINE))
                        container.instances.markSnoozed(row.id, NINE + 25 * MIN)
                        FireCheck.Open
                    },
                )
                .join()
        }
        assertNull(shadowOf(manager).getNotification(base2.id, 0), "remote snooze ingested during check must suppress nag")
    }

    @Test
    fun `NotificationsModule reads nagEnabled from AppSettings and dismissAnsweredElsewhere cancels nags`() =
        withNotifs(NOW) {
            val module = NotificationsModule(context, fx.container.reminders, fx.container.instances, { fx.now })
            fx.reminder("med", ReminderKind.Medication, onceTimes(NINE))
            AppSettings(context).setNagEnabled(true)

            module.scheduler.rescheduleAll(USER)
            assertEquals(4, alarmIds().size)
            assertEquals(3, alarmIds().count { isNagForOccurrence(it, "med", NINE) })

            val base = NotificationSpec(medicationNotificationId("med", NINE), Tier.Medication, NINE, "Reminder med", "Time to take", "med", NINE)
            NotificationPoster.post(context, base)
            NotificationPoster.post(context, nagSpec(base, NINE + 5 * MIN, 1, 3))

            val taken = fx.container.instances.create(CreateReminderInstanceInput(USER, "med", ReminderKind.Medication, NINE, InstanceStatus.Completed, NINE))
            module.dismissAnsweredElsewhere(USER, listOf(taken))

            val manager = context.getSystemService(NotificationManager::class.java)
            assertTrue(manager.activeNotifications.isEmpty(), "replaced nag card should be dismissed")
            assertTrue(alarmIds().none { isNagForOccurrence(it, "med", NINE) }, "nags should be cancelled on remote answer")

            // Disabling in AppSettings is seen immediately by the existing NotificationsModule instance.
            fx.reminder("med2", ReminderKind.Medication, onceTimes(NINE + HOUR))
            AppSettings(context).setNagEnabled(false)
            module.scheduler.rescheduleAll(USER)
            assertTrue(alarmIds().none { isNagNotificationId(it) })
            assertTrue(medicationNotificationId("med2", NINE + HOUR) in alarmIds())
        }
}

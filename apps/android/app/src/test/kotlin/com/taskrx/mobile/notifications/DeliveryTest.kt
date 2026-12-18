package com.taskrx.mobile.notifications

import android.app.Notification
import android.app.NotificationManager
import android.content.Intent
import androidx.test.core.app.ApplicationProvider
import androidx.work.ListenableWorker
import androidx.work.workDataOf
import androidx.work.testing.TestListenableWorkerBuilder
import com.taskrx.core.notifications.NotificationSpec
import com.taskrx.core.notifications.Tier
import com.taskrx.core.notifications.medicationNotificationId
import com.taskrx.core.notifications.nagSpec
import com.taskrx.core.sweep.GRACE_PERIOD_MS
import com.taskrx.mobile.R
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.runBlocking
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf

private val DOSE = NotificationSpec("med-1000", Tier.Medication, 1000, "Metformin", "Time to take (500mg)", "med", 1000)
private val TASK = NotificationSpec("task-chore-2000", Tier.Task, 2000, "Call the pharmacy", "Time to do it", "chore", 2000)

@RunWith(RobolectricTestRunner::class)
class ChannelsTest {
    private val context = ApplicationProvider.getApplicationContext<android.app.Application>()
    private val manager = context.getSystemService(NotificationManager::class.java)

    @Test
    fun `creates the two frozen channels with their importances`() {
        Channels.ensure(context)

        assertEquals(NotificationManager.IMPORTANCE_HIGH, manager.getNotificationChannel("medication_reminders").importance)
        assertEquals(NotificationManager.IMPORTANCE_DEFAULT, manager.getNotificationChannel("task_reminders").importance)
        assertEquals("Medication Reminders", manager.getNotificationChannel("medication_reminders").name)
        assertEquals("Task Reminders", manager.getNotificationChannel("task_reminders").name)
    }

    @Test
    fun `creating them again keeps what the person set`() {
        Channels.ensure(context)
        Channels.ensure(context)
        assertEquals(2, manager.notificationChannels.size)
    }
}

@RunWith(RobolectricTestRunner::class)
class PostingTest {
    private val context = ApplicationProvider.getApplicationContext<android.app.Application>()
    private val manager = context.getSystemService(NotificationManager::class.java)

    @Test
    fun `an alarm firing posts the dose on the medication channel`() {
        runBlocking { AlarmReceiver().handle(context, Intent().putExtra(AlarmReceiver.EXTRA_SPEC, SpecCodec.encode(DOSE))).join() }

        val posted = shadowOf(manager).getNotification(DOSE.id, 0)
        assertNotNull(posted)
        assertEquals("medication_reminders", posted.channelId)
        assertEquals("Metformin", posted.extras.getString("android.title"))
        assertEquals("Time to take (500mg)", posted.extras.getString("android.text"))
    }

    @Test
    fun `an unreadable alarm payload posts nothing and does not throw`() {
        runBlocking {
            AlarmReceiver().handle(context, Intent().putExtra(AlarmReceiver.EXTRA_SPEC, "not json")).join()
            AlarmReceiver().handle(context, Intent()).join()
        }
        assertTrue(shadowOf(manager).allNotifications.isEmpty())
    }

    @Test
    fun `the worker posts a task on the task channel`() {
        val worker =
            TestListenableWorkerBuilder<TaskNotificationWorker>(context)
                .setInputData(workDataOf(TaskNotificationWorker.KEY_SPEC to SpecCodec.encode(TASK)))
                .build()

        assertEquals(ListenableWorker.Result.success(), worker.doWork())
        assertEquals("task_reminders", shadowOf(manager).getNotification(TASK.id, 0).channelId)
    }

    @Test
    fun `the worker fails on an unreadable payload`() {
        val worker = TestListenableWorkerBuilder<TaskNotificationWorker>(context).build()
        assertEquals(ListenableWorker.Result.failure(), worker.doWork())
        assertTrue(shadowOf(manager).allNotifications.isEmpty())
    }

    @Test
    fun `a tap opens the answer screen with the reminder and the moment, for either Kind`() {
        for (spec in listOf(DOSE, TASK)) {
            NotificationPoster.post(context, spec)
            val tap = shadowOf(shadowOf(manager).getNotification(spec.id, 0).contentIntent).savedIntent

            assertEquals(TapHandler.ACTION_TAP, tap.action)
            assertEquals(spec.reminderId, tap.getStringExtra("reminderId"))
            assertEquals(spec.scheduledTime.toString(), tap.getStringExtra("scheduledTime"))
        }
    }

    @Test
    fun `a snooze taps through to the Occurrence it was deferred from and reuses canonical tag`() {
        val snooze = DOSE.copy(id = "snooze-med-1000-9000", fireAt = 9000, scheduledTime = 1000, snoozed = true)
        NotificationPoster.post(context, snooze, now = 9000)
        val canonicalTag = medicationNotificationId(snooze.reminderId, snooze.scheduledTime)
        assertEquals(1, manager.activeNotifications.size)
        val card = shadowOf(manager).getNotification(canonicalTag, 0)
        assertNotNull(card)
        val tap = shadowOf(card.contentIntent).savedIntent
        assertEquals("1000", tap.getStringExtra("scheduledTime"))
    }

    @Test
    fun `base dose, snooze, and re-snooze share one canonical occurrence card`() {
        NotificationPoster.post(context, DOSE, now = 1000)
        NotificationPoster.post(
            context,
            DOSE.copy(
                id = "snooze-med-1000-601000",
                fireAt = 601_000,
                title = "Metformin (500mg) (snoozed)",
                body = "Reminder snoozed for 10 minutes",
                snoozed = true,
            ),
            now = 601_000,
        )
        NotificationPoster.post(
            context,
            DOSE.copy(
                id = "snooze-med-1000-1201000",
                fireAt = 1_201_000,
                title = "Metformin (500mg) (snoozed)",
                body = "Reminder snoozed for 10 minutes",
                snoozed = true,
            ),
            now = 1_201_000,
        )

        val active = manager.activeNotifications.toList()
        assertEquals(1, active.size)
        assertEquals(medicationNotificationId("med", 1000), active.single().tag)
        assertEquals("Metformin (500mg) (snoozed)", active.single().notification.extras.getString(Notification.EXTRA_TITLE))
        assertEquals("Reminder snoozed for 10 minutes", active.single().notification.extras.getString(Notification.EXTRA_TEXT))
    }

    @Test
    fun `medications use pill icon while tasks and notices keep bell icon in separate groups`() {
        NotificationPoster.post(context, DOSE, now = 1000)
        NotificationPoster.post(context, TASK, now = 2000)
        NotificationPoster.postNotice(context, "n1", "A notice may move a task", "Pharmacy: tomorrow")

        val medCard = shadowOf(manager).getNotification(medicationNotificationId("med", 1000), 0)
        val taskCard = shadowOf(manager).getNotification("task-chore-2000", 0)
        val noticeCard = shadowOf(manager).getNotification("notice-n1", 0)

        assertEquals(R.drawable.ic_notif_pill, medCard.smallIcon.resId)
        assertEquals(android.R.drawable.ic_popup_reminder, taskCard.smallIcon.resId)
        assertEquals(android.R.drawable.ic_popup_reminder, noticeCard.smallIcon.resId)

        assertEquals(NotificationPoster.GROUP_MEDICATIONS, medCard.group)
        assertEquals(NotificationPoster.GROUP_TASKS, taskCard.group)
        assertEquals(NotificationPoster.GROUP_NOTICES, noticeCard.group)
    }

    @Test
    fun `scheduled medications expire at grace deadline while tasks and past-grace posts do not set timeout`() {
        NotificationPoster.post(context, DOSE, now = 1_000L + 60_000L)
        val baseCard = shadowOf(manager).getNotification(medicationNotificationId("med", 1000), 0)
        assertEquals(GRACE_PERIOD_MS - 60_000L, baseCard.timeoutAfter)

        val nag = nagSpec(DOSE, fireAt = 1_000L + 5 * 60_000L, index = 1, total = 3)
        NotificationPoster.post(context, nag, now = 1_000L + 5 * 60_000L)
        val nagCard = shadowOf(manager).getNotification(medicationNotificationId("med", 1000), 0)
        assertEquals(GRACE_PERIOD_MS - 5 * 60_000L, nagCard.timeoutAfter)

        val snooze = DOSE.copy(id = "snooze-med-1000-1801000", fireAt = 1_801_000L, snoozed = true)
        NotificationPoster.post(context, snooze, now = 1_801_000L + 10_000L)
        val snoozeCard = shadowOf(manager).getNotification(medicationNotificationId("med", 1000), 0)
        assertEquals(GRACE_PERIOD_MS - 10_000L, snoozeCard.timeoutAfter)

        NotificationPoster.post(context, DOSE.copy(id = "expired-1000"), now = 1_000L + GRACE_PERIOD_MS + 10_000L)
        val expiredPost = shadowOf(manager).getNotification(medicationNotificationId("med", 1000), 0)
        assertEquals(0L, expiredPost.timeoutAfter)

        NotificationPoster.post(context, TASK, now = 2_000L)
        val taskCard = shadowOf(manager).getNotification("task-chore-2000", 0)
        assertEquals(0L, taskCard.timeoutAfter)
    }
}

@RunWith(RobolectricTestRunner::class)
class SpecCodecTest {
    @Test
    fun `round trips both Tiers and the snooze flag`() {
        for (spec in listOf(DOSE, TASK, TASK.copy(snoozed = true), DOSE.copy(asNeeded = true), DOSE.copy(profileId = "mom"))) {
            assertEquals(spec, SpecCodec.decode(SpecCodec.encode(spec)))
        }
    }

    @Test
    fun `decoding is total and defaults missing profileId to self`() {
        assertNull(SpecCodec.decode(null))
        assertNull(SpecCodec.decode("{"))
        assertNull(SpecCodec.decode("""{"id":"a","tier":"nope","fireAt":1,"title":"t","body":"b","reminderId":"r","scheduledTime":1}"""))
        val legacy = SpecCodec.decode("""{"id":"a","tier":"medication","fireAt":1,"title":"t","body":"b","reminderId":"r","scheduledTime":1}""")
        assertEquals("self", legacy?.profileId)
    }
}

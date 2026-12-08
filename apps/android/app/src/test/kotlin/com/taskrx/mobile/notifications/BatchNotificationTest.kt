package com.taskrx.mobile.notifications

import android.app.Application
import android.app.Notification
import android.app.NotificationManager
import android.content.Intent
import android.service.notification.StatusBarNotification
import androidx.test.core.app.ApplicationProvider
import com.taskrx.core.batch.BatchAction
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.notifications.NotificationSpec
import com.taskrx.core.notifications.Tier
import com.taskrx.mobile.TaskRxApplication
import com.taskrx.mobile.USER
import com.taskrx.mobile.data.CreateReminderInput
import com.taskrx.mobile.data.InstanceFilter
import com.taskrx.core.domain.onceTimes
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.runBlocking
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf

private const val NINE = 9 * 3_600_000L

/**
 * The shade: what posts when doses fire together, and what its buttons do. Through the
 * real application container, a real broadcast receiver and Robolectric's notification
 * manager.
 */
@RunWith(RobolectricTestRunner::class)
class BatchNotificationTest {
    private val app = ApplicationProvider.getApplicationContext<Application>()
    private val container = (app as TaskRxApplication).container
    private val manager = app.getSystemService(NotificationManager::class.java)

    private fun spec(
        id: String,
        at: Long = NINE,
        tier: Tier = Tier.Medication,
        profileId: String = "self",
        title: String = "Name $id",
        batchGroup: String? = null,
    ) =
        NotificationSpec(
            id = if (tier == Tier.Medication) "$id-$at" else "task-$id-$at",
            tier = tier,
            fireAt = at,
            title = title,
            body = "Time to take",
            reminderId = id,
            scheduledTime = at,
            profileId = profileId,
            batchGroup = batchGroup,
        )

    private fun active(): List<StatusBarNotification> = manager.activeNotifications.toList()

    private fun batchOf(at: Long = NINE, profileId: String = "self", batchGroup: String? = null): StatusBarNotification? {
        val tag = com.taskrx.core.batch.batchNotificationIdForGroup(profileId, at, batchGroup)
        return active().singleOrNull { it.tag == tag }
    }

    private fun create(vararg ids: String, profileId: String = "self") {
        container.notifications.currentUser.set(USER)
        runBlocking {
            for (id in ids) {
                container.reminders.create(
                    CreateReminderInput(
                        id = id,
                        userId = USER,
                        kind = ReminderKind.Medication,
                        name = "Name $id",
                        schedule = onceTimes(NINE),
                        profileId = profileId,
                    ),
                )
            }
        }
    }

    private fun press(batch: StatusBarNotification, action: BatchAction) {
        val label = mapOf(BatchAction.Take to "Take all", BatchAction.Snooze to "Snooze all", BatchAction.Skip to "Skip all").getValue(action)
        val button = batch.notification.actions.single { it.title == label }
        val intent = shadowOf(button.actionIntent).savedIntent
        BatchActionReceiver().handle(app, intent)?.let { job -> runBlocking { job.join() } }
    }

    @Test
    fun `one dose posts alone`() {
        NotificationPoster.post(app, spec("a"))

        assertEquals(1, active().size)
        assertNull(batchOf())
    }

    @Test
    fun `two doses at one moment add a batch notification that counts and names them`() {
        NotificationPoster.post(app, spec("b"))
        NotificationPoster.post(app, spec("a"))

        assertEquals(3, active().size)
        val batch = assertNotNull(batchOf())
        assertEquals("2 doses due", batch.notification.extras.getString(Notification.EXTRA_TITLE))
        assertEquals("Name a, Name b", batch.notification.extras.getString(Notification.EXTRA_TEXT))
        assertEquals(listOf("Take all", "Snooze all", "Skip all"), batch.notification.actions.map { it.title })
    }

    @Test
    fun `doses at different moments do not batch`() {
        NotificationPoster.post(app, spec("a", at = NINE))
        NotificationPoster.post(app, spec("b", at = NINE + 3_600_000))

        assertEquals(2, active().size)
    }

    @Test
    fun `tasks do not batch`() {
        NotificationPoster.post(app, spec("a", tier = Tier.Task))
        NotificationPoster.post(app, spec("b", tier = Tier.Task))

        assertEquals(2, active().size)
        assertNull(batchOf())
    }

    @Test
    fun `a task due with a dose is not counted in the batch`() {
        NotificationPoster.post(app, spec("chore", tier = Tier.Task))
        NotificationPoster.post(app, spec("a"))

        assertNull(batchOf())
    }

    @Test
    fun `a third dose updates the batch rather than adding another`() {
        for (id in listOf("a", "b", "c")) NotificationPoster.post(app, spec(id))

        assertEquals(4, active().size)
        assertEquals("3 doses due", batchOf()!!.notification.extras.getString(Notification.EXTRA_TITLE))
    }

    @Test
    fun `each moment's buttons are its own`() {
        for (id in listOf("a", "b")) NotificationPoster.post(app, spec(id, at = NINE))
        for (id in listOf("c", "d")) NotificationPoster.post(app, spec(id, at = NINE + 3_600_000))

        fun ids(at: Long) = shadowOf(batchOf(at)!!.notification.actions[0].actionIntent).savedIntent.getStringArrayListExtra(BatchActionReceiver.EXTRA_REMINDER_IDS)
        assertEquals(setOf("a", "b"), ids(NINE)!!.toSet())
        assertEquals(setOf("c", "d"), ids(NINE + 3_600_000)!!.toSet())
    }

    @Test
    fun `Take all completes every dose and clears the shade`() {
        create("a", "b", "c")
        for (id in listOf("a", "b", "c")) NotificationPoster.post(app, spec(id))

        press(batchOf()!!, BatchAction.Take)

        val rows = runBlocking { container.instances.list(InstanceFilter(USER)) }
        assertEquals(setOf(InstanceStatus.Completed), rows.map { it.status }.toSet())
        assertEquals(3, rows.size)
        assertEquals(emptyList(), active())
    }

    @Test
    fun `Take all also takes a dose the batch button was built without`() {
        create("a", "b", "c")
        for (id in listOf("a", "b", "c")) NotificationPoster.post(app, spec(id))
        // Alarms that fire together can leave the batch's list a dose short: the button names only a and b.
        val intent = shadowOf(batchOf()!!.notification.actions.single { it.title == "Take all" }.actionIntent).savedIntent
        intent.putStringArrayListExtra(BatchActionReceiver.EXTRA_REMINDER_IDS, arrayListOf("a", "b"))

        BatchActionReceiver().handle(app, intent)?.let { job -> runBlocking { job.join() } }

        assertEquals(mapOf("a" to InstanceStatus.Completed, "b" to InstanceStatus.Completed, "c" to InstanceStatus.Completed), statuses())
        assertEquals(emptyList(), active())
    }

    @Test
    fun `Snooze all and Skip all do their own thing`() {
        create("a", "b")
        for (id in listOf("a", "b")) NotificationPoster.post(app, spec(id))
        press(batchOf()!!, BatchAction.Snooze)
        assertEquals(setOf(InstanceStatus.Snoozed), runBlocking { container.instances.list(InstanceFilter(USER)) }.map { it.status }.toSet())

        for (id in listOf("a", "b")) NotificationPoster.post(app, spec(id))
        press(batchOf()!!, BatchAction.Skip)
        assertEquals(setOf(InstanceStatus.Skipped), runBlocking { container.instances.list(InstanceFilter(USER)) }.map { it.status }.toSet())
    }

    @Test
    fun `dismissing leaves other moments and other doses alone`() {
        for (id in listOf("a", "b")) NotificationPoster.post(app, spec(id, at = NINE))
        for (id in listOf("c", "d")) NotificationPoster.post(app, spec(id, at = NINE + 3_600_000))

        NotificationPoster.dismiss(app, NINE, listOf("a"))

        assertNull(batchOf(NINE))
        assertTrue(active().any { it.tag == "b-$NINE" })
        assertTrue(active().none { it.tag == "a-$NINE" })
        assertNotNull(batchOf(NINE + 3_600_000))
    }

    private fun pressDose(id: String, label: String) {
        val button = active().single { it.tag == "$id-$NINE" }.notification.actions.single { it.title == label }
        BatchActionReceiver().handle(app, shadowOf(button.actionIntent).savedIntent)?.let { job -> runBlocking { job.join() } }
    }

    private fun statuses() = runBlocking { container.instances.list(InstanceFilter(USER)) }.associate { it.reminderId to it.status }

    @Test
    fun `a dose notification can be taken, snoozed or skipped`() {
        NotificationPoster.post(app, spec("a"))

        assertEquals(listOf("Take", "Snooze", "Skip"), active().single().notification.actions.map { it.title })
    }

    @Test
    fun `a task notification can be finished or skipped, but not snoozed`() {
        NotificationPoster.post(app, spec("a", tier = Tier.Task))

        assertEquals(listOf("Done", "Skip"), active().single().notification.actions.map { it.title })
    }

    @Test
    fun `Done on a task completes it and clears its notification`() {
        container.notifications.currentUser.set(USER)
        runBlocking {
            container.reminders.create(CreateReminderInput(id = "t", userId = USER, kind = ReminderKind.Task, name = "Name t", schedule = onceTimes(NINE)))
        }
        NotificationPoster.post(app, spec("t", tier = Tier.Task))
        val sbn = active().single()

        val intent = shadowOf(sbn.notification.actions.single { it.title == "Done" }.actionIntent).savedIntent
        BatchActionReceiver().handle(app, intent)?.let { job -> runBlocking { job.join() } }

        assertEquals(mapOf("t" to InstanceStatus.Completed), statuses())
        assertTrue(active().isEmpty())
    }

    @Test
    fun `Skip on a task skips it and leaves a dose due at the same moment alone`() {
        create("a")
        runBlocking {
            container.reminders.create(CreateReminderInput(id = "t", userId = USER, kind = ReminderKind.Task, name = "Name t", schedule = onceTimes(NINE)))
        }
        NotificationPoster.post(app, spec("a"))
        NotificationPoster.post(app, spec("t", tier = Tier.Task))
        val task = active().single { it.tag == "task-t-$NINE" }

        val intent = shadowOf(task.notification.actions.single { it.title == "Skip" }.actionIntent).savedIntent
        BatchActionReceiver().handle(app, intent)?.let { job -> runBlocking { job.join() } }

        assertEquals(mapOf("t" to InstanceStatus.Skipped), statuses())
        assertTrue(active().none { it.tag == "task-t-$NINE" })
        assertTrue(active().any { it.tag == "a-$NINE" })
    }

    @Test
    fun `Take on one dose answers only that dose and clears only its notification`() {
        create("a", "b")
        NotificationPoster.post(app, spec("a"))
        NotificationPoster.post(app, spec("b"))

        pressDose("a", "Take")

        assertEquals(mapOf("a" to InstanceStatus.Completed), statuses())
        assertTrue(active().none { it.tag == "a-$NINE" })
        assertTrue(active().any { it.tag == "b-$NINE" })
    }

    @Test
    fun `Skip and Snooze on one dose do their own thing`() {
        create("a", "b")
        NotificationPoster.post(app, spec("a"))
        NotificationPoster.post(app, spec("b"))

        pressDose("a", "Skip")
        pressDose("b", "Snooze")

        assertEquals(mapOf("a" to InstanceStatus.Skipped, "b" to InstanceStatus.Snoozed), statuses())
    }

    @Test
    fun `answering one of three leaves a batch of two, and one of two leaves no batch`() {
        create("a", "b", "c")
        for (id in listOf("a", "b", "c")) NotificationPoster.post(app, spec(id))

        pressDose("a", "Take")
        val batch = batchOf()!!
        assertEquals("2 doses due", batch.notification.extras.getString(Notification.EXTRA_TITLE))
        assertEquals("Name b, Name c", batch.notification.extras.getString(Notification.EXTRA_TEXT))

        // The rebuilt buttons answer the two that remain, not the three that were.
        press(batch, BatchAction.Take)
        assertEquals(mapOf("a" to InstanceStatus.Completed, "b" to InstanceStatus.Completed, "c" to InstanceStatus.Completed), statuses())
        assertEquals(emptyList(), active())
    }

    @Test
    fun `answering one of two removes the batch`() {
        create("a", "b")
        NotificationPoster.post(app, spec("a"))
        NotificationPoster.post(app, spec("b"))

        pressDose("a", "Take")

        assertNull(batchOf())
        assertEquals(1, active().size)
    }

    @Test
    fun `each dose's buttons are its own`() {
        NotificationPoster.post(app, spec("a"))
        NotificationPoster.post(app, spec("b"))

        fun ids(id: String): List<String>? =
            shadowOf(active().single { it.tag == "$id-$NINE" }.notification.actions[0].actionIntent).savedIntent.getStringArrayListExtra(BatchActionReceiver.EXTRA_REMINDER_IDS)
        assertEquals(listOf("a"), ids("a"))
        assertEquals(listOf("b"), ids("b"))
    }

    @Test
    fun `an intent that cannot be read does nothing`() {
        val receiver = BatchActionReceiver()

        assertNull(receiver.handle(app, Intent(BatchActionReceiver.ACTION_BATCH)))
        assertNull(receiver.handle(app, Intent("something.else").putExtra(BatchActionReceiver.EXTRA_ACTION, "take").putExtra(BatchActionReceiver.EXTRA_TIME, NINE).putStringArrayListExtra(BatchActionReceiver.EXTRA_REMINDER_IDS, arrayListOf("a"))))
        assertNull(receiver.handle(app, Intent(BatchActionReceiver.ACTION_BATCH).putExtra(BatchActionReceiver.EXTRA_ACTION, "explode").putExtra(BatchActionReceiver.EXTRA_TIME, NINE).putStringArrayListExtra(BatchActionReceiver.EXTRA_REMINDER_IDS, arrayListOf("a"))))
        assertNull(receiver.handle(app, Intent(BatchActionReceiver.ACTION_BATCH).putExtra(BatchActionReceiver.EXTRA_ACTION, "take").putStringArrayListExtra(BatchActionReceiver.EXTRA_REMINDER_IDS, arrayListOf("a"))))
        assertNull(receiver.handle(app, Intent(BatchActionReceiver.ACTION_BATCH).putExtra(BatchActionReceiver.EXTRA_ACTION, "take").putExtra(BatchActionReceiver.EXTRA_TIME, NINE)))
    }

    @Test
    fun `two profiles at the same moment keep separate batches, intents, and Take all scope`() {
        create("s1", "s2", profileId = "self")
        create("m1", "m2", profileId = "mom")

        NotificationPoster.post(app, spec("s1", profileId = "self", title = "[Me] Name s1"))
        NotificationPoster.post(app, spec("s2", profileId = "self", title = "[Me] Name s2"))
        NotificationPoster.post(app, spec("m1", profileId = "mom", title = "[Mom] Name m1"))
        NotificationPoster.post(app, spec("m2", profileId = "mom", title = "[Mom] Name m2"))

        assertEquals(6, active().size)
        val selfBatch = assertNotNull(batchOf(profileId = "self"))
        val momBatch = assertNotNull(batchOf(profileId = "mom"))
        assertEquals("[Me] 2 doses due", selfBatch.notification.extras.getString(Notification.EXTRA_TITLE))
        assertEquals("Name s1, Name s2", selfBatch.notification.extras.getString(Notification.EXTRA_TEXT))
        assertEquals("[Mom] 2 doses due", momBatch.notification.extras.getString(Notification.EXTRA_TITLE))
        assertEquals("Name m1, Name m2", momBatch.notification.extras.getString(Notification.EXTRA_TEXT))

        assertEquals("taskrx://batch-open/self/$NINE", shadowOf(selfBatch.notification.contentIntent).savedIntent.dataString)
        assertEquals("taskrx://batch-open/mom/$NINE", shadowOf(momBatch.notification.contentIntent).savedIntent.dataString)
        assertEquals(listOf("s1", "s2"), NotificationPoster.doseReminderIds(app, NINE, "self").sorted())
        assertEquals(listOf("m1", "m2"), NotificationPoster.doseReminderIds(app, NINE, "mom").sorted())

        press(momBatch, BatchAction.Take)

        assertEquals(mapOf("m1" to InstanceStatus.Completed, "m2" to InstanceStatus.Completed), statuses())
        assertNull(batchOf(profileId = "mom"))
        assertNotNull(batchOf(profileId = "self"))
        assertEquals(setOf("s1-$NINE", "s2-$NINE", "batch-$NINE"), active().map { it.tag }.toSet())
    }

    @Test
    fun `answering one of three in one profile updates only that profile batch`() {
        create("s1", "s2", profileId = "self")
        create("m1", "m2", "m3", profileId = "mom")
        NotificationPoster.post(app, spec("s1", profileId = "self", title = "[Me] Name s1"))
        NotificationPoster.post(app, spec("s2", profileId = "self", title = "[Me] Name s2"))
        NotificationPoster.post(app, spec("m1", profileId = "mom", title = "[Mom] Name m1"))
        NotificationPoster.post(app, spec("m2", profileId = "mom", title = "[Mom] Name m2"))
        NotificationPoster.post(app, spec("m3", profileId = "mom", title = "[Mom] Name m3"))

        pressDose("m1", "Take")

        val momBatch = assertNotNull(batchOf(profileId = "mom"))
        val selfBatch = assertNotNull(batchOf(profileId = "self"))
        assertEquals("[Mom] 2 doses due", momBatch.notification.extras.getString(Notification.EXTRA_TITLE))
        assertEquals("Name m2, Name m3", momBatch.notification.extras.getString(Notification.EXTRA_TEXT))
        assertEquals("[Me] 2 doses due", selfBatch.notification.extras.getString(Notification.EXTRA_TITLE))
    }

    @Test
    fun `two spaced doses at the same moment produce no shared batch`() {
        create("a", "b")
        NotificationPoster.post(app, spec("a", batchGroup = null))
        NotificationPoster.post(app, spec("b", batchGroup = "g1"))

        assertEquals(2, active().size)
        assertNull(batchOf(batchGroup = null))
        assertNull(batchOf(batchGroup = "g1"))

        pressDose("a", "Take")
        assertEquals(mapOf("a" to InstanceStatus.Completed), statuses())
        assertTrue(active().any { it.tag == "b-$NINE" })
    }

    @Test
    fun `four doses split into two spacing groups keep independent batches, PendingIntents, and Take all scope`() {
        create("a", "b", "c", "d")
        NotificationPoster.post(app, spec("a", batchGroup = null))
        NotificationPoster.post(app, spec("b", batchGroup = null))
        NotificationPoster.post(app, spec("c", batchGroup = "g1"))
        NotificationPoster.post(app, spec("d", batchGroup = "g1"))

        assertEquals(6, active().size)
        val group0 = assertNotNull(batchOf(batchGroup = null))
        val group1 = assertNotNull(batchOf(batchGroup = "g1"))
        assertEquals("Name a, Name b", group0.notification.extras.getString(Notification.EXTRA_TEXT))
        assertEquals("Name c, Name d", group1.notification.extras.getString(Notification.EXTRA_TEXT))

        // Distinct PendingIntent data URIs prevent FLAG_UPDATE_CURRENT from overwriting the other group.
        val open0 = shadowOf(group0.notification.contentIntent).savedIntent.dataString
        val open1 = shadowOf(group1.notification.contentIntent).savedIntent.dataString
        assertEquals("taskrx://batch-open/self/$NINE", open0)
        assertEquals("taskrx://batch-open/self/$NINE/g1", open1)

        val takeIntent0 = shadowOf(group0.notification.actions.single { it.title == "Take all" }.actionIntent).savedIntent
        val takeIntent1 = shadowOf(group1.notification.actions.single { it.title == "Take all" }.actionIntent).savedIntent
        assertEquals("taskrx://batch/self/$NINE/take", takeIntent0.dataString)
        assertEquals("taskrx://batch/self/$NINE/g1/take", takeIntent1.dataString)
        assertNull(takeIntent0.getStringExtra(BatchActionReceiver.EXTRA_BATCH_GROUP))
        assertEquals("g1", takeIntent1.getStringExtra(BatchActionReceiver.EXTRA_BATCH_GROUP))
        assertEquals(setOf("a", "b"), takeIntent0.getStringArrayListExtra(BatchActionReceiver.EXTRA_REMINDER_IDS)!!.toSet())
        assertEquals(setOf("c", "d"), takeIntent1.getStringArrayListExtra(BatchActionReceiver.EXTRA_REMINDER_IDS)!!.toSet())

        // Even with EXTRA_WHOLE_MOMENT=true and a short EXTRA_REMINDER_IDS, group 0 sweeps only group 0 (never g1).
        takeIntent0.putStringArrayListExtra(BatchActionReceiver.EXTRA_REMINDER_IDS, arrayListOf("a"))
        BatchActionReceiver().handle(app, takeIntent0)?.let { job -> runBlocking { job.join() } }

        assertEquals(mapOf("a" to InstanceStatus.Completed, "b" to InstanceStatus.Completed), statuses())
        assertNull(batchOf(batchGroup = null))
        assertNotNull(batchOf(batchGroup = "g1"))
        assertEquals(setOf("c-$NINE", "d-$NINE", com.taskrx.core.batch.batchNotificationIdForGroup("self", NINE, "g1")), active().map { it.tag }.toSet())

        // Pressing Take all on group 1 then completes only c and d.
        press(batchOf(batchGroup = "g1")!!, BatchAction.Take)
        assertEquals(
            mapOf(
                "a" to InstanceStatus.Completed,
                "b" to InstanceStatus.Completed,
                "c" to InstanceStatus.Completed,
                "d" to InstanceStatus.Completed,
            ),
            statuses(),
        )
        assertEquals(emptyList(), active())
    }

    @Test
    fun `dismissing one dose in a split batch updates only its own batch group`() {
        NotificationPoster.post(app, spec("a", batchGroup = null))
        NotificationPoster.post(app, spec("b", batchGroup = null))
        NotificationPoster.post(app, spec("c", batchGroup = "g1"))
        NotificationPoster.post(app, spec("d", batchGroup = "g1"))

        NotificationPoster.dismiss(app, NINE, listOf("a"))

        assertNull(batchOf(batchGroup = null))
        assertTrue(active().any { it.tag == "b-$NINE" })
        val group1 = assertNotNull(batchOf(batchGroup = "g1"))
        assertEquals("Name c, Name d", group1.notification.extras.getString(Notification.EXTRA_TEXT))
    }
}

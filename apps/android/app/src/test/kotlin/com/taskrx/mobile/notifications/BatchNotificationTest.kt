package com.taskrx.mobile.notifications

import android.app.Application
import android.app.Notification
import android.app.NotificationManager
import android.content.Intent
import android.service.notification.StatusBarNotification
import androidx.core.app.NotificationCompat
import androidx.test.core.app.ApplicationProvider
import com.taskrx.core.batch.BatchAction
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.onceTimes
import com.taskrx.core.notifications.NotificationSpec
import com.taskrx.core.notifications.Tier
import com.taskrx.mobile.R
import com.taskrx.mobile.TaskRxApplication
import com.taskrx.mobile.USER
import com.taskrx.mobile.data.CreateReminderInput
import com.taskrx.mobile.data.InstanceFilter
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
 * The shade: what posts when doses fire together (single merged InboxStyle slot card),
 * how alert coalescing behaves, and what its buttons do.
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
        body: String = if (tier == Tier.Medication) "Time to take" else "Time to do it",
        batchGroup: String? = null,
    ) =
        NotificationSpec(
            id = if (tier == Tier.Medication) "$id-$at" else "task-$id-$at",
            tier = tier,
            fireAt = at,
            title = title,
            body = body,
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

    private fun pressDose(id: String, label: String) {
        val button = active().single { it.tag == "$id-$NINE" }.notification.actions.single { it.title == label }
        BatchActionReceiver().handle(app, shadowOf(button.actionIntent).savedIntent)?.let { job -> runBlocking { job.join() } }
    }

    private fun statuses() = runBlocking { container.instances.list(InstanceFilter(USER)) }.associate { it.reminderId to it.status }

    @Test
    fun `one dose posts alone with pill icon, medication group, and Answer tap intent`() {
        NotificationPoster.post(app, spec("a", body = "Time to take (500mg)"), now = NINE)

        assertEquals(1, active().size)
        assertNull(batchOf())
        val card = active().single()
        assertEquals("a-$NINE", card.tag)
        assertEquals(R.drawable.ic_notif_pill, card.notification.smallIcon.resId)
        assertEquals(NotificationPoster.GROUP_MEDICATIONS, card.notification.group)
        assertEquals(NotificationCompat.GROUP_ALERT_ALL, card.notification.groupAlertBehavior)
        assertTrue(!card.notification.extras.getString(Notification.EXTRA_SUB_TEXT).isNullOrBlank())
        val tap = shadowOf(card.notification.contentIntent).savedIntent
        assertEquals(TapHandler.ACTION_TAP, tap.action)
    }

    @Test
    fun `two doses at one moment collapse into a single InboxStyle slot card with dosages and batch tap`() {
        NotificationPoster.post(app, spec("b", body = "Time to take (10mg)"), now = NINE)
        assertEquals(NotificationCompat.GROUP_ALERT_ALL, active().single().notification.groupAlertBehavior)

        NotificationPoster.post(app, spec("a", body = "Time to take (500mg)"), now = NINE)

        assertEquals(1, active().size)
        val batch = assertNotNull(batchOf())
        assertEquals("2 doses due", batch.notification.extras.getString(Notification.EXTRA_TITLE))
        assertEquals("Name a, Name b", batch.notification.extras.getString(Notification.EXTRA_TEXT))
        assertEquals(listOf("Take all", "Snooze all", "Skip all"), batch.notification.actions.map { it.title })
        assertEquals(R.drawable.ic_notif_pill, batch.notification.smallIcon.resId)
        assertEquals(NotificationPoster.GROUP_MEDICATIONS, batch.notification.group)
        assertEquals(NotificationCompat.GROUP_ALERT_SUMMARY, batch.notification.groupAlertBehavior)
        assertTrue((batch.notification.flags and Notification.FLAG_ONLY_ALERT_ONCE) != 0)

        val lines = batch.notification.extras.getCharSequenceArray(Notification.EXTRA_TEXT_LINES)!!.map { it.toString() }
        assertEquals(listOf("Name a · 500mg", "Name b · 10mg"), lines)
        assertTrue(!batch.notification.extras.getString(Notification.EXTRA_SUB_TEXT).isNullOrBlank())

        val tap = shadowOf(batch.notification.contentIntent).savedIntent
        assertEquals(TapHandler.ACTION_BATCH, tap.action)
        assertEquals("taskrx://batch-open/self/$NINE", tap.dataString)
        assertEquals("self", tap.getStringExtra(TapHandler.EXTRA_PROFILE_ID))
        assertEquals(NINE.toString(), tap.getStringExtra(TapHandler.EXTRA_SCHEDULED_TIME))
        assertNull(tap.getStringExtra(TapHandler.EXTRA_BATCH_GROUP))
    }

    @Test
    fun `doses at different moments do not batch`() {
        NotificationPoster.post(app, spec("a", at = NINE), now = NINE)
        NotificationPoster.post(app, spec("b", at = NINE + 3_600_000), now = NINE + 3_600_000)

        assertEquals(2, active().size)
    }

    @Test
    fun `tasks do not batch, keep bell icon, and use task group`() {
        NotificationPoster.post(app, spec("a", tier = Tier.Task), now = NINE)
        NotificationPoster.post(app, spec("b", tier = Tier.Task), now = NINE)

        assertEquals(2, active().size)
        assertNull(batchOf())
        for (sbn in active()) {
            assertEquals(android.R.drawable.ic_popup_reminder, sbn.notification.smallIcon.resId)
            assertEquals(NotificationPoster.GROUP_TASKS, sbn.notification.group)
        }
    }

    @Test
    fun `a task due with a dose is not counted in the batch`() {
        NotificationPoster.post(app, spec("chore", tier = Tier.Task), now = NINE)
        NotificationPoster.post(app, spec("a"), now = NINE)

        assertEquals(2, active().size)
        assertNull(batchOf())
    }

    @Test
    fun `a third dose updates the single slot card silently rather than adding another`() {
        for (id in listOf("a", "b", "c")) NotificationPoster.post(app, spec(id), now = NINE)

        assertEquals(1, active().size)
        val batch = assertNotNull(batchOf())
        assertEquals("3 doses due", batch.notification.extras.getString(Notification.EXTRA_TITLE))
        assertEquals(NotificationCompat.GROUP_ALERT_SUMMARY, batch.notification.groupAlertBehavior)
    }

    @Test
    fun `each moment's buttons are its own`() {
        for (id in listOf("a", "b")) NotificationPoster.post(app, spec(id, at = NINE), now = NINE)
        for (id in listOf("c", "d")) NotificationPoster.post(app, spec(id, at = NINE + 3_600_000), now = NINE + 3_600_000)

        assertEquals(2, active().size)
        fun ids(at: Long) = shadowOf(batchOf(at)!!.notification.actions[0].actionIntent).savedIntent.getStringArrayListExtra(BatchActionReceiver.EXTRA_REMINDER_IDS)
        assertEquals(setOf("a", "b"), ids(NINE)!!.toSet())
        assertEquals(setOf("c", "d"), ids(NINE + 3_600_000)!!.toSet())
    }

    @Test
    fun `Take all completes every dose and clears the shade`() {
        create("a", "b", "c")
        for (id in listOf("a", "b", "c")) NotificationPoster.post(app, spec(id), now = NINE)

        press(batchOf()!!, BatchAction.Take)

        val rows = runBlocking { container.instances.list(InstanceFilter(USER)) }
        assertEquals(setOf(InstanceStatus.Completed), rows.map { it.status }.toSet())
        assertEquals(3, rows.size)
        assertEquals(emptyList(), active())
    }

    @Test
    fun `Take all also takes a dose the batch button was built without`() {
        create("a", "b", "c")
        for (id in listOf("a", "b", "c")) NotificationPoster.post(app, spec(id), now = NINE)
        val intent = shadowOf(batchOf()!!.notification.actions.single { it.title == "Take all" }.actionIntent).savedIntent
        intent.putStringArrayListExtra(BatchActionReceiver.EXTRA_REMINDER_IDS, arrayListOf("a", "b"))

        BatchActionReceiver().handle(app, intent)?.let { job -> runBlocking { job.join() } }

        assertEquals(mapOf("a" to InstanceStatus.Completed, "b" to InstanceStatus.Completed, "c" to InstanceStatus.Completed), statuses())
        assertEquals(emptyList(), active())
    }

    @Test
    fun `Snooze all and Skip all do their own thing`() {
        create("a", "b")
        for (id in listOf("a", "b")) NotificationPoster.post(app, spec(id), now = NINE)
        press(batchOf()!!, BatchAction.Snooze)
        assertEquals(setOf(InstanceStatus.Snoozed), runBlocking { container.instances.list(InstanceFilter(USER)) }.map { it.status }.toSet())
        assertEquals(emptyList(), active())

        for (id in listOf("a", "b")) NotificationPoster.post(app, spec(id), now = NINE)
        press(batchOf()!!, BatchAction.Skip)
        assertEquals(setOf(InstanceStatus.Skipped), runBlocking { container.instances.list(InstanceFilter(USER)) }.map { it.status }.toSet())
        assertEquals(emptyList(), active())
    }

    @Test
    fun `dismissing shrinks merged card from 3 to 2, restores solo card on 2 to 1, and leaves other moments alone`() {
        for (id in listOf("a", "b", "c")) NotificationPoster.post(app, spec(id, at = NINE, body = "Time to take (10mg)"), now = NINE)
        for (id in listOf("d", "e")) NotificationPoster.post(app, spec(id, at = NINE + 3_600_000), now = NINE + 3_600_000)

        // 3 -> 2 shrinks merged card silently in place.
        NotificationPoster.dismiss(app, NINE, listOf("a"), now = NINE)
        val shrunk = assertNotNull(batchOf(NINE))
        assertEquals("2 doses due", shrunk.notification.extras.getString(Notification.EXTRA_TITLE))
        assertEquals("Name b, Name c", shrunk.notification.extras.getString(Notification.EXTRA_TEXT))
        assertEquals(NotificationCompat.GROUP_ALERT_SUMMARY, shrunk.notification.groupAlertBehavior)
        assertNotNull(batchOf(NINE + 3_600_000))

        // 2 -> 1 cancels batch card and silently restores solo dose card with Take | Snooze | Skip.
        NotificationPoster.dismiss(app, NINE, listOf("b"), now = NINE)
        assertNull(batchOf(NINE))
        val solo = active().single { it.tag == "c-$NINE" }
        assertEquals("Name c", solo.notification.extras.getString(Notification.EXTRA_TITLE))
        assertEquals("Time to take (10mg)", solo.notification.extras.getString(Notification.EXTRA_TEXT))
        assertEquals(listOf("Take", "Snooze", "Skip"), solo.notification.actions.map { it.title })
        assertEquals(TapHandler.ACTION_TAP, shadowOf(solo.notification.contentIntent).savedIntent.action)
        assertEquals(NotificationCompat.GROUP_ALERT_SUMMARY, solo.notification.groupAlertBehavior)
        assertNotNull(batchOf(NINE + 3_600_000))

        // 1 -> 0 clears the slot completely while keeping the later moment.
        NotificationPoster.dismiss(app, NINE, listOf("c"), now = NINE)
        assertTrue(active().none { it.tag == "c-$NINE" })
        assertNotNull(batchOf(NINE + 3_600_000))
    }

    @Test
    fun `a dose notification can be taken, snoozed or skipped`() {
        NotificationPoster.post(app, spec("a"), now = NINE)

        assertEquals(listOf("Take", "Snooze", "Skip"), active().single().notification.actions.map { it.title })
    }

    @Test
    fun `a task notification can be finished or skipped, but not snoozed`() {
        NotificationPoster.post(app, spec("a", tier = Tier.Task), now = NINE)

        assertEquals(listOf("Done", "Skip"), active().single().notification.actions.map { it.title })
    }

    @Test
    fun `Done on a task completes it and clears its notification`() {
        container.notifications.currentUser.set(USER)
        runBlocking {
            container.reminders.create(CreateReminderInput(id = "t", userId = USER, kind = ReminderKind.Task, name = "Name t", schedule = onceTimes(NINE)))
        }
        NotificationPoster.post(app, spec("t", tier = Tier.Task), now = NINE)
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
        NotificationPoster.post(app, spec("a"), now = NINE)
        NotificationPoster.post(app, spec("t", tier = Tier.Task), now = NINE)
        val task = active().single { it.tag == "task-t-$NINE" }

        val intent = shadowOf(task.notification.actions.single { it.title == "Skip" }.actionIntent).savedIntent
        BatchActionReceiver().handle(app, intent)?.let { job -> runBlocking { job.join() } }

        assertEquals(mapOf("t" to InstanceStatus.Skipped), statuses())
        assertTrue(active().none { it.tag == "task-t-$NINE" })
        assertTrue(active().any { it.tag == "a-$NINE" })
    }

    @Test
    fun `Take, Skip, and Snooze on solo doses answer only that dose`() {
        create("a", "b")
        NotificationPoster.post(app, spec("a", at = NINE), now = NINE)
        pressDose("a", "Take")
        assertEquals(mapOf("a" to InstanceStatus.Completed), statuses())
        assertTrue(active().isEmpty())

        NotificationPoster.post(app, spec("b", at = NINE), now = NINE)
        pressDose("b", "Snooze")
        assertEquals(InstanceStatus.Snoozed, statuses()["b"])
        assertTrue(active().isEmpty())
    }

    @Test
    fun `each solo dose's buttons are its own`() {
        NotificationPoster.post(app, spec("a", at = NINE), now = NINE)
        NotificationPoster.post(app, spec("b", at = NINE + 3_600_000), now = NINE + 3_600_000)

        fun ids(tag: String): List<String>? =
            shadowOf(active().single { it.tag == tag }.notification.actions[0].actionIntent)
                .savedIntent
                .getStringArrayListExtra(BatchActionReceiver.EXTRA_REMINDER_IDS)
        assertEquals(listOf("a"), ids("a-$NINE"))
        assertEquals(listOf("b"), ids("b-${NINE + 3_600_000}"))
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
    fun `two profiles at the same moment keep separate slot cards, intents, and Take all scope`() {
        create("s1", "s2", profileId = "self")
        create("m1", "m2", profileId = "mom")

        NotificationPoster.post(app, spec("s1", profileId = "self", title = "[Me] Name s1"), now = NINE)
        NotificationPoster.post(app, spec("s2", profileId = "self", title = "[Me] Name s2"), now = NINE)
        NotificationPoster.post(app, spec("m1", profileId = "mom", title = "[Mom] Name m1"), now = NINE)
        NotificationPoster.post(app, spec("m2", profileId = "mom", title = "[Mom] Name m2"), now = NINE)

        assertEquals(2, active().size)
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
        assertEquals(setOf("batch-$NINE"), active().map { it.tag }.toSet())
    }

    @Test
    fun `dismissing one of three in one profile updates only that profile slot card`() {
        create("s1", "s2", profileId = "self")
        create("m1", "m2", "m3", profileId = "mom")
        NotificationPoster.post(app, spec("s1", profileId = "self", title = "[Me] Name s1"), now = NINE)
        NotificationPoster.post(app, spec("s2", profileId = "self", title = "[Me] Name s2"), now = NINE)
        NotificationPoster.post(app, spec("m1", profileId = "mom", title = "[Mom] Name m1"), now = NINE)
        NotificationPoster.post(app, spec("m2", profileId = "mom", title = "[Mom] Name m2"), now = NINE)
        NotificationPoster.post(app, spec("m3", profileId = "mom", title = "[Mom] Name m3"), now = NINE)

        NotificationPoster.dismiss(app, NINE, listOf("m1"), now = NINE)

        assertEquals(2, active().size)
        val momBatch = assertNotNull(batchOf(profileId = "mom"))
        val selfBatch = assertNotNull(batchOf(profileId = "self"))
        assertEquals("[Mom] 2 doses due", momBatch.notification.extras.getString(Notification.EXTRA_TITLE))
        assertEquals("Name m2, Name m3", momBatch.notification.extras.getString(Notification.EXTRA_TEXT))
        assertEquals("[Me] 2 doses due", selfBatch.notification.extras.getString(Notification.EXTRA_TITLE))
    }

    @Test
    fun `two spaced doses at the same moment produce no shared batch`() {
        create("a", "b")
        NotificationPoster.post(app, spec("a", batchGroup = null), now = NINE)
        NotificationPoster.post(app, spec("b", batchGroup = "g1"), now = NINE)

        assertEquals(2, active().size)
        assertNull(batchOf(batchGroup = null))
        assertNull(batchOf(batchGroup = "g1"))

        pressDose("a", "Take")
        assertEquals(mapOf("a" to InstanceStatus.Completed), statuses())
        assertTrue(active().any { it.tag == "b-$NINE" })
    }

    @Test
    fun `four doses split into two spacing groups keep independent slot cards, PendingIntents, and Take all scope`() {
        create("a", "b", "c", "d")
        NotificationPoster.post(app, spec("a", batchGroup = null), now = NINE)
        NotificationPoster.post(app, spec("b", batchGroup = null), now = NINE)
        NotificationPoster.post(app, spec("c", batchGroup = "g1"), now = NINE)
        NotificationPoster.post(app, spec("d", batchGroup = "g1"), now = NINE)

        assertEquals(2, active().size)
        val group0 = assertNotNull(batchOf(batchGroup = null))
        val group1 = assertNotNull(batchOf(batchGroup = "g1"))
        assertEquals("Name a, Name b", group0.notification.extras.getString(Notification.EXTRA_TEXT))
        assertEquals("Name c, Name d", group1.notification.extras.getString(Notification.EXTRA_TEXT))

        val open0 = shadowOf(group0.notification.contentIntent).savedIntent
        val open1 = shadowOf(group1.notification.contentIntent).savedIntent
        assertEquals("taskrx://batch-open/self/$NINE", open0.dataString)
        assertEquals("taskrx://batch-open/self/$NINE/g1", open1.dataString)
        assertNull(open0.getStringExtra(TapHandler.EXTRA_BATCH_GROUP))
        assertEquals("g1", open1.getStringExtra(TapHandler.EXTRA_BATCH_GROUP))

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
        assertEquals(setOf(com.taskrx.core.batch.batchNotificationIdForGroup("self", NINE, "g1")), active().map { it.tag }.toSet())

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
        NotificationPoster.post(app, spec("a", batchGroup = null), now = NINE)
        NotificationPoster.post(app, spec("b", batchGroup = null), now = NINE)
        NotificationPoster.post(app, spec("c", batchGroup = "g1"), now = NINE)
        NotificationPoster.post(app, spec("d", batchGroup = "g1"), now = NINE)

        NotificationPoster.dismiss(app, NINE, listOf("a"), now = NINE)

        assertNull(batchOf(batchGroup = null))
        assertTrue(active().any { it.tag == "b-$NINE" })
        val group1 = assertNotNull(batchOf(batchGroup = "g1"))
        assertEquals("Name c, Name d", group1.notification.extras.getString(Notification.EXTRA_TEXT))
    }

    @Test
    fun `more than six doses truncates InboxStyle lines with overflow summary`() {
        for (i in 1..7) {
            NotificationPoster.post(app, spec("m$i", title = "Med $i", body = "Time to take (${i}0mg)"), now = NINE)
        }

        val batch = assertNotNull(batchOf())
        assertEquals("7 doses due", batch.notification.extras.getString(Notification.EXTRA_TITLE))
        val lines = batch.notification.extras.getCharSequenceArray(Notification.EXTRA_TEXT_LINES)!!.map { it.toString() }
        assertEquals(6, lines.size)
        assertEquals("+2 more", lines.last())
    }
}

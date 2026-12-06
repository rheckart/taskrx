package com.taskrx.mobile.data

import com.taskrx.core.domain.OccurrenceOverride
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.createReminder
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.withOverride
import com.taskrx.core.events.EventStore
import com.taskrx.mobile.USER
import com.taskrx.mobile.withFixture
import kotlin.test.Test
import kotlin.test.assertEquals
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private const val T0 = 1_780_000_000_000L
private const val DAY = 86_400_000L

@RunWith(RobolectricTestRunner::class)
class OccurrenceOverrideRepositoryTest {
    @Test
    fun `a new Reminder starts unmoved`() =
        withFixture(T0) {
            val created = reminder("t1", kind = ReminderKind.Task)
            assertEquals(emptyList(), created.overrides)
        }

    @Test
    fun `a move is stored and replicates to a peer store`() =
        withFixture(T0) {
            reminder("t1", kind = ReminderKind.Task, schedule = dailyTimes(listOf("09:00")))
            val task = container.reminders.get("t1")!!
            val from = T0 + DAY
            val to = T0 + 2 * DAY

            val moved =
                container.reminders.update(
                    "t1",
                    UpdateReminderPatch(overrides = task.overrides.withOverride(OccurrenceOverride(from, to))),
                )

            assertEquals(listOf(OccurrenceOverride(from, to)), moved.overrides)
            assertEquals(moved, container.reminders.get("t1"))

            EventStore.openInMemory(recoveryKey, "peer").use { peer ->
                peer.ingestRemoteEventsJson(container.eventStore.pendingEventsJson())
                assertEquals(listOf(OccurrenceOverride(from, to)), peer.getReminder("t1")?.overrides)
            }
        }

    @Test
    fun `a move that a notice caused preserves the notice id`() =
        withFixture(T0) {
            reminder("t1", kind = ReminderKind.Task)

            val moved =
                container.reminders.update(
                    "t1",
                    UpdateReminderPatch(overrides = listOf(OccurrenceOverride(T0 + DAY, T0 + 2 * DAY, noticeId = "notice-1"))),
                )

            assertEquals(
                listOf(OccurrenceOverride(T0 + DAY, T0 + 2 * DAY, noticeId = "notice-1")),
                moved.overrides,
            )
        }

    @Test
    fun `removing the last move clears overrides`() =
        withFixture(T0) {
            reminder("t1", kind = ReminderKind.Task)
            container.reminders.update("t1", UpdateReminderPatch(overrides = listOf(OccurrenceOverride(T0 + DAY, T0 + 2 * DAY))))

            container.reminders.update("t1", UpdateReminderPatch(overrides = emptyList()))

            assertEquals(emptyList(), container.reminders.get("t1")!!.overrides)
        }

    @Test
    fun `an edit that did not touch moves leaves them intact`() =
        withFixture(T0) {
            reminder("t1", kind = ReminderKind.Task)
            container.reminders.update("t1", UpdateReminderPatch(overrides = listOf(OccurrenceOverride(T0 + DAY, T0 + 2 * DAY))))

            container.reminders.update("t1", UpdateReminderPatch(name = "Renamed"))

            assertEquals(listOf(OccurrenceOverride(T0 + DAY, T0 + 2 * DAY)), container.reminders.get("t1")!!.overrides)
        }

    @Test
    fun `a pulled Reminder keeps its moves`() =
        withFixture(T0) {
            val remote =
                createReminder(
                    "t1",
                    USER,
                    ReminderKind.Task,
                    "From server",
                    1,
                    2,
                    overrides = listOf(OccurrenceOverride(10, 20), OccurrenceOverride(30, 40, noticeId = "n1")),
                )
            EventStore.openInMemory(recoveryKey, "peer").use { peer ->
                peer.createReminder(remote, null, T0)
                container.eventStore.ingestRemoteEventsJson(peer.pendingEventsJson())
            }

            assertEquals(remote.overrides, container.reminders.get("t1")!!.overrides)
        }
}

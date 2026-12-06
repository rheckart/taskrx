package com.taskrx.mobile.data

import com.taskrx.core.domain.PauseWindow
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.createReminder
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.events.EventStore
import com.taskrx.mobile.USER
import com.taskrx.mobile.withFixture
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertTrue
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private const val T0 = 1_780_000_000_000L
private const val DAY = 86_400_000L

@RunWith(RobolectricTestRunner::class)
class PauseRepositoryTest {
    @Test
    fun `a new Reminder is not paused`() =
        withFixture(T0) {
            val created = reminder("m1")
            assertEquals(emptyList(), created.pauses)
        }

    @Test
    fun `pausing records the window, keeps the Reminder active, and syncs to a peer store`() =
        withFixture(T0) {
            reminder("m1", schedule = dailyTimes(listOf("09:00")))
            now = T0 + 10

            val paused = container.reminders.pause("m1", from = T0 + DAY, until = T0 + 5 * DAY)

            assertEquals(listOf(PauseWindow(T0 + DAY, T0 + 5 * DAY)), paused.pauses)
            assertTrue(paused.active)
            assertEquals(paused, container.reminders.get("m1"))

            EventStore.openInMemory(recoveryKey, "peer").use { peer ->
                peer.ingestRemoteEventsJson(container.eventStore.pendingEventsJson())
                assertEquals(listOf(PauseWindow(T0 + DAY, T0 + 5 * DAY)), peer.getReminder("m1")?.pauses)
            }
        }

    @Test
    fun `an open pause has null until`() =
        withFixture(T0) {
            reminder("m1")

            val paused = container.reminders.pause("m1", from = T0, until = null)

            assertEquals(listOf(PauseWindow(T0, null)), paused.pauses)
        }

    @Test
    fun `resuming ends the running pause at this moment and keeps what it covered`() =
        withFixture(T0) {
            reminder("m1")
            container.reminders.pause("m1", from = T0, until = null)
            now = T0 + 3 * DAY

            val resumed = container.reminders.resume("m1")

            assertEquals(listOf(PauseWindow(T0, T0 + 3 * DAY)), resumed.pauses)
        }

    @Test
    fun `cancelling a pause that never started clears it cleanly`() =
        withFixture(T0) {
            reminder("m1")
            container.reminders.pause("m1", from = T0 + 5 * DAY, until = null)

            val cancelled = container.reminders.resume("m1")

            assertEquals(emptyList(), cancelled.pauses)
        }

    @Test
    fun `pausing again after a resume keeps the earlier window`() =
        withFixture(T0) {
            reminder("m1")
            container.reminders.pause("m1", from = T0, until = null)
            now = T0 + DAY
            container.reminders.resume("m1")
            now = T0 + 10 * DAY

            val again = container.reminders.pause("m1", from = now, until = null)

            assertEquals(listOf(PauseWindow(T0, T0 + DAY), PauseWindow(T0 + 10 * DAY)), again.pauses)
        }

    @Test
    fun `a second pause while one is running is refused and writes nothing`() =
        withFixture(T0) {
            reminder("m1")
            container.reminders.pause("m1", from = T0, until = null)
            val queued = pendingEventCount()

            assertFailsWith<IllegalArgumentException> { container.reminders.pause("m1", T0 + DAY, null) }

            assertEquals(queued, pendingEventCount())
            assertEquals(1, container.reminders.get("m1")!!.pauses.size)
        }

    @Test
    fun `resuming a Reminder that is not paused changes nothing about its windows`() =
        withFixture(T0) {
            reminder("m1")

            assertEquals(emptyList(), container.reminders.resume("m1").pauses)
        }

    @Test
    fun `pausing or resuming an unknown Reminder fails`() =
        withFixture(T0) {
            assertFailsWith<IllegalStateException> { container.reminders.pause("nope", T0, null) }
            assertFailsWith<IllegalStateException> { container.reminders.resume("nope") }
        }

    @Test
    fun `an edit that did not touch pauses preserves existing windows`() =
        withFixture(T0) {
            reminder("m1")
            container.reminders.pause("m1", from = T0, until = T0 + DAY)

            container.reminders.update("m1", UpdateReminderPatch(name = "Renamed"))

            assertEquals(listOf(PauseWindow(T0, T0 + DAY)), container.reminders.get("m1")!!.pauses)
        }

    @Test
    fun `a pulled Reminder event keeps its windows`() =
        withFixture(T0) {
            val remote =
                createReminder(
                    "m1",
                    USER,
                    ReminderKind.Medication,
                    "From server",
                    1,
                    2,
                    pauses = listOf(PauseWindow(10, 20), PauseWindow(30)),
                )
            EventStore.openInMemory(recoveryKey, "peer").use { peer ->
                peer.createReminder(remote, null, T0)
                container.eventStore.ingestRemoteEventsJson(peer.pendingEventsJson())
            }

            assertEquals(remote.pauses, container.reminders.get("m1")!!.pauses)
        }
}

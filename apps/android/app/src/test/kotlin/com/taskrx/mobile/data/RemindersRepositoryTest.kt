package com.taskrx.mobile.data

import com.taskrx.core.domain.IntervalTimes
import com.taskrx.core.domain.MonthlyTimes
import com.taskrx.core.domain.NoneTimes
import com.taskrx.core.domain.OnceTimes
import com.taskrx.core.domain.Priority
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.WeeklyTimes
import com.taskrx.core.domain.createReminder
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.domain.intervalTimes
import com.taskrx.core.domain.monthlyTimes
import com.taskrx.core.domain.asNeededTimes
import com.taskrx.core.domain.noneTimes
import com.taskrx.core.domain.onceTimes
import com.taskrx.core.domain.weeklyTimes
import com.taskrx.mobile.USER
import com.taskrx.mobile.withFixture
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.double
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private const val T0 = 1_780_000_000_000L

@RunWith(RobolectricTestRunner::class)
class RemindersRepositoryTest {
    @Test
    fun `create stores the Reminder and returns it in domain form`() =
        withFixture(T0) {
            val created =
                container.reminders.create(
                    CreateReminderInput(
                        id = "m1",
                        userId = USER,
                        kind = ReminderKind.Medication,
                        name = "Atorvastatin",
                        schedule = dailyTimes(listOf("09:00", "21:00")),
                        dosage = "10 mg",
                        instructions = "with food",
                        priority = Priority.High,
                        tags = listOf("heart"),
                        pillsRemaining = 30.0,
                        pillsPerDose = 0.5,
                        refillReminderDays = 5,
                        caregiverIds = listOf("c1"),
                    ),
                )

            assertEquals(
                createReminder(
                    id = "m1",
                    userId = USER,
                    kind = ReminderKind.Medication,
                    name = "Atorvastatin",
                    createdAt = T0,
                    updatedAt = T0,
                    dosage = "10 mg",
                    instructions = "with food",
                    schedule = dailyTimes(listOf("09:00", "21:00")),
                    priority = Priority.High,
                    tags = listOf("heart"),
                    pillsRemaining = 30.0,
                    pillsPerDose = 0.5,
                    refillReminderDays = 5,
                    caregiverIds = listOf("c1"),
                ),
                created,
            )
            assertEquals(created, container.reminders.get("m1"))
        }

    @Test
    fun `create mints an id when none is supplied, and defaults the optional columns`() =
        withFixture(T0) {
            val created =
                container.reminders.create(
                    CreateReminderInput(userId = USER, kind = ReminderKind.Task, name = "Call", schedule = noneTimes()),
                )

            assertEquals("id-1", created.id)
            assertEquals(Priority.Normal, created.priority)
            assertEquals(emptyList(), created.tags)
            assertEquals(emptyList(), created.caregiverIds)
            assertTrue(created.active)
        }

    @Test
    fun `every schedule variant survives the round trip through the column`() =
        withFixture(T0) {
            val schedules =
                listOf(
                    dailyTimes(listOf("08:30")),
                    intervalTimes(6, T0),
                    weeklyTimes(listOf(1, 3), listOf("07:00")),
                    monthlyTimes(listOf(1, 15, 31), listOf("07:00")),
                    onceTimes(T0 + 1000),
                    noneTimes(),
                    asNeededTimes(240),
                    asNeededTimes(90, 6),
                )
            schedules.forEachIndexed { i, schedule ->
                container.reminders.create(
                    CreateReminderInput(id = "r$i", userId = USER, kind = ReminderKind.Task, name = "n", schedule = schedule),
                )
            }

            schedules.forEachIndexed { i, schedule ->
                assertEquals(schedule, container.reminders.get("r$i")?.schedule)
            }
            // Spot-check the concrete types so a lossy codec cannot hide behind equality of `none`.
            assertTrue(container.reminders.get("r1")?.schedule is IntervalTimes)
            assertTrue(container.reminders.get("r2")?.schedule is WeeklyTimes)
            assertTrue(container.reminders.get("r3")?.schedule is MonthlyTimes)
            assertTrue(container.reminders.get("r4")?.schedule is OnceTimes)
        }

    @Test
    fun `a monthly schedule replicates between devices cleanly`() =
        withFixture(T0) {
            val sched = monthlyTimes(listOf(1, 15), listOf("09:00"))
            reminder("r1", schedule = sched)

            com.taskrx.core.events.EventStore.openInMemory(recoveryKey, "peer").use { peer ->
                peer.ingestRemoteEventsJson(container.eventStore.pendingEventsJson())
                assertEquals(sched, peer.getReminder("r1")?.schedule)
            }
        }

    @Test
    fun `list is newest first, filtered by Kind, and hides stopped Reminders unless asked`() =
        withFixture(T0) {
            reminder("old", ReminderKind.Medication, createdAt = T0 - 3000)
            reminder("mid", ReminderKind.Task, createdAt = T0 - 2000)
            reminder("new", ReminderKind.Medication, createdAt = T0 - 1000)
            container.reminders.softDelete("new")
            container.reminders.create(
                CreateReminderInput(
                    id = "other",
                    userId = "someone-else",
                    kind = ReminderKind.Medication,
                    name = "Theirs",
                    schedule = noneTimes(),
                ),
            )

            assertEquals(listOf("mid", "old"), container.reminders.list(USER).map { it.id })
            assertEquals(listOf("new", "mid", "old"), container.reminders.list(USER, includeInactive = true).map { it.id })
            assertEquals(listOf("old"), container.reminders.list(USER, ReminderKind.Medication).map { it.id })
            assertEquals(listOf("new", "old"), container.reminders.list(USER, ReminderKind.Medication, true).map { it.id })
        }

    @Test
    fun `get is null for an unknown id`() =
        withFixture(T0) {
            assertNull(container.reminders.get("nope"))
        }

    @Test
    fun `update with an absent key leaves the column, and a present null clears it`() =
        withFixture(T0) {
            reminder("m1") {
                it.copy(dosage = "10 mg", instructions = "with food", rxcui = "83367", pillsRemaining = 30.0)
            }
            now = T0 + 5000

            val renamed = container.reminders.update("m1", UpdateReminderPatch(name = "Renamed"))
            assertEquals("Renamed", renamed.name)
            assertEquals("10 mg", renamed.dosage)
            assertEquals(30.0, renamed.pillsRemaining)
            assertEquals("83367", container.reminders.getRxcui("m1"))
            assertEquals(T0 + 5000, renamed.updatedAt)

            val cleared =
                container.reminders.update(
                    "m1",
                    UpdateReminderPatch(dosage = Change.To(null), rxcui = Change.To(null), pillsRemaining = Change.To(12.0)),
                )
            assertNull(cleared.dosage)
            assertNull(container.reminders.getRxcui("m1"))
            assertEquals(12.0, cleared.pillsRemaining)
            assertEquals("with food", cleared.instructions)
        }

    @Test
    fun `update can change every field`() =
        withFixture(T0) {
            reminder("m1")

            val updated =
                container.reminders.update(
                    "m1",
                    UpdateReminderPatch(
                        schedule = dailyTimes(listOf("07:00")),
                        priority = Priority.Critical,
                        tags = listOf("a"),
                        caregiverIds = listOf("c"),
                        instructions = Change.To("x"),
                        pillsPerDose = Change.To(2.0),
                        refillReminderDays = Change.To(3),
                        active = false,
                    ),
                )

            assertEquals(dailyTimes(listOf("07:00")), updated.schedule)
            assertEquals(Priority.Critical, updated.priority)
            assertEquals(listOf("a"), updated.tags)
            assertEquals(listOf("c"), updated.caregiverIds)
            assertEquals("x", updated.instructions)
            assertEquals(2.0, updated.pillsPerDose)
            assertEquals(3, updated.refillReminderDays)
            assertEquals(false, updated.active)
        }

    @Test
    fun `update patches fields, clears nulls, and sets supply separately via PN anchor`() =
        withFixture(T0) {
            reminder("m1") { it.copy(priority = Priority.High, tags = listOf("t"), rxcui = "83367", pillsRemaining = 30.0) }
            now = T0 + 10

            val renamed = container.reminders.update("m1", UpdateReminderPatch(name = "Renamed"))
            assertEquals("Renamed", renamed.name)
            assertEquals("83367", container.reminders.getRxcui("m1"))
            assertEquals(Priority.High, renamed.priority)
            assertEquals(listOf("t"), renamed.tags)
            assertEquals(30.0, renamed.pillsRemaining)
            assertEquals(T0, renamed.createdAt)
            assertEquals(T0 + 10, renamed.updatedAt)

            // Updating name does not append a SupplySet (stays 2 events: create + field patch).
            assertEquals(2L, pendingEventCount())

            now = T0 + 20
            val supplyUpdated =
                container.reminders.update(
                    "m1",
                    UpdateReminderPatch(
                        priority = Priority.Low,
                        tags = listOf("u"),
                        caregiverIds = listOf("c"),
                        rxcui = Change.To(null),
                        pillsRemaining = Change.To(60.0),
                    ),
                )
            assertEquals(Priority.Low, supplyUpdated.priority)
            assertEquals(listOf("u"), supplyUpdated.tags)
            assertEquals(listOf("c"), supplyUpdated.caregiverIds)
            assertNull(container.reminders.getRxcui("m1"))
            assertEquals(60.0, supplyUpdated.pillsRemaining)
            // Adds both ReminderFieldUpdated + SupplySet.
            assertEquals(4L, pendingEventCount())
        }

    @Test
    fun `update of an unknown Reminder fails and writes nothing`() =
        withFixture(T0) {
            assertFailsWith<IllegalStateException> { container.reminders.update("nope", UpdateReminderPatch(name = "x")) }
            assertEquals(0L, pendingEventCount())
        }

    @Test
    fun `softDelete stops the Reminder, keeps its history, and syncs to peer stores`() =
        withFixture(T0) {
            reminder("m1")
            container.instances.create(
                CreateReminderInstanceInput(USER, "m1", ReminderKind.Medication, T0, completedAt = null),
            )
            now = T0 + 99

            container.reminders.softDelete("m1")

            val row = container.reminders.get("m1")!!
            assertEquals(false, row.active)
            assertEquals(T0 + 99, row.updatedAt)
            assertEquals(1, container.instances.list(InstanceFilter(USER)).size)

            com.taskrx.core.events.EventStore.openInMemory(recoveryKey, "peer").use { peer ->
                peer.ingestRemoteEventsJson(container.eventStore.pendingEventsJson())
                assertEquals(false, peer.getReminder("m1")?.active)
                assertEquals(1, peer.listInstances(USER, null, null, null, null, null).size)
            }
        }

    @Test
    fun `softDelete of an absent row is a no-op`() =
        withFixture(T0) {
            container.reminders.softDelete("nope")
            assertEquals(0L, pendingEventCount())
        }
}

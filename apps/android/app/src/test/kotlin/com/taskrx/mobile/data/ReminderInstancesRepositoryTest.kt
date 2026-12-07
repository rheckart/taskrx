package com.taskrx.mobile.data

import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.instanceIdFor
import com.taskrx.core.events.EventStore
import com.taskrx.mobile.USER
import com.taskrx.mobile.withFixture
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

private const val T0 = 1_780_000_000_000L

@RunWith(RobolectricTestRunner::class)
class ReminderInstancesRepositoryTest {
    private fun com.taskrx.mobile.Fixture.open(
        reminderId: String = "m1",
        scheduledTime: Long = T0,
        kind: ReminderKind = ReminderKind.Medication,
    ) = CreateReminderInstanceInput(USER, reminderId, kind, scheduledTime)

    private fun pendingEventCount(store: EventStore): Int =
        Json.parseToJsonElement(store.pendingEventsJson()).jsonArray.size

    @Test
    fun `create opens a pending Instance and records a pending encrypted event`() =
        withFixture(T0) {
            reminder("m1")

            val created = container.instances.create(open())

            assertEquals(
                ReminderInstance(
                    id = created.id,
                    reminderId = "m1",
                    userId = USER,
                    reminderKind = ReminderKind.Medication,
                    scheduledTime = T0,
                    status = InstanceStatus.Pending,
                    completedAt = null,
                    snoozedUntil = null,
                    snoozeCount = 0,
                    notes = null,
                    createdAt = T0,
                    updatedAt = T0,
                ),
                created,
            )
            assertEquals(2L, container.eventStore.pendingCount())
        }

    @Test
    fun `an Instance's id is derived from its Occurrence, so another device minting the moment writes the same row`() =
        withFixture(T0) {
            reminder("m1")

            val created = container.instances.create(open())

            assertEquals(instanceIdFor("m1", T0), created.id)
        }

    @Test
    fun `creating a moment that already has its row returns that row and writes nothing`() =
        withFixture(T0) {
            reminder("m1")
            val first = container.instances.create(open())
            container.instances.markSkipped(first.id)
            val pendingBefore = pendingEventCount(container.eventStore)
            now += 1

            val again = container.instances.create(open())

            assertEquals(first.id, again.id)
            assertEquals(InstanceStatus.Skipped, again.status)
            assertEquals(1, container.instances.allForOccurrence(USER, "m1", T0).size)
            assertEquals(pendingBefore, pendingEventCount(container.eventStore))
        }

    @Test
    fun `create can open an already settled row`() =
        withFixture(T0) {
            reminder("m1")

            val missed = container.instances.create(open().copy(status = InstanceStatus.Missed))
            val completed =
                container.instances.create(open(scheduledTime = T0 + 1).copy(status = InstanceStatus.Completed, completedAt = T0 + 5))

            assertEquals(InstanceStatus.Missed, missed.status)
            assertEquals(InstanceStatus.Completed, completed.status)
            assertEquals(T0 + 5, completed.completedAt)
            assertEquals(T0 + 5, container.instances.get(completed.id)!!.completedAt)
        }

    @Test
    fun `completing records the moment and the notes`() =
        withFixture(T0) {
            reminder("m1")
            val created = container.instances.create(open())
            now = T0 + 7

            val done = container.instances.markCompleted(created.id, completedAt = T0 + 5, notes = "with water")

            assertEquals(InstanceStatus.Completed, done.status)
            assertEquals(T0 + 5, done.completedAt)
            assertEquals("with water", done.notes)
            assertEquals(T0 + 7, done.updatedAt)
            assertEquals(T0, done.createdAt)
        }

    @Test
    fun `snoozing counts each snooze and is neither a skip nor a miss`() =
        withFixture(T0) {
            reminder("m1")
            val created = container.instances.create(open())

            val first = container.instances.markSnoozed(created.id, T0 + 600_000)
            val second = container.instances.markSnoozed(created.id, T0 + 1_200_000)

            assertEquals(InstanceStatus.Snoozed, first.status)
            assertEquals(1, first.snoozeCount)
            assertEquals(2, second.snoozeCount)
            assertEquals(T0 + 1_200_000, second.snoozedUntil)
        }

    @Test
    fun `an answer that follows a snooze clears the snooze time but keeps earlier notes`() =
        withFixture(T0) {
            reminder("m1")
            val created = container.instances.create(open())
            container.instances.markSkipped(created.id, "felt sick")
            container.instances.markSnoozed(created.id, T0 + 1)

            val back = container.instances.markCompleted(created.id, T0 + 9)

            assertNull(back.snoozedUntil)
            assertEquals("felt sick", back.notes)
            assertEquals(1, back.snoozeCount)
        }

    @Test
    fun `skipping and missing settle the row`() =
        withFixture(T0) {
            reminder("m1")
            val a = container.instances.create(open())
            val b = container.instances.create(open(scheduledTime = T0 + 1))

            assertEquals(InstanceStatus.Skipped, container.instances.markSkipped(a.id).status)
            assertEquals(InstanceStatus.Missed, container.instances.markMissed(b.id).status)
        }

    @Test
    fun `missing a snooze only takes a deferral that has run out, judged against the row as it is now`() =
        withFixture(T0) {
            reminder("m1")
            val ranOut = container.instances.create(open(scheduledTime = T0 - 5 * 3_600_000L))
            container.instances.markSnoozed(ranOut.id, snoozedUntil = T0 - 3 * 3_600_000L)
            val stillRunning = container.instances.create(open(scheduledTime = T0 + 1))
            container.instances.markSnoozed(stillRunning.id, snoozedUntil = T0 + 3_600_000L)

            assertEquals(InstanceStatus.Missed, container.instances.markMissed(ranOut.id).status)
            // A dose not yet due is not out of time, whatever its deferred moment says.
            val notDueYet = container.instances.create(open(scheduledTime = T0 + 2 * 3_600_000L))
            container.instances.markSnoozed(notDueYet.id, snoozedUntil = T0 - 3 * 3_600_000L)
            assertEquals(InstanceStatus.Snoozed, container.instances.markMissed(notDueYet.id).status)
            // A snooze made after the sweep read its snapshot is returned untouched.
            assertEquals(InstanceStatus.Snoozed, container.instances.markMissed(stillRunning.id).status)
            assertEquals(T0 + 3_600_000L, container.instances.get(stillRunning.id)!!.snoozedUntil)
        }

    @Test
    fun `undoing a skip, a snooze or a take puts the row back to pending and emits a reopen event`() =
        withFixture(T0) {
            reminder("m1")
            for ((i, answer) in listOf("skip", "snooze", "take").withIndex()) {
                val row = container.instances.create(open(scheduledTime = T0 + i))
                when (answer) {
                    "skip" -> container.instances.markSkipped(row.id, "felt sick")
                    "snooze" -> container.instances.markSnoozed(row.id, T0 + 600_000)
                    else -> container.instances.markCompleted(row.id, T0 + 5)
                }
                val beforeReopen = pendingEventCount(container.eventStore)

                val reopened = container.instances.reopen(row.id)

                assertEquals(InstanceStatus.Pending, reopened.status, answer)
                assertNull(reopened.completedAt, answer)
                assertNull(reopened.snoozedUntil, answer)
                assertEquals(beforeReopen + 1, pendingEventCount(container.eventStore), answer)
            }
        }

    @Test
    fun `an undo keeps the deferrals that happened and the note that was written`() =
        withFixture(T0) {
            reminder("m1")
            val row = container.instances.create(open())
            container.instances.markSnoozed(row.id, T0 + 600_000)
            container.instances.markSkipped(row.id, "felt sick")

            val reopened = container.instances.reopen(row.id)

            assertEquals(1, reopened.snoozeCount)
            assertEquals("felt sick", reopened.notes)
        }

    @Test
    fun `undoing a take gives the pills back in the same write, and a take then an undo leaves the bottle as it was`() =
        withFixture(T0) {
            reminder("m1") { it.copy(pillsRemaining = 30.0, pillsPerDose = 2.0) }
            val row = container.instances.create(open())

            container.instances.markCompleted(row.id, T0)
            assertEquals(28.0, container.reminders.get("m1")!!.pillsRemaining)
            container.instances.reopen(row.id)

            assertEquals(30.0, container.reminders.get("m1")!!.pillsRemaining)
        }

    @Test
    fun `undoing a skip or a snooze touches no pills`() =
        withFixture(T0) {
            reminder("m1") { it.copy(pillsRemaining = 30.0) }
            val skipped = container.instances.create(open())
            val snoozed = container.instances.create(open(scheduledTime = T0 + 1))
            container.instances.markSkipped(skipped.id)
            container.instances.markSnoozed(snoozed.id, T0 + 600_000)

            container.instances.reopen(skipped.id)
            container.instances.reopen(snoozed.id)

            assertEquals(30.0, container.reminders.get("m1")!!.pillsRemaining)
        }

    @Test
    fun `a row that is not an answer cannot be reopened, and nothing is written`() =
        withFixture(T0) {
            reminder("m1")
            val pending = container.instances.create(open())
            val missed = container.instances.create(open(scheduledTime = T0 + 1))
            container.instances.markMissed(missed.id)
            val pendingBefore = pendingEventCount(container.eventStore)

            assertFailsWith<IllegalStateException> { container.instances.reopen(pending.id) }
            assertFailsWith<IllegalStateException> { container.instances.reopen(missed.id) }
            assertFailsWith<IllegalStateException> { container.instances.reopen("nope") }
            assertEquals(pendingBefore, pendingEventCount(container.eventStore))
        }

    @Test
    fun `a status change the lifecycle forbids is refused, and writes nothing`() =
        withFixture(T0) {
            reminder("m1")
            val done = container.instances.create(open())
            container.instances.markCompleted(done.id, T0)
            val pendingBefore = pendingEventCount(container.eventStore)

            // A completed row is final until the person undoes it (ADR 0008): a later answer
            // path cannot rewrite it into a skip behind their back, and the sweep leaves it be.
            assertFailsWith<IllegalArgumentException> { container.instances.markSkipped(done.id) }
            assertEquals(InstanceStatus.Completed, container.instances.markMissed(done.id).status)
            assertEquals(InstanceStatus.Completed, container.instances.get(done.id)!!.status)
            assertEquals(pendingBefore, pendingEventCount(container.eventStore))
        }

    @Test
    fun `every row at one moment is found, answered or not, and no other moment's`() =
        withFixture(T0) {
            reminder("m1")
            val a = container.instances.create(open())
            val b = container.instances.create(open())
            container.instances.markSkipped(a.id)
            container.instances.create(open(scheduledTime = T0 + 1))

            val found = container.instances.allForOccurrence(USER, "m1", T0)

            assertEquals(setOf(a.id, b.id), found.map { it.id }.toSet())
        }

    @Test
    fun `answering an unknown Instance fails and writes nothing`() =
        withFixture(T0) {
            assertFailsWith<IllegalStateException> { container.instances.markMissed("nope") }
            assertEquals(0L, container.eventStore.pendingCount())
        }

    @Test
    fun `list filters on every axis and returns the newest moment first`() =
        withFixture(T0) {
            reminder("m1")
            reminder("t1", ReminderKind.Task)
            val a = container.instances.create(open(scheduledTime = T0 + 10))
            val b = container.instances.create(open(scheduledTime = T0 + 30))
            val c = container.instances.create(open("t1", T0 + 20, ReminderKind.Task).copy(status = InstanceStatus.Completed))
            reminder("m2") { it.copy(userId = "other") }
            container.instances.create(CreateReminderInstanceInput("other", "m2", ReminderKind.Medication, T0 + 40))

            fun ids(filter: InstanceFilter) = container.instances.let { repo -> kotlinx.coroutines.runBlocking { repo.list(filter) } }.map { it.id }

            assertEquals(listOf(b.id, c.id, a.id), ids(InstanceFilter(USER)))
            assertEquals(listOf(b.id, a.id), ids(InstanceFilter(USER, reminderId = "m1")))
            assertEquals(listOf(c.id), ids(InstanceFilter(USER, reminderKind = ReminderKind.Task)))
            assertEquals(listOf(c.id, a.id), ids(InstanceFilter(USER, until = T0 + 20)))
            assertEquals(listOf(b.id, c.id), ids(InstanceFilter(USER, since = T0 + 20)))
            assertEquals(listOf(c.id), ids(InstanceFilter(USER, status = InstanceStatus.Completed)))
            assertEquals(listOf(c.id), ids(InstanceFilter(USER, since = T0 + 20, until = T0 + 20)))
        }

    @Test
    fun `pendingThrough returns pending rows up to the instant, oldest first`() =
        withFixture(T0) {
            reminder("m1")
            val late = container.instances.create(open(scheduledTime = T0 + 20))
            val early = container.instances.create(open(scheduledTime = T0 + 10))
            container.instances.create(open(scheduledTime = T0 + 5).copy(status = InstanceStatus.Completed))
            container.instances.create(open(scheduledTime = T0 + 50))

            assertEquals(listOf(early.id, late.id), container.instances.pendingThrough(USER, T0 + 20).map { it.id })
            assertTrue(container.instances.pendingThrough("someone-else", T0 + 20).isEmpty())
        }

    @Test
    fun `findAnswerableForOccurrence finds pending and snoozed rows but not settled ones`() =
        withFixture(T0) {
            reminder("m1")
            val row = container.instances.create(open())
            assertEquals(row.id, container.instances.findAnswerableForOccurrence(USER, "m1", T0)?.id)

            container.instances.markSnoozed(row.id, T0 + 1)
            assertEquals(row.id, container.instances.findAnswerableForOccurrence(USER, "m1", T0)?.id)

            container.instances.markCompleted(row.id, T0 + 2)
            assertNull(container.instances.findAnswerableForOccurrence(USER, "m1", T0))
            assertNull(container.instances.findAnswerableForOccurrence(USER, "m1", T0 + 99))
            assertNull(container.instances.findAnswerableForOccurrence(USER, "other", T0))
        }

    @Test
    fun `findAnswerableForOccurrence also finds a missed row, so a late dose settles it and does not open a second`() =
        withFixture(T0) {
            reminder("m1")
            val row = container.instances.create(open())
            container.instances.markMissed(row.id)

            assertEquals(row.id, container.instances.findAnswerableForOccurrence(USER, "m1", T0)?.id)
        }

    @Test
    fun `lastCompletedFor is the most recently completed row, or null`() =
        withFixture(T0) {
            reminder("m1")
            assertNull(container.instances.lastCompletedFor(USER, "m1"))
            val a = container.instances.create(open(scheduledTime = T0 + 1))
            val b = container.instances.create(open(scheduledTime = T0 + 2))
            container.instances.markCompleted(a.id, T0 + 100)
            container.instances.markCompleted(b.id, T0 + 50)
            container.instances.create(open(scheduledTime = T0 + 3))

            assertEquals(a.id, container.instances.lastCompletedFor(USER, "m1")?.id)
        }

    private suspend fun com.taskrx.mobile.Fixture.pills(id: String = "m1") = container.reminders.get(id)!!.pillsRemaining

    private suspend fun com.taskrx.mobile.Fixture.bottle(remaining: Double = 30.0, perDose: Double? = null, id: String = "m1") =
        reminder(id) { it.copy(pillsRemaining = remaining, pillsPerDose = perDose) }

    @Test
    fun `taking a dose spends its pills in the local projection and emits only the answer event`() =
        withFixture(T0) {
            bottle(30.0, perDose = 2.0)
            val dose = container.instances.create(open())
            val ackIds = Json.parseToJsonElement(container.eventStore.pendingEventsJson()).jsonArray
                .map { it.jsonObject["eventId"]!!.jsonPrimitive.content }
            container.eventStore.markPushedJson(
                Json.encodeToString(kotlinx.serialization.builtins.ListSerializer(kotlinx.serialization.serializer<String>()), ackIds),
            )
            container.eventStore.setLastServerSeq(1L)
            val before = container.reminders.get("m1")!!
            now += 60_000

            container.instances.markCompleted(dose.id, T0)

            assertEquals(28.0, pills())
            // Only the OccurrenceAnswered event is queued; the CRDT PN-counter computes pillsRemaining on each peer.
            assertEquals(1L, container.eventStore.pendingCount())
            assertEquals(before.updatedAt, container.reminders.get("m1")!!.updatedAt)
        }

    @Test
    fun `changing when a dose was taken keeps it completed, spends nothing more and emits an update event`() =
        withFixture(T0) {
            bottle(30.0)
            val dose = container.instances.create(open())
            container.instances.markCompleted(dose.id, T0)
            val pendingBefore = pendingEventCount(container.eventStore)

            val changed = container.instances.changeCompletedAt(dose.id, T0 - 60_000)

            assertEquals(InstanceStatus.Completed, changed.status)
            assertEquals(T0 - 60_000, changed.completedAt)
            assertEquals(29.0, pills())
            assertEquals(pendingBefore + 1, pendingEventCount(container.eventStore))
        }

    @Test
    fun `a time taken can only be changed on a completed dose`() =
        withFixture(T0) {
            reminder("m1")
            val dose = container.instances.create(open())

            assertFailsWith<IllegalStateException> { container.instances.changeCompletedAt(dose.id, T0) }
            assertEquals(InstanceStatus.Pending, container.instances.list(InstanceFilter(USER)).single().status)
        }

    @Test
    fun `answering the same dose twice spends once`() =
        withFixture(T0) {
            bottle(30.0)
            val dose = container.instances.create(open())

            container.instances.markCompleted(dose.id, T0)
            container.instances.markCompleted(dose.id, T0 + 1)

            assertEquals(29.0, pills())
        }

    @Test
    fun `a skipped, snoozed or missed dose leaves the bottle alone`() =
        withFixture(T0) {
            bottle(30.0)
            container.instances.markSkipped(container.instances.create(open(scheduledTime = T0)).id)
            container.instances.markSnoozed(container.instances.create(open(scheduledTime = T0 + 1)).id, T0 + 900_000)
            container.instances.markMissed(container.instances.create(open(scheduledTime = T0 + 2)).id)

            assertEquals(30.0, pills())
        }

    @Test
    fun `a dose backfilled as already taken spends its pills`() =
        withFixture(T0) {
            bottle(30.0)

            container.instances.create(open().copy(status = InstanceStatus.Completed, completedAt = T0))

            assertEquals(29.0, pills())
        }

    @Test
    fun `a dose taken after a snooze spends once`() =
        withFixture(T0) {
            bottle(30.0)
            val dose = container.instances.create(open())
            container.instances.markSnoozed(dose.id, T0 + 900_000)

            container.instances.markCompleted(dose.id, T0 + 900_000)

            assertEquals(29.0, pills())
        }

    @Test
    fun `the last pill reads zero, and a dose after it does not go below`() =
        withFixture(T0) {
            bottle(1.0)
            container.instances.markCompleted(container.instances.create(open(scheduledTime = T0)).id, T0)
            container.instances.markCompleted(container.instances.create(open(scheduledTime = T0 + 1)).id, T0 + 1)

            assertEquals(0.0, pills())
        }

    @Test
    fun `a medication with no count, and a task, spend nothing`() =
        withFixture(T0) {
            reminder("m1")
            reminder("t1", ReminderKind.Task)

            container.instances.markCompleted(container.instances.create(open("m1")).id, T0)
            container.instances.markCompleted(container.instances.create(open("t1", kind = ReminderKind.Task)).id, T0)

            assertNull(pills("m1"))
        }

    @Test
    fun `remote answer event settles local pending row and applies CRDT lattice consistently`() =
        withFixture(T0) {
            bottle(30.0, perDose = 2.0)
            val row = container.instances.create(open())
            val peer = EventStore.openInMemory(container.keyStore.getOrCreateRecoveryKey(), "peer-device")
            try {
                val peerRepo = ReminderInstancesRepository(peer, clock = { T0 + 5_000 })
                peer.ingestRemoteEventsJson(container.eventStore.pendingEventsJson())
                peerRepo.markCompleted(row.id, completedAt = T0 + 5_000)

                val report = container.eventStore.ingestRemoteEventsJson(peer.pendingEventsJson())
                assertEquals(1, report.accepted)
                assertEquals(InstanceStatus.Completed, container.instances.get(row.id)!!.status)
                // Both peers see the exact same CRDT-projected supply balance.
                assertEquals(28.0, pills())
            } finally {
                peer.close()
            }
        }

    @Test
    fun `changeCompletedAt preserves explicit unitsConsumed, avoids double-deduction, and reopen refunds it`() =
        withFixture(T0) {
            bottle(30.0, perDose = 1.0)
            val dose = container.instances.create(open())
            val completed = container.instances.markCompleted(dose.id, T0, unitsConsumed = 2.5)
            assertEquals(2.5, completed.unitsConsumed)
            assertEquals(27.5, pills())

            val changed = container.instances.changeCompletedAt(dose.id, T0 - 60_000)

            assertEquals(InstanceStatus.Completed, changed.status)
            assertEquals(T0 - 60_000, changed.completedAt)
            assertEquals(2.5, changed.unitsConsumed)
            assertEquals(27.5, pills())

            // Changing reminder's pillsPerDose later does not alter the frozen 2.5 deduction.
            container.reminders.update("m1", UpdateReminderPatch(pillsPerDose = Change.To(4.0)))
            assertEquals(27.5, pills())

            // Reopening refunds the exact 2.5 consumed units and clears unitsConsumed.
            val reopened = container.instances.reopen(dose.id)
            assertNull(reopened.unitsConsumed)
            assertEquals(30.0, pills())
        }

    @Test
    fun `consumedUnitsFor extracts positive finite medication dose size only`() =
        withFixture(T0) {
            val med = reminder("m1") { it.copy(pillsPerDose = 1.5) }
            val medZero = reminder("m0") { it.copy(pillsPerDose = 0.0) }
            val medNeg = reminder("mneg") { it.copy(pillsPerDose = -2.0) }
            val medNaN = reminder("mnan") { it.copy(pillsPerDose = Double.NaN) }
            val medNull = reminder("mnull")
            val task = reminder("t1", ReminderKind.Task) { it.copy(pillsPerDose = 2.0) }

            assertEquals(1.5, consumedUnitsFor(med))
            assertNull(consumedUnitsFor(medZero))
            assertNull(consumedUnitsFor(medNeg))
            assertNull(consumedUnitsFor(medNaN))
            assertNull(consumedUnitsFor(medNull))
            assertNull(consumedUnitsFor(task))
        }
}

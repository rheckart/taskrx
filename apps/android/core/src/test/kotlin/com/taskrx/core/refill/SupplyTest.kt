package com.taskrx.core.refill

import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.ReminderKind
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

private fun spend(
    kind: ReminderKind = ReminderKind.Medication,
    from: InstanceStatus? = InstanceStatus.Pending,
    to: InstanceStatus = InstanceStatus.Completed,
    remaining: Double? = 30.0,
    perDose: Double? = null,
) = supplyAfterDose(kind, from, to, remaining, perDose)

class SupplyTest {
    @Test
    fun `a taken dose spends one pill when no dose size is set`() = assertEquals(29.0, spend())

    @Test
    fun `a taken dose spends the dose size`() = assertEquals(28.0, spend(perDose = 2.0))

    @Test
    fun `a dose size that is zero or negative falls back to one`() {
        assertEquals(29.0, spend(perDose = 0.0))
        assertEquals(29.0, spend(perDose = -3.0))
    }

    @Test
    fun `half a pill is half a pill`() = assertEquals(29.5, spend(perDose = 0.5))

    @Test
    fun `the count stops at zero`() {
        assertEquals(0.0, spend(remaining = 1.0, perDose = 2.0))
        assertEquals(0.0, spend(remaining = 0.0))
    }

    @Test
    fun `a dose that settles on the last pill reads zero`() = assertEquals(0.0, spend(remaining = 1.0))

    @Test
    fun `skipped, missed, snoozed and pending cost nothing`() {
        for (to in listOf(InstanceStatus.Skipped, InstanceStatus.Missed, InstanceStatus.Snoozed, InstanceStatus.Pending)) {
            assertNull(spend(to = to), "$to")
        }
    }

    @Test
    fun `a dose already completed does not spend again`() = assertNull(spend(from = InstanceStatus.Completed))

    @Test
    fun `a dose that starts settled spends once, from no previous status`() = assertEquals(29.0, spend(from = null))

    @Test
    fun `from a snooze, a skip or a miss into taken, it spends`() {
        for (from in listOf(InstanceStatus.Snoozed, InstanceStatus.Skipped, InstanceStatus.Missed)) {
            assertEquals(29.0, spend(from = from), "$from")
        }
    }

    @Test
    fun `a medication that tracks no supply spends nothing`() = assertNull(spend(remaining = null))

    @Test
    fun `undoing a take gives the dose back, whatever the row becomes`() {
        for (to in listOf(InstanceStatus.Pending, InstanceStatus.Skipped, InstanceStatus.Snoozed, InstanceStatus.Missed)) {
            assertEquals(31.0, spend(from = InstanceStatus.Completed, to = to), "$to")
        }
    }

    @Test
    fun `an undo gives back the dose size, as the take spent it`() {
        assertEquals(32.0, spend(from = InstanceStatus.Completed, to = InstanceStatus.Pending, perDose = 2.0))
        assertEquals(30.5, spend(from = InstanceStatus.Completed, to = InstanceStatus.Pending, perDose = 0.5))
        assertEquals(31.0, spend(from = InstanceStatus.Completed, to = InstanceStatus.Pending, perDose = 0.0))
    }

    @Test
    fun `a take then an undo leaves the bottle as it was`() {
        val taken = spend(remaining = 30.0, perDose = 2.0)!!
        assertEquals(30.0, spend(from = InstanceStatus.Completed, to = InstanceStatus.Pending, remaining = taken, perDose = 2.0))
    }

    @Test
    fun `an undo from an empty count gives a dose back, so the clamp can over-refund by up to one dose`() {
        assertEquals(0.0, spend(remaining = 0.5))
        assertEquals(1.0, spend(from = InstanceStatus.Completed, to = InstanceStatus.Pending, remaining = 0.0))
    }

    @Test
    fun `an undo costs nothing for a task or a medication that tracks no supply`() {
        assertNull(spend(kind = ReminderKind.Task, from = InstanceStatus.Completed, to = InstanceStatus.Pending))
        assertNull(spend(remaining = null, from = InstanceStatus.Completed, to = InstanceStatus.Pending))
    }

    @Test
    fun `moves between answers that are not a take touch nothing`() {
        assertNull(spend(from = InstanceStatus.Skipped, to = InstanceStatus.Pending))
        assertNull(spend(from = InstanceStatus.Snoozed, to = InstanceStatus.Pending))
    }

    @Test
    fun `a task spends nothing even if it carries a count`() = assertNull(spend(kind = ReminderKind.Task))

    private fun refill(
        kind: ReminderKind = ReminderKind.Medication,
        remaining: Double? = 4.0,
        added: Double = 30.0,
    ) = supplyAfterRefill(kind, remaining, added)

    @Test
    fun `a refill adds to the current supply`() = assertEquals(34.0, refill())

    @Test
    fun `a refill into zero, unrecorded, or negative supply starts from zero`() {
        assertEquals(30.0, refill(remaining = 0.0))
        assertEquals(30.0, refill(remaining = null))
        assertEquals(30.0, refill(remaining = -5.0))
    }

    @Test
    fun `a refill keeps fractional counts and trims floating-point dust`() {
        assertEquals(32.5, refill(remaining = 2.5, added = 30.0))
        assertEquals(12.6, refill(remaining = 2.4, added = 10.2))
    }

    @Test
    fun `a refill rejects non-positive, non-finite, overflowing, or task inputs`() {
        assertNull(refill(added = 0.0))
        assertNull(refill(added = -10.0))
        assertNull(refill(added = Double.NaN))
        assertNull(refill(added = Double.POSITIVE_INFINITY))
        assertNull(refill(remaining = Double.MAX_VALUE, added = Double.MAX_VALUE))
        assertNull(refill(kind = ReminderKind.Task, remaining = 4.0, added = 30.0))
    }
}

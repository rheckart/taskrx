package com.taskrx.core.notifications

import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.createReminder
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.schedule.ScheduledOccurrence
import com.taskrx.core.sweep.GRACE_PERIOD_MS
import java.time.ZoneOffset
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class NagTest {
    private val min = 60_000L
    private val hour = 3_600_000L
    private val scheduled = 10 * hour
    private val occurrence = ScheduledOccurrence("occ-1", "med-1", "Metformin", "500mg", scheduled)

    @Test
    fun `default policy and nagPlan produce bounded medication-only follow-ups`() {
        val policy = defaultNagPolicy()
        assertEquals(listOf(5, 15, 30), policy.offsetsMinutes)
        assertEquals(3, policy.maxNags)
        assertEquals(GRACE_PERIOD_MS, policy.gracePeriodMs)

        val expected = listOf(scheduled + 5 * min, scheduled + 15 * min, scheduled + 30 * min)
        // Exercise default args (status omitted, policy omitted)
        assertEquals(expected, nagPlan(occurrence, Tier.Medication, scheduled - hour))
        assertEquals(expected, nagPlanSlots(occurrence, Tier.Medication, scheduled - hour).map { it.fireAt })

        // Exercise explicit args
        assertEquals(
            expected,
            nagPlan(occurrence, Tier.Medication, scheduled, InstanceStatus.Pending, policy),
        )
        assertEquals(
            listOf(
                NagSlot(index = 2, total = 3, fireAt = scheduled + 15 * min),
                NagSlot(index = 3, total = 3, fireAt = scheduled + 30 * min),
            ),
            nagPlanSlots(occurrence, Tier.Medication, scheduled + 5 * min, InstanceStatus.Pending, policy),
        )

        // Task tier & non-pending statuses produce empty plans
        assertEquals(emptyList(), nagPlan(occurrence, Tier.Task, scheduled - hour))
        assertEquals(emptyList(), nagPlan(occurrence, Tier.Medication, scheduled - hour, InstanceStatus.Completed))
        assertEquals(emptyList(), nagPlan(occurrence, Tier.Medication, scheduled - hour, InstanceStatus.Skipped))
        assertEquals(emptyList(), nagPlan(occurrence, Tier.Medication, scheduled - hour, InstanceStatus.Missed))
        assertEquals(emptyList(), nagPlan(occurrence, Tier.Medication, scheduled - hour, InstanceStatus.Snoozed))

        // Strictly less than grace period
        val customPolicy = NagPolicy(offsetsMinutes = listOf(10, 120), maxNags = 2, gracePeriodMs = GRACE_PERIOD_MS)
        assertEquals(listOf(scheduled + 10 * min), nagPlan(occurrence, Tier.Medication, scheduled, policy = customPolicy))
    }

    @Test
    fun `nag notification id helpers are disjoint and parse uuid reminder ids`() {
        val uuid = "550e8400-e29b-41d4-a716-446655440000"
        val id = nagNotificationId(uuid, scheduled, 2)
        assertEquals("nag-$uuid-$scheduled-2", id)
        assertTrue(id.startsWith(NAG_ID_PREFIX))
        assertTrue(isNagNotificationId(id))
        assertFalse(isNagNotificationId(medicationNotificationId(uuid, scheduled)))
        assertEquals(ParsedNagId(uuid, scheduled, 2), parseNagNotificationId(id))
        assertNull(parseNagNotificationId("not-a-nag"))
        assertTrue(isNagForOccurrence(id, uuid, scheduled))
        assertFalse(isNagForOccurrence(id, uuid, scheduled + 1))
        assertTrue(belongsToReminder(id, uuid))
        assertFalse(belongsToReminder(id, "other"))
    }

    @Test
    fun `horizon nag helpers preserve 64-dose budget and filter answered doses`() {
        val med = createReminder(
            id = "med-1",
            userId = "u1",
            kind = ReminderKind.Medication,
            name = "Metformin",
            dosage = "500mg",
            schedule = dailyTimes(listOf("08:00", "20:00")),
            createdAt = 0,
            updatedAt = 0,
        )
        val task = createReminder(
            id = "task-1",
            userId = "u1",
            kind = ReminderKind.Task,
            name = "Call pharmacy",
            schedule = dailyTimes(listOf("09:00")),
            createdAt = 0,
            updatedAt = 0,
        )
        val base = desiredNotifications(listOf(med, task), now = 0L, zone = ZoneOffset.UTC)
        assertEquals(MAX_MEDICATION_TRIGGERS, base.count { it.tier == Tier.Medication })

        // Default args on expandHorizonNags / withHorizonNags
        val nagsOnly = expandHorizonNags(base, now = 0L)
        assertEquals(MAX_MEDICATION_TRIGGERS * 3, nagsOnly.size)
        val combined = withHorizonNags(base, now = 0L)
        assertEquals(base.size + nagsOnly.size, combined.size)
        assertEquals(
            MAX_MEDICATION_TRIGGERS,
            combined.count { it.tier == Tier.Medication && !isNagNotificationId(it.id) },
        )

        // Explicit statuses and custom policy
        val firstMed = base.first { it.tier == Tier.Medication }
        val customPolicy = NagPolicy(offsetsMinutes = listOf(5), maxNags = 1, gracePeriodMs = GRACE_PERIOD_MS)
        val statuses = mapOf((firstMed.reminderId to firstMed.scheduledTime) to InstanceStatus.Completed)
        val filteredNags = expandHorizonNags(base, now = 0L, statuses = statuses, policy = customPolicy)
        assertEquals(MAX_MEDICATION_TRIGGERS - 1, filteredNags.size)
        assertTrue(filteredNags.none { isNagForOccurrence(it.id, firstMed.reminderId, firstMed.scheduledTime) })

        val combinedFiltered = withHorizonNags(base, now = 0L, statuses = statuses, policy = customPolicy)
        assertEquals(base.size + filteredNags.size, combinedFiltered.size)

        val singleNag = nagSpec(firstMed, firstMed.scheduledTime + 5 * min, 1, 3)
        assertEquals(nagNotificationId(firstMed.reminderId, firstMed.scheduledTime, 1), singleNag.id)
        assertEquals("Reminder 1 of 3: ${firstMed.body}", singleNag.body)
    }
}

package com.taskrx.core.spacing

import com.taskrx.core.batch.BatchSlot
import com.taskrx.core.batch.batchNotificationIdForGroup
import com.taskrx.core.batch.batchSlotsWithSpacing
import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.Profile
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.domain.SpacingRule
import com.taskrx.core.domain.createReminder
import com.taskrx.core.domain.createReminderInstance
import com.taskrx.core.domain.dailyTimes
import com.taskrx.core.notifications.desiredNotificationsWithSpacing
import com.taskrx.core.notifications.dueWhileAwayWithSpacing
import com.taskrx.core.notifications.snoozeSpecWithSpacing
import com.taskrx.core.timeline.TimelineRow
import java.time.Instant
import java.time.ZoneOffset
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

class SpacingTest {
    private val t0 = Instant.parse("2026-08-06T08:00:00Z").toEpochMilli()
    private val hour = 3_600_000L

    private fun rule(
        id: String,
        a: String,
        b: String,
        gapMin: Int = 240,
        profileId: String = DEFAULT_PROFILE_ID,
        label: String? = "4h apart",
        active: Boolean = true,
    ) = SpacingRule(
        id = id,
        userId = "u1",
        profileId = profileId,
        reminderAId = a,
        reminderBId = b,
        minGapMinutes = gapMin,
        label = label,
        active = active,
        createdAt = 1_000L,
        updatedAt = 1_000L,
    )

    private fun row(
        id: String,
        name: String = id,
        at: Long = t0,
        profileId: String = DEFAULT_PROFILE_ID,
    ) = TimelineRow(id, null, name, null, ReminderKind.Medication, at, InstanceStatus.Pending, null, false, null, profileId = profileId)

    @Test
    fun `splits batch slots and derives distinct batch groups and notification ids`() {
        val rules = listOf(rule("sr-1", "a", "c"), rule("sr-2", "b", "d"), rule("sr-3", "a", "d"), rule("sr-4", "b", "c"))
        assertNull(batchGroupForReminder(DEFAULT_PROFILE_ID, "a", rules))
        assertEquals("g1", batchGroupForReminder(DEFAULT_PROFILE_ID, "c", rules))
        assertNull(batchGroupForReminder("mom", "c", rules))

        val rows = listOf(row("a"), row("b"), row("c"), row("d"))
        val slots = batchSlotsWithSpacing(rows, rules)
        assertEquals(2, slots.size)
        val group0 = slots.single { it.batchGroup == null }
        val group1 = slots.single { it.batchGroup == "g1" }
        assertEquals(setOf("a", "b"), group0.rows.map { it.reminderId }.toSet())
        assertEquals(setOf("c", "d"), group1.rows.map { it.reminderId }.toSet())

        // 2 mutually spaced doses produce no batch slot at all
        assertTrue(batchSlotsWithSpacing(listOf(row("a"), row("c")), listOf(rule("sr-1", "a", "c"))).isEmpty())

        // BatchSlot default batchGroup parameter covered
        val defaultSlot = BatchSlot(DEFAULT_PROFILE_ID, t0, listOf(row("a"), row("b")))
        assertNull(defaultSlot.batchGroup)

        val id0 = batchNotificationIdForGroup(DEFAULT_PROFILE_ID, t0, null)
        val id1 = batchNotificationIdForGroup(DEFAULT_PROFILE_ID, t0, "g1")
        assertNotEquals(id0, id1)
    }

    @Test
    fun `computes spacing status and profile-wide waits from completed instances`() {
        val medA = createReminder("a", "u1", ReminderKind.Medication, "Levothyroxine", schedule = dailyTimes(listOf("08:00")), createdAt = 0, updatedAt = 0)
        val medB = createReminder("b", "u1", ReminderKind.Medication, "Calcium", schedule = dailyTimes(listOf("08:00")), createdAt = 0, updatedAt = 0)
        val rules = listOf(rule("sr-1", "a", "b", gapMin = 240, label = "Separate by 4 hours"))
        val takenA =
            createReminderInstance(
                id = "inst-a",
                reminderId = "a",
                userId = "u1",
                reminderKind = ReminderKind.Medication,
                scheduledTime = t0,
                status = InstanceStatus.Completed,
                completedAt = t0,
                createdAt = t0,
                updatedAt = t0,
            )

        val waiting = spacingStatus("b", DEFAULT_PROFILE_ID, rules, listOf(takenA), t0 + hour)
        assertTrue(waiting.isWaiting(t0 + hour))
        assertFalse(waiting.isWaiting(t0 + 4 * hour))
        assertEquals(t0 + 4 * hour, waiting.readyAt)
        assertEquals(1, waiting.activeWaits.size)
        assertEquals("a", waiting.activeWaits.single().partnerReminderId)
        assertEquals("Separate by 4 hours", waiting.activeWaits.single().label)

        val clear = spacingStatus("a", DEFAULT_PROFILE_ID, rules, listOf(takenA), t0 + hour)
        assertFalse(clear.isWaiting(t0 + hour))
        assertNull(clear.readyAt)

        val allWaiting = spacingStatusesForProfile(listOf(medA, medB), DEFAULT_PROFILE_ID, rules, listOf(takenA), t0 + hour)
        assertEquals(listOf("b"), allWaiting.map { it.reminderId })
    }

    @Test
    fun `desired notifications, snooze specs, and due while away propagate batchGroup`() {
        val medA = createReminder("a", "u1", ReminderKind.Medication, "Thyroid", schedule = dailyTimes(listOf("08:00")), createdAt = 0, updatedAt = 0)
        val medB = createReminder("b", "u1", ReminderKind.Medication, "Calcium", schedule = dailyTimes(listOf("08:00")), createdAt = 0, updatedAt = 0)
        val profiles = listOf(Profile(DEFAULT_PROFILE_ID, "u1", "Me", true, 0, 0))
        val rules = listOf(rule("sr-1", "a", "b"))

        val defaultArgs = desiredNotificationsWithSpacing(listOf(medA, medB), profiles, rules, t0 - hour)
        assertTrue(defaultArgs.isNotEmpty())

        val explicit =
            desiredNotificationsWithSpacing(
                reminders = listOf(medA, medB),
                profiles = profiles,
                spacingRules = rules,
                now = t0 - hour,
                zone = ZoneOffset.UTC,
                answered = emptySet(),
                takings = emptyMap(),
            )
        val specA = explicit.first { it.reminderId == "a" }
        val specB = explicit.first { it.reminderId == "b" }
        assertNull(specA.batchGroup)
        assertEquals("g1", specB.batchGroup)

        val snoozeB = snoozeSpecWithSpacing(medB, profiles, rules, t0, t0 + 900_000L, t0)
        assertEquals("g1", snoozeB.batchGroup)

        val away = dueWhileAwayWithSpacing(listOf(medA, medB), rules, t0 + 600_000L, emptySet(), ZoneOffset.UTC)
        assertNull(away.single { it.reminderId == "a" }.batchGroup)
        assertEquals("g1", away.single { it.reminderId == "b" }.batchGroup)
    }
}

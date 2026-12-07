package com.taskrx.core.domain

import java.time.Instant
import java.time.ZoneId
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertTrue

private const val NOW = 1_780_000_000_000L
private const val DAY = 86_400_000L

private fun reminder(
    kind: ReminderKind = ReminderKind.Medication,
    schedule: ScheduleTimes = dailyTimes(listOf("09:00")),
    active: Boolean = true,
    pauses: List<PauseWindow> = emptyList(),
): Reminder =
    createReminder("r1", "u", kind, "Metformin", 0, 0, schedule = schedule, active = active, pauses = pauses)

class ReminderLifecycleTest {
    @Test
    fun `a stopped Reminder is stopped, whatever windows it still carries`() {
        assertEquals(ReminderPhase.Stopped, reminderPhase(reminder(active = false), NOW))
        assertEquals(
            ReminderPhase.Stopped,
            reminderPhase(reminder(active = false, pauses = listOf(PauseWindow(NOW, null))), NOW),
        )
    }

    @Test
    fun `a running window makes an active Reminder paused until it ends`() {
        val paused = reminder(pauses = listOf(PauseWindow(NOW - DAY, NOW + DAY)))

        assertIs<ReminderPhase.Paused>(reminderPhase(paused, NOW))
        assertIs<ReminderPhase.Paused>(reminderPhase(paused, NOW + DAY - 1))
        assertEquals(ReminderPhase.Active, reminderPhase(paused, NOW + DAY))
    }

    @Test
    fun `a window that has not started is a pause waiting to begin`() {
        val upcoming = reminder(pauses = listOf(PauseWindow(NOW + DAY, null)))

        assertIs<ReminderPhase.Paused>(reminderPhase(upcoming, NOW))
    }

    @Test
    fun `a finished window is not a phase any more, though the row still keeps it`() {
        val finished = reminder(pauses = listOf(PauseWindow(NOW - 2 * DAY, NOW - DAY)))

        assertEquals(ReminderPhase.Active, reminderPhase(finished, NOW))
        assertEquals(1, finished.pauses.size)
    }

    @Test
    fun `only a live scheduled medication can be paused`() {
        assertTrue(canPause(reminder()))
        assertFalse(canPause(reminder(active = false)))
        assertFalse(canPause(reminder(kind = ReminderKind.Task)))
        assertFalse(canPause(reminder(schedule = asNeededTimes(4 * 60))))
        // A Backlog medication has no moments to hold back, but pausing it is still allowed:
        // that is the same treatment the list has always given it, and it changes nothing.
        assertTrue(canPause(reminder(schedule = noneTimes())))
    }

    @Test
    fun `an active Reminder offers Pause and Stop`() {
        assertEquals(setOf(ReminderAction.Pause, ReminderAction.Stop), reminderActions(reminder(), ReminderPhase.Active))
    }

    @Test
    fun `an active Reminder with nothing to pause offers only Stop`() {
        assertEquals(
            setOf(ReminderAction.Stop),
            reminderActions(reminder(kind = ReminderKind.Task), ReminderPhase.Active),
        )
    }

    @Test
    fun `a paused Reminder offers Resume and Stop`() {
        assertEquals(
            setOf(ReminderAction.Resume, ReminderAction.Stop),
            reminderActions(reminder(), ReminderPhase.Paused(PauseWindow(NOW, null))),
        )
    }

    @Test
    fun `a stopped Reminder offers nothing`() {
        assertEquals(emptySet(), reminderActions(reminder(active = false), ReminderPhase.Stopped))
    }

    @Test
    fun `the actions can be read from the phase the Reminder is in now`() {
        val paused = reminder(pauses = listOf(PauseWindow(NOW, null)))

        assertEquals(setOf(ReminderAction.Resume, ReminderAction.Stop), reminderActions(paused, NOW))
        assertEquals(setOf(ReminderAction.Pause, ReminderAction.Stop), reminderActions(reminder(), NOW))
    }

    @Test
    fun `a finished phased course enters CourseCompleted in zone and offers only Stop`() {
        val taper =
            reminder(
                schedule = phasedTimes("2026-08-01", listOf(PhaseRule(3, listOf("09:00"), 2.0))),
            )
        val midCourse = Instant.parse("2026-08-02T12:00:00Z").toEpochMilli()
        val justAfterCourse = Instant.parse("2026-08-03T10:00:00Z").toEpochMilli()
        val ny = ZoneId.of("America/New_York")

        // In UTC, 2026-08-03 10:00Z is past 09:00 UTC -> CourseCompleted.
        assertFalse(isCourseCompleted(taper, midCourse))
        assertTrue(isCourseCompleted(taper, justAfterCourse))
        assertEquals(ReminderPhase.Active, reminderPhaseInZone(taper, midCourse))
        assertEquals(ReminderPhase.CourseCompleted, reminderPhaseInZone(taper, justAfterCourse))

        // In New York (UTC-4), 10:00Z is 06:00 EDT on Aug 3, so 09:00 EDT has not happened yet.
        assertFalse(isCourseCompleted(taper, justAfterCourse, ny))
        assertEquals(ReminderPhase.Active, reminderPhaseInZone(taper, justAfterCourse, ny))

        val laterInNy = Instant.parse("2026-08-03T14:00:00Z").toEpochMilli()
        assertTrue(isCourseCompleted(taper, laterInNy, ny))
        assertEquals(ReminderPhase.CourseCompleted, reminderPhaseInZone(taper, laterInNy, ny))
        assertEquals(setOf(ReminderAction.Stop), reminderActions(taper, ReminderPhase.CourseCompleted))

        val stopped = taper.copy(active = false)
        assertFalse(isCourseCompleted(stopped, laterInNy, ny))
        assertEquals(ReminderPhase.Stopped, reminderPhaseInZone(stopped, laterInNy, ny))

        val pausedAfterCourse = taper.copy(pauses = listOf(PauseWindow(midCourse, null)))
        assertIs<ReminderPhase.Paused>(reminderPhaseInZone(pausedAfterCourse, midCourse, ny))
    }
}
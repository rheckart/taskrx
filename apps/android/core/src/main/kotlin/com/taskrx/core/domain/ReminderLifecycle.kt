package com.taskrx.core.domain

import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import java.time.ZoneId
import uniffi.taskrx_core.canPause as ffiCanPause
import uniffi.taskrx_core.isCourseCompleted as ffiIsCourseCompleted
import uniffi.taskrx_core.reminderActions as ffiReminderActions
import uniffi.taskrx_core.reminderPhase as ffiReminderPhase
import uniffi.taskrx_core.reminderPhaseInZone as ffiReminderPhaseInZone

/** Where a Reminder is in its life, as of some instant. */
sealed interface ReminderPhase {
    /** It produces Occurrences and can be answered. */
    data object Active : ReminderPhase

    /** It has no Occurrences until [window] ends. */
    data class Paused(val window: PauseWindow) : ReminderPhase

    /** A finite [PhasedTimes] regimen whose final scheduled moment and overrides have passed. */
    data object CourseCompleted : ReminderPhase

    /** `active = false`: gone for good, its history kept (Stop). */
    data object Stopped : ReminderPhase
}

/** What a person may do to a Reminder. Editing is not a lifecycle change. */
enum class ReminderAction {
    /** Start a pause, if the Reminder has scheduled moments to hold back. */
    Pause,

    /** End a pause now, or cancel one that has not started. */
    Resume,

    /** End the Reminder for good. */
    Stop,
}

/** The phase of [reminder] at [now]. */
fun reminderPhase(reminder: Reminder, now: Long): ReminderPhase =
    ffiReminderPhase(reminder.toFfi(), now).toDomain()

/** Whether [reminder] is an active, well-formed [PhasedTimes] course with no remaining moments after [now] in [zone]. */
fun isCourseCompleted(
    reminder: Reminder,
    now: Long,
    zone: ZoneId = ZoneId.systemDefault(),
): Boolean = ffiCall { ffiIsCourseCompleted(reminder.toFfi(), now, zone.id) }

/** The phase of [reminder] at [now] in [zone], including [ReminderPhase.CourseCompleted] when a finite phased course has finished. */
fun reminderPhaseInZone(
    reminder: Reminder,
    now: Long,
    zone: ZoneId = ZoneId.systemDefault(),
): ReminderPhase = ffiCall { ffiReminderPhaseInZone(reminder.toFfi(), now, zone.id) }.toDomain()

/** Whether [reminder] has moments a pause could hold back. */
fun canPause(reminder: Reminder): Boolean = ffiCanPause(reminder.toFfi())

/** What [reminder] offers while in [phase]. */
fun reminderActions(reminder: Reminder, phase: ReminderPhase): Set<ReminderAction> =
    ffiReminderActions(reminder.toFfi(), phase.toFfi()).mapTo(LinkedHashSet()) { it.toDomain() }

/** [reminderActions] for the phase [reminder] is in at [now]. */
fun reminderActions(reminder: Reminder, now: Long): Set<ReminderAction> =
    reminderActions(reminder, reminderPhase(reminder, now))

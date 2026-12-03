package com.taskrx.core.snooze

import com.taskrx.core.internal.ffiCall
import java.time.ZoneId
import uniffi.taskrx_core.canPickATimeToday as ffiCanPickATimeToday
import uniffi.taskrx_core.rescheduleInstant as ffiRescheduleInstant
import uniffi.taskrx_core.snoozeChoicesMinutes as ffiSnoozeChoicesMinutes
import uniffi.taskrx_core.snoozeMinutesOrDefault as ffiSnoozeMinutesOrDefault
import uniffi.taskrx_core.snoozeUntil as ffiSnoozeUntil

/** The lengths the setting offers, in minutes, shortest first. */
val SNOOZE_CHOICES_MINUTES: List<Int> = ffiSnoozeChoicesMinutes()

/** What a snooze lasts until the person picks another length. */
const val DEFAULT_SNOOZE_MINUTES: Int = 15

/** The length to use given what is [stored], falling back to the default when invalid. */
fun snoozeMinutesOrDefault(stored: Int?): Int = ffiSnoozeMinutesOrDefault(stored)

/** The instant a snooze of [minutes] taken at [now] runs out. */
fun snoozeUntil(now: Long, minutes: Int): Long = ffiSnoozeUntil(now, minutes)

/** The instant for [hour]:[minute] today, in [zone], when ahead of [now]; null otherwise. */
fun rescheduleInstant(now: Long, hour: Int, minute: Int, zone: ZoneId = ZoneId.systemDefault()): Long? =
    ffiCall { ffiRescheduleInstant(now, hour.toLong(), minute.toLong(), zone.id) }

/** Whether any clock time is left to pick today. */
fun canPickATimeToday(now: Long, zone: ZoneId = ZoneId.systemDefault()): Boolean =
    ffiCall { ffiCanPickATimeToday(now, zone.id) }

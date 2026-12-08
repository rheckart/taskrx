package com.taskrx.core.schedule

import com.taskrx.core.domain.Reminder
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import java.time.ZoneId
import uniffi.taskrx_core.ScheduledOccurrence as FfiScheduledOccurrence
import uniffi.taskrx_core.effectiveZoneId as ffiEffectiveZoneId
import uniffi.taskrx_core.isValidTimezone as ffiIsValidTimezone
import uniffi.taskrx_core.latestOccurrenceBefore as ffiLatestOccurrenceBefore
import uniffi.taskrx_core.nextOccurrences as ffiNextOccurrences
import uniffi.taskrx_core.scheduledDoseUnitsAt as ffiScheduledDoseUnitsAt

/** Whether [zoneId] resolves to a valid IANA timezone in `taskrx_core`. */
fun isValidTimezone(zoneId: String): Boolean = ffiIsValidTimezone(zoneId)

/** Resolves [reminder]'s effective IANA timezone against [deviceZone], falling back safely. */
fun effectiveZoneId(
    reminder: Reminder,
    deviceZone: ZoneId = ZoneId.systemDefault(),
): String = ffiCall { ffiEffectiveZoneId(reminder.toFfi(), deviceZone.id) }

/** The C# `count` default on `NextOccurrences`. */
private const val DEFAULT_COUNT = 64

/**
 * The next [count] occurrences of [reminder] strictly after [fromMs], delegated to `taskrx_core`.
 *
 * @throws IllegalArgumentException when [count] is negative.
 */
fun nextOccurrences(
    reminder: Reminder,
    fromMs: Long,
    count: Int = DEFAULT_COUNT,
    zone: ZoneId = ZoneId.systemDefault(),
): List<ScheduledOccurrence> =
    ffiCall { ffiNextOccurrences(reminder.toFfi(), fromMs, count.toLong(), zone.id) }
        .map(FfiScheduledOccurrence::toDomain)

/** The most recent moment [reminder]'s Schedule produced strictly before [now], or null when none. */
fun latestOccurrenceBefore(
    reminder: Reminder,
    now: Long,
    zone: ZoneId = ZoneId.systemDefault(),
): ScheduledOccurrence? =
    ffiCall { ffiLatestOccurrenceBefore(reminder.toFfi(), now, zone.id) }?.toDomain()

/**
 * Resolves the scheduled dose units for [reminder] at [scheduledTime] in [zone]
 * (step dose or moved-override source step dose, falling back to `pillsPerDose`; `null` for tasks).
 */
fun scheduledDoseUnitsAt(
    reminder: Reminder,
    scheduledTime: Long,
    zone: ZoneId = ZoneId.systemDefault(),
): Double? =
    ffiCall { ffiScheduledDoseUnitsAt(reminder.toFfi(), scheduledTime, zone.id) }

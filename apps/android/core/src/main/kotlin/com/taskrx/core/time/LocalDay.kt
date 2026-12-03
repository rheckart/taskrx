package com.taskrx.core.time

import com.taskrx.core.internal.ffiCall
import java.time.ZoneId
import uniffi.taskrx_core.atClockTimeOnDayOf as ffiAtClockTimeOnDayOf
import uniffi.taskrx_core.localCalendarDaysBetween as ffiLocalCalendarDaysBetween
import uniffi.taskrx_core.localDayBounds as ffiLocalDayBounds
import uniffi.taskrx_core.takenAtOrNull as ffiTakenAtOrNull

/** Midnight to the last millisecond of a local calendar day. */
data class LocalDayBounds(val start: Long, val end: Long)

/** The local calendar day [offsetDays] from the day holding [now], delegated to `taskrx_core`. */
fun localDayBounds(
    now: Long,
    offsetDays: Int,
    zone: ZoneId = ZoneId.systemDefault(),
): LocalDayBounds =
    ffiCall { ffiLocalDayBounds(now, offsetDays, zone.id) }.let { LocalDayBounds(it.start, it.end) }

/** How many local calendar days separate the day holding [fromMs] from the day holding [toMs]. */
fun localCalendarDaysBetween(
    fromMs: Long,
    toMs: Long,
    zone: ZoneId = ZoneId.systemDefault(),
): Int = ffiCall { ffiLocalCalendarDaysBetween(fromMs, toMs, zone.id) }

/** The instant at [hour]:[minute] on the local calendar day holding [dayMs]. */
fun atClockTimeOnDayOf(dayMs: Long, hour: Int, minute: Int, zone: ZoneId = ZoneId.systemDefault()): Long =
    ffiCall { ffiAtClockTimeOnDayOf(dayMs, hour, minute, zone.id) }

/** When a dose scheduled for [scheduledTime] was taken, or null when [hour]:[minute] is ahead of [now]. */
fun takenAtOrNull(scheduledTime: Long, hour: Int, minute: Int, now: Long, zone: ZoneId = ZoneId.systemDefault()): Long? =
    ffiCall { ffiTakenAtOrNull(scheduledTime, hour, minute, now, zone.id) }

package com.taskrx.core.asneeded

import com.taskrx.core.domain.AsNeededTimes
import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.internal.toFfi
import uniffi.taskrx_core.AsNeededStatus as FfiAsNeededStatus
import uniffi.taskrx_core.AsNeededWait as FfiAsNeededWait
import uniffi.taskrx_core.asNeededIsReady as ffiAsNeededIsReady
import uniffi.taskrx_core.asNeededOf as ffiAsNeededOf
import uniffi.taskrx_core.asNeededStatus as ffiAsNeededStatus
import uniffi.taskrx_core.showsOnToday as ffiShowsOnToday
import uniffi.taskrx_core.takings as ffiTakings

/** What decides the wait. Only meaningful while [AsNeededStatus.readyAt] is still ahead. */
enum class AsNeededWait {
    /** Too soon after the last dose. */
    Gap,

    /** The most doses in 24 hours have been taken; the oldest has to leave the window. */
    Limit,
}

data class AsNeededStatus(
    val lastTakenAt: Long?,
    val takenIn24h: Int,
    val readyAt: Long?,
    val wait: AsNeededWait?,
    val openedAt: Long? = null,
) {
    /** Whether a dose is allowed at [now]. */
    fun isReady(now: Long): Boolean = ffiAsNeededIsReady(toFfi(), now)
}

private fun FfiAsNeededWait.toFfiWaitDomain(): AsNeededWait =
    when (this) {
        FfiAsNeededWait.GAP -> AsNeededWait.Gap
        FfiAsNeededWait.LIMIT -> AsNeededWait.Limit
    }

private fun AsNeededWait.toFfi(): FfiAsNeededWait =
    when (this) {
        AsNeededWait.Gap -> FfiAsNeededWait.GAP
        AsNeededWait.Limit -> FfiAsNeededWait.LIMIT
    }

private fun AsNeededStatus.toFfi(): FfiAsNeededStatus =
    FfiAsNeededStatus(lastTakenAt, takenIn24h, readyAt, wait?.toFfi(), openedAt)

private fun FfiAsNeededStatus.toDomain(): AsNeededStatus =
    AsNeededStatus(lastTakenAt, takenIn24h, readyAt, wait?.toFfiWaitDomain(), openedAt)

/** As-needed dosing readiness status at [now], delegated to `taskrx_core`. */
fun asNeededStatus(schedule: AsNeededTimes, takings: List<Long>, now: Long): AsNeededStatus =
    ffiAsNeededStatus(schedule.minGapMinutes, schedule.maxPer24h, takings, now).toDomain()

/** How long the card stays after a dose becomes allowed: one hour. */
const val AS_NEEDED_WINDOW_MS = 60 * 60_000L

/** Whether the card for this medication belongs on Today at [now]. */
fun showsOnToday(status: AsNeededStatus, now: Long): Boolean =
    ffiShowsOnToday(status.toFfi(), now)

/** The moments [reminderId]'s doses were taken, from its Instances. */
fun takings(instances: List<ReminderInstance>, reminderId: String): List<Long> =
    ffiTakings(instances.map(ReminderInstance::toFfi), reminderId)

/** The schedule if [reminder] is taken as needed. */
fun asNeededOf(reminder: Reminder): AsNeededTimes? =
    ffiAsNeededOf(reminder.toFfi())?.let { AsNeededTimes(it.minGapMinutes, it.maxPer24h) }

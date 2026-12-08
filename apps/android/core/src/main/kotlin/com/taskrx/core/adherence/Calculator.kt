package com.taskrx.core.adherence

import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toFfi
import java.time.ZoneId
import uniffi.taskrx_core.AdherenceStats as FfiAdherenceStats
import uniffi.taskrx_core.computeAdherence as ffiComputeAdherence
import uniffi.taskrx_core.computeAdherenceForProfile as ffiComputeAdherenceForProfile

data class DayAdherence(
    val date: String,
    val completed: Int,
    val total: Int,
    val percent: Double,
)

data class AdherenceStats(
    val percent: Double,
    val completed: Int,
    val missed: Int,
    val skipped: Int,
    val snoozed: Int,
    val total: Int,
    val daily: List<DayAdherence>,
)

private fun FfiAdherenceStats.toDomain(): AdherenceStats =
    AdherenceStats(
        percent = percent,
        completed = completed,
        missed = missed,
        skipped = skipped,
        snoozed = snoozed,
        total = total,
        daily = daily.map { DayAdherence(it.date, it.completed, it.total, it.percent) },
    )

/** Adherence over `[fromMs, toMs]`, grouped into local calendar days ascending via `taskrx_core`. */
fun computeAdherence(
    instances: List<ReminderInstance>,
    fromMs: Long,
    toMs: Long,
    zone: ZoneId = ZoneId.systemDefault(),
): AdherenceStats =
    ffiCall { ffiComputeAdherence(instances.map(ReminderInstance::toFfi), fromMs, toMs, zone.id) }.toDomain()

/** Adherence over `[fromMs, toMs]` scoped to [profileId] via `taskrx_core`. */
fun computeAdherenceForProfile(
    reminders: List<Reminder>,
    instances: List<ReminderInstance>,
    profileId: String,
    fromMs: Long,
    toMs: Long,
    zone: ZoneId = ZoneId.systemDefault(),
): AdherenceStats =
    ffiCall {
        ffiComputeAdherenceForProfile(
            reminders.map(Reminder::toFfi),
            instances.map(ReminderInstance::toFfi),
            profileId,
            fromMs,
            toMs,
            zone.id,
        )
    }.toDomain()

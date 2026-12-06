package com.taskrx.core.adherence

import com.taskrx.core.domain.ReminderInstance
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toFfi
import java.time.ZoneId
import uniffi.taskrx_core.computeAdherence as ffiComputeAdherence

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

/** Adherence over `[fromMs, toMs]`, grouped into local calendar days ascending via `taskrx_core`. */
fun computeAdherence(
    instances: List<ReminderInstance>,
    fromMs: Long,
    toMs: Long,
    zone: ZoneId = ZoneId.systemDefault(),
): AdherenceStats =
    ffiCall { ffiComputeAdherence(instances.map(ReminderInstance::toFfi), fromMs, toMs, zone.id) }.let { stats ->
        AdherenceStats(
            percent = stats.percent,
            completed = stats.completed,
            missed = stats.missed,
            skipped = stats.skipped,
            snoozed = stats.snoozed,
            total = stats.total,
            daily = stats.daily.map { DayAdherence(it.date, it.completed, it.total, it.percent) },
        )
    }

package com.taskrx.core.schedule

import com.taskrx.core.domain.Reminder
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import java.time.ZoneId
import uniffi.taskrx_core.ScheduledOccurrence as FfiScheduledOccurrence
import uniffi.taskrx_core.selectMedicationHorizon as ffiSelectMedicationHorizon
import uniffi.taskrx_core.selectTaskHorizon as ffiSelectTaskHorizon

/** The medication Horizon: the next [maxTotal] occurrences across all active medication reminders, soonest first. */
fun selectMedicationHorizon(
    reminders: List<Reminder>,
    fromMs: Long,
    maxTotal: Int,
    zone: ZoneId = ZoneId.systemDefault(),
): List<ScheduledOccurrence> =
    ffiCall { ffiSelectMedicationHorizon(reminders.map(Reminder::toFfi), fromMs, maxTotal.toLong(), zone.id) }
        .map(FfiScheduledOccurrence::toDomain)

/** The task Horizon: the next [maxTotal] occurrences across all active task reminders, soonest first. */
fun selectTaskHorizon(
    reminders: List<Reminder>,
    fromMs: Long,
    maxTotal: Int,
    zone: ZoneId = ZoneId.systemDefault(),
): List<ScheduledOccurrence> =
    ffiCall { ffiSelectTaskHorizon(reminders.map(Reminder::toFfi), fromMs, maxTotal.toLong(), zone.id) }
        .map(FfiScheduledOccurrence::toDomain)

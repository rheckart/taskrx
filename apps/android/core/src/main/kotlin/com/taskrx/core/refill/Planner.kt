package com.taskrx.core.refill

import com.taskrx.core.domain.Reminder
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import java.time.ZoneId
import uniffi.taskrx_core.RefillDecision as FfiRefillDecision
import uniffi.taskrx_core.planRefill as ffiPlanRefill
import uniffi.taskrx_core.refillReminderName as ffiRefillReminderName

data class PlanRefillOptions(
    val refillReminderId: String,
    val now: Long,
    val zone: ZoneId = ZoneId.systemDefault(),
)

sealed interface RefillDecision {
    data object NoRefill : RefillDecision
    data class Needed(val refillReminder: Reminder) : RefillDecision
}

/** What a Refill Reminder for [medication] is called. */
fun refillReminderName(medication: Reminder): String = ffiRefillReminderName(medication.toFfi())

/** The Refill Reminder to raise for [medication], if one is due. */
fun planRefill(medication: Reminder, options: PlanRefillOptions): RefillDecision =
    when (
        val decision =
            ffiCall {
                ffiPlanRefill(
                    medication = medication.toFfi(),
                    refillReminderId = options.refillReminderId,
                    now = options.now,
                    zoneId = options.zone.id,
                )
            }
    ) {
        FfiRefillDecision.NoRefill -> RefillDecision.NoRefill
        is FfiRefillDecision.Needed -> RefillDecision.Needed(decision.refillReminder.toDomain())
    }

package com.taskrx.core.refill

import com.taskrx.core.domain.Reminder
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import java.time.ZoneId
import uniffi.taskrx_core.FfiIdGenerator
import uniffi.taskrx_core.Reminder as FfiReminder
import uniffi.taskrx_core.reconcileRefills as ffiReconcileRefills

data class ReconcileRefillsInput(
    val medications: List<Reminder>,
    val standing: List<Reminder>,
    val now: Long,
    val mintId: () -> String,
    val zone: ZoneId = ZoneId.systemDefault(),
)

data class RefillReconciliation(
    val raise: List<Reminder>,
    val retire: List<Reminder>,
)

/** What the Backlog should gain and lose for it to agree with the projections, delegated to `taskrx_core`. */
fun reconcileRefills(input: ReconcileRefillsInput): RefillReconciliation {
    val generator =
        object : FfiIdGenerator {
            override fun nextId(): String = input.mintId()
        }
    return ffiCall {
        ffiReconcileRefills(
            medications = input.medications.map(Reminder::toFfi),
            standing = input.standing.map(Reminder::toFfi),
            now = input.now,
            idGenerator = generator,
            zoneId = input.zone.id,
        )
    }.let {
        RefillReconciliation(
            raise = it.raise.map(FfiReminder::toDomain),
            retire = it.retire.map(FfiReminder::toDomain),
        )
    }
}

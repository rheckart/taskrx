package com.taskrx.core.refill

import com.taskrx.core.domain.DEFAULT_PROFILE_ID
import com.taskrx.core.domain.Reminder
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import java.time.ZoneId
import uniffi.taskrx_core.FfiRefillProjection
import uniffi.taskrx_core.SupplyNeed as FfiSupplyNeed
import uniffi.taskrx_core.UnprojectableReason as FfiUnprojectableReason
import uniffi.taskrx_core.projectRefill as ffiProjectRefill
import uniffi.taskrx_core.projectSupplyNeeded as ffiProjectSupplyNeeded

/** The warning window used when the Reminder names none. */
const val DEFAULT_REFILL_REMINDER_DAYS: Int = 7

/** How many Occurrences ahead the projection will walk before answering "longer than I can see". */
const val REFILL_PROJECTION_MAX_OCCURRENCES: Int = 512

/** Why a Reminder has no refill projection. */
enum class UnprojectableReason(val wire: String) {
    NotAMedication("not-a-medication"),
    Stopped("stopped"),
    NoSupply("no-supply"),
    NoDoseSize("no-dose-size"),
}

sealed interface RefillProjection {
    data class Unprojectable(val reason: UnprojectableReason) : RefillProjection

    data class RefillOutlook(
        val occurrencesRemaining: Long,
        val runsOutAt: Long?,
        val daysRemaining: Int?,
        val warningWindowDays: Int,
        val needsRefill: Boolean,
    ) : RefillProjection
}

private fun FfiUnprojectableReason.toDomain(): UnprojectableReason =
    when (this) {
        FfiUnprojectableReason.NOT_A_MEDICATION -> UnprojectableReason.NotAMedication
        FfiUnprojectableReason.STOPPED -> UnprojectableReason.Stopped
        FfiUnprojectableReason.NO_SUPPLY -> UnprojectableReason.NoSupply
        FfiUnprojectableReason.NO_DOSE_SIZE -> UnprojectableReason.NoDoseSize
    }

/** Project [medication]'s remaining supply forward from [now] via `taskrx_core`. */
fun projectRefill(
    medication: Reminder,
    now: Long,
    zone: ZoneId = ZoneId.systemDefault(),
): RefillProjection =
    when (val result = ffiCall { ffiProjectRefill(medication.toFfi(), now, zone.id) }) {
        is FfiRefillProjection.Unprojectable -> RefillProjection.Unprojectable(result.reason.toDomain())
        is FfiRefillProjection.Outlook ->
            RefillProjection.RefillOutlook(
                occurrencesRemaining = result.occurrencesRemaining,
                runsOutAt = result.runsOutAt,
                daysRemaining = result.daysRemaining,
                warningWindowDays = result.warningWindowDays,
                needsRefill = result.needsRefill,
            )
    }

/** How much supply is needed for one scheduled medication over a given time window. */
data class SupplyNeed(
    val reminderId: String,
    val name: String,
    val dosage: String?,
    val occurrenceCount: Long,
    val unitsNeeded: Double,
    val pillsRemaining: Double?,
    val shortfallUnits: Double?,
    val profileId: String = DEFAULT_PROFILE_ID,
)

/**
 * Computes how much supply is needed over inclusive `[fromMs, toMs]` for every active
 * scheduled medication with at least one occurrence in the window, via `taskrx_core`.
 */
fun projectSupplyNeeded(
    reminders: List<Reminder>,
    fromMs: Long,
    toMs: Long,
    zoneId: String,
): List<SupplyNeed> =
    ffiCall { ffiProjectSupplyNeeded(reminders.map(Reminder::toFfi), fromMs, toMs, zoneId) }
        .map(FfiSupplyNeed::toDomain)

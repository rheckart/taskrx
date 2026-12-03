package com.taskrx.core.refill

import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.internal.toFfi
import uniffi.taskrx_core.supplyAfterDose as ffiSupplyAfterDose

/** The doses a bottle is drawn down by when `pillsPerDose` is not set. */
const val DEFAULT_PILLS_PER_DOSE = 1.0

/** The new `pillsRemaining` after an Instance moves [from] a status [to] another, or null when untouched. */
fun supplyAfterDose(
    kind: ReminderKind,
    from: InstanceStatus?,
    to: InstanceStatus,
    pillsRemaining: Double?,
    pillsPerDose: Double?,
): Double? = ffiSupplyAfterDose(kind.toFfi(), from?.toFfi(), to.toFfi(), pillsRemaining, pillsPerDose)

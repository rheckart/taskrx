package com.taskrx.core.notifications

import com.taskrx.core.domain.Reminder
import com.taskrx.core.domain.ReminderKind
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import uniffi.taskrx_core.entersMedicationHorizon as ffiEntersMedicationHorizon
import uniffi.taskrx_core.entersTaskHorizon as ffiEntersTaskHorizon
import uniffi.taskrx_core.tierFor as ffiTierFor

enum class Tier(val wire: String) {
    Medication("medication"),
    Task("task"),
}

/** Every Tier, in declaration order (TS `TIERS`). */
val TIERS: List<Tier> = Tier.entries

/** The Tier a Reminder of [kind] is delivered on. */
fun tierFor(kind: ReminderKind): Tier = ffiTierFor(kind.toFfi()).toDomain()

/** Whether a Reminder is eligible for the bounded medication Horizon. */
fun entersMedicationHorizon(reminder: Reminder): Boolean = ffiEntersMedicationHorizon(reminder.toFfi())

/** Whether a Reminder is eligible for the task Horizon. */
fun entersTaskHorizon(reminder: Reminder): Boolean = ffiEntersTaskHorizon(reminder.toFfi())

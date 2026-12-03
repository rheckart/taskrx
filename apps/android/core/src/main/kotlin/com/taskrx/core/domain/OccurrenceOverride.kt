package com.taskrx.core.domain

import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.parseJsonArray
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import com.taskrx.core.sweep.GRACE_PERIOD_MS
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import uniffi.taskrx_core.OccurrenceOverride as FfiOccurrenceOverride
import uniffi.taskrx_core.moveRefusalWithGrace as ffiMoveRefusalWithGrace
import uniffi.taskrx_core.overridesFromJson as ffiOverridesFromJson
import uniffi.taskrx_core.overridesToJson as ffiOverridesToJson
import uniffi.taskrx_core.withOverride as ffiWithOverride
import uniffi.taskrx_core.withoutOverride as ffiWithoutOverride

/**
 * One occurrence that moved. [from] is the moment the Schedule produced, [to] the moment it
 * now falls on, and [noticeId] the Notice that asked for it when one did.
 */
data class OccurrenceOverride(
    val from: Long,
    val to: Long,
    val noticeId: String? = null,
) {
    init {
        require(to > from) { "An occurrence can only move forward: $from to $to." }
    }
}

/** Why a move is refused, or null when it is allowed. */
sealed interface MoveRefusal {
    data object NotATask : MoveRefusal
    data object NotAfter : MoveRefusal
    data object InThePast : MoveRefusal
    data object TooLate : MoveRefusal
    data object AlreadyAnswered : MoveRefusal
    data object InProgress : MoveRefusal
    data object InAPause : MoveRefusal
}

/** Whether [reminder] may move the occurrence at [from] to [to] as of [now]. */
fun moveRefusal(
    reminder: Reminder,
    from: Long,
    to: Long,
    now: Long,
    instances: List<ReminderInstance> = emptyList(),
    gracePeriodMs: Long = GRACE_PERIOD_MS,
): MoveRefusal? =
    ffiMoveRefusalWithGrace(
        reminder = reminder.toFfi(),
        from = from,
        to = to,
        now = now,
        instances = instances.map(ReminderInstance::toFfi),
        gracePeriodMs = gracePeriodMs,
    )?.toDomain()

/** [this] with [override] added, replacing any override that moves the same moment. */
fun List<OccurrenceOverride>.withOverride(override: OccurrenceOverride): List<OccurrenceOverride> =
    ffiWithOverride(map(OccurrenceOverride::toFfi), override.toFfi()).map(FfiOccurrenceOverride::toDomain)

/** [this] without the override moving [from], if there is one. */
fun List<OccurrenceOverride>.withoutOverride(from: Long): List<OccurrenceOverride> =
    ffiWithoutOverride(map(OccurrenceOverride::toFfi), from).map(FfiOccurrenceOverride::toDomain)

fun overridesToJson(overrides: List<OccurrenceOverride>): JsonArray =
    parseJsonArray(ffiCall { ffiOverridesToJson(overrides.map(OccurrenceOverride::toFfi)) })

/** Reads [value] back, or returns an empty list for anything that is not a well-formed array of moves. */
fun overridesFromJson(value: JsonElement?): List<OccurrenceOverride> =
    ffiOverridesFromJson(value?.toString()).map(FfiOccurrenceOverride::toDomain)

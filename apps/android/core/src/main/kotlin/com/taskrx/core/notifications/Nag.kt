package com.taskrx.core.notifications

import com.taskrx.core.domain.InstanceStatus
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import com.taskrx.core.schedule.ScheduledOccurrence
import uniffi.taskrx_core.FfiOccurrenceStatus
import uniffi.taskrx_core.NotificationSpec as FfiNotificationSpec
import uniffi.taskrx_core.NagSlot as FfiNagSlot
import uniffi.taskrx_core.defaultNagPolicy as ffiDefaultNagPolicy
import uniffi.taskrx_core.expandHorizonNags as ffiExpandHorizonNags
import uniffi.taskrx_core.isNagForOccurrence as ffiIsNagForOccurrence
import uniffi.taskrx_core.isNagNotificationId as ffiIsNagNotificationId
import uniffi.taskrx_core.nagNotificationId as ffiNagNotificationId
import uniffi.taskrx_core.nagPlan as ffiNagPlan
import uniffi.taskrx_core.nagPlanSlots as ffiNagPlanSlots
import uniffi.taskrx_core.nagSpec as ffiNagSpec
import uniffi.taskrx_core.parseNagNotificationId as ffiParseNagNotificationId
import uniffi.taskrx_core.withHorizonNags as ffiWithHorizonNags

/** Deterministic prefix for nag notification IDs (`nag-{reminderId}-{scheduledTime}-{index}`). */
const val NAG_ID_PREFIX: String = "nag-"

/** Policy governing repeat-until-answered nags for unanswered Medication occurrences. */
data class NagPolicy(
    val offsetsMinutes: List<Int>,
    val maxNags: Int,
    val gracePeriodMs: Long,
)

/** Parsed components of a deterministic nag notification ID. */
data class ParsedNagId(
    val reminderId: String,
    val scheduledTime: Long,
    val index: Int,
)

/** One planned nag follow-up slot carrying its stable 1-based [index] out of [total]. */
data class NagSlot(
    val index: Int,
    val total: Int,
    val fireAt: Long,
)

/** Default nag policy: offsets `[5, 15, 30]` minutes, max 3 nags, within the 2h Grace Period. */
fun defaultNagPolicy(): NagPolicy = ffiDefaultNagPolicy().toDomain()

/** Builds the deterministic nag notification ID `nag-{reminderId}-{scheduledTime}-{index}`. */
fun nagNotificationId(reminderId: String, scheduledTime: Long, index: Int): String =
    ffiNagNotificationId(reminderId, scheduledTime, index)

/** Parses a deterministic nag notification ID, handling hyphens inside [ParsedNagId.reminderId]. */
fun parseNagNotificationId(id: String): ParsedNagId? =
    ffiParseNagNotificationId(id)?.toDomain()

/** Returns true if [id] is a well-formed nag notification ID. */
fun isNagNotificationId(id: String): Boolean = ffiIsNagNotificationId(id)

/** Returns true if [id] is a nag notification ID for ([reminderId], [scheduledTime]). */
fun isNagForOccurrence(id: String, reminderId: String, scheduledTime: Long): Boolean =
    ffiIsNagForOccurrence(id, reminderId, scheduledTime)

/** Computes canonical follow-up [NagSlot]s for an unanswered Medication occurrence. */
fun nagPlanSlots(
    occurrence: ScheduledOccurrence,
    tier: Tier,
    now: Long,
    status: InstanceStatus? = null,
    policy: NagPolicy = defaultNagPolicy(),
): List<NagSlot> =
    ffiNagPlanSlots(
        occurrence = occurrence.toFfi(),
        status = status?.toFfi(),
        tier = tier.toFfi(),
        now = now,
        policy = policy.toFfi(),
    ).map(FfiNagSlot::toDomain)

/**
 * Computes follow-up nag timestamps (epoch ms) for an unanswered Medication occurrence.
 * Strictly Medication-tier only; returns empty for tasks or answered/snoozed occurrences.
 * Nag firing never mutates occurrence status (`Pending` stays `Pending`).
 */
fun nagPlan(
    occurrence: ScheduledOccurrence,
    tier: Tier,
    now: Long,
    status: InstanceStatus? = null,
    policy: NagPolicy = defaultNagPolicy(),
): List<Long> =
    ffiNagPlan(
        occurrence = occurrence.toFfi(),
        status = status?.toFfi(),
        tier = tier.toFfi(),
        now = now,
        policy = policy.toFfi(),
    )

/** Builds a Medication-tier nag [NotificationSpec] from a base occurrence spec. */
fun nagSpec(base: NotificationSpec, fireAt: Long, index: Int, total: Int): NotificationSpec =
    ffiNagSpec(base.toFfi(), fireAt, index, total).toDomain()

private fun Map<Pair<String, Long>, InstanceStatus>.toFfiStatuses(): List<FfiOccurrenceStatus> =
    entries.map { (key, status) ->
        FfiOccurrenceStatus(
            reminderId = key.first,
            scheduledTime = key.second,
            status = status.toFfi(),
        )
    }

/**
 * Expands nag [NotificationSpec]s only for scheduled Medication occurrences already present in
 * [horizonSpecs], never shrinking the 64-dose Medication Horizon.
 */
fun expandHorizonNags(
    horizonSpecs: List<NotificationSpec>,
    now: Long,
    statuses: Map<Pair<String, Long>, InstanceStatus> = emptyMap(),
    policy: NagPolicy = defaultNagPolicy(),
): List<NotificationSpec> =
    ffiExpandHorizonNags(
        horizonSpecs = horizonSpecs.map(NotificationSpec::toFfi),
        statuses = statuses.toFfiStatuses(),
        now = now,
        policy = policy.toFfi(),
    ).map(FfiNotificationSpec::toDomain)

/**
 * Returns [horizonSpecs] intact followed by their expanded Medication-tier nag specs,
 * guaranteeing the 64-dose Medication Horizon budget is never reduced.
 */
fun withHorizonNags(
    horizonSpecs: List<NotificationSpec>,
    now: Long,
    statuses: Map<Pair<String, Long>, InstanceStatus> = emptyMap(),
    policy: NagPolicy = defaultNagPolicy(),
): List<NotificationSpec> =
    ffiWithHorizonNags(
        horizonSpecs = horizonSpecs.map(NotificationSpec::toFfi),
        statuses = statuses.toFfiStatuses(),
        now = now,
        policy = policy.toFfi(),
    ).map(FfiNotificationSpec::toDomain)

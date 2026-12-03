package com.taskrx.core.notifications

import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import uniffi.taskrx_core.NotificationSpec as FfiNotificationSpec
import uniffi.taskrx_core.Tier as FfiTier
import uniffi.taskrx_core.planReschedule as ffiPlanReschedule
import uniffi.taskrx_core.rearmCauseOf as ffiRearmCauseOf
import uniffi.taskrx_core.snoozesToRearm as ffiSnoozesToRearm
import uniffi.taskrx_core.tiersToRearm as ffiTiersToRearm

data class ArmedNotification(
    val id: String,
    val tier: Tier,
    val degraded: Boolean = false,
)

data class ReschedulePlan(
    val cancel: List<String>,
    val create: List<NotificationSpec>,
)

fun planReschedule(
    desired: List<NotificationSpec>,
    armed: List<ArmedNotification>,
    exactAllowed: Boolean,
    rearm: Set<Tier> = emptySet(),
): ReschedulePlan =
    ffiPlanReschedule(
        desired = desired.map(NotificationSpec::toFfi),
        armed = armed.map(ArmedNotification::toFfi),
        exactAllowed = exactAllowed,
        rearm = rearm.map(Tier::toFfi),
    ).let {
        ReschedulePlan(cancel = it.cancel, create = it.create.map(FfiNotificationSpec::toDomain))
    }

enum class RearmCause {
    Boot,
    PackageReplaced,
    TimeChanged,
    ExactAlarmPermissionChanged,
}

fun rearmCauseOf(action: String?): RearmCause? = ffiRearmCauseOf(action)?.toDomain()

fun tiersToRearm(cause: RearmCause): Set<Tier> =
    ffiTiersToRearm(cause.toFfi()).mapTo(LinkedHashSet(), FfiTier::toDomain)

fun snoozesToRearm(stored: List<NotificationSpec>, cause: RearmCause, now: Long): List<NotificationSpec> =
    ffiSnoozesToRearm(stored.map(NotificationSpec::toFfi), cause.toFfi(), now).map(FfiNotificationSpec::toDomain)

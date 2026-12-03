package com.taskrx.core.notifications

import com.taskrx.core.domain.Reminder
import com.taskrx.core.internal.ffiCall
import com.taskrx.core.internal.toDomain
import com.taskrx.core.internal.toFfi
import java.time.ZoneId
import uniffi.taskrx_core.FfiOccurrenceKey
import uniffi.taskrx_core.NotificationSpec as FfiNotificationSpec
import uniffi.taskrx_core.dueWhileAway as ffiDueWhileAway

/** Doses that came due while the phone was off inside the Grace Period, oldest first. */
fun dueWhileAway(
    reminders: List<Reminder>,
    now: Long,
    handled: Set<Pair<String, Long>>,
    zone: ZoneId,
): List<NotificationSpec> =
    ffiCall {
        ffiDueWhileAway(
            reminders = reminders.map(Reminder::toFfi),
            now = now,
            handled = handled.map { FfiOccurrenceKey(it.first, it.second) },
            zoneId = zone.id,
        )
    }.map(FfiNotificationSpec::toDomain)

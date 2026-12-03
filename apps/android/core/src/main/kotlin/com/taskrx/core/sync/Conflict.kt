package com.taskrx.core.sync

import com.taskrx.core.domain.StatusTracked
import com.taskrx.core.domain.Timestamped
import com.taskrx.core.internal.toFfi
import uniffi.taskrx_core.ConflictInstanceFields
import uniffi.taskrx_core.ConflictTimestamp
import uniffi.taskrx_core.shouldApplyRemoteReminderInstance as ffiShouldApplyRemoteReminderInstance
import uniffi.taskrx_core.shouldApplyRemoteTimestamped as ffiShouldApplyRemoteTimestamped

/** What the Reminder rule reads: a `Reminder` is one, and so is a bare timestamp row. */
typealias ReminderWithTimestamps = Timestamped

/** What the Instance rule reads: the timestamp and the status. */
typealias ReminderInstanceWithConflictFields = StatusTracked

/** Decide whether an incoming remote reminder (or notice / watched source) should overwrite the local row. */
fun shouldApplyRemoteReminder(
    local: ReminderWithTimestamps?,
    remote: ReminderWithTimestamps,
    localHasUnpushedChange: Boolean = false,
): Boolean =
    ffiShouldApplyRemoteTimestamped(
        local = local?.let { ConflictTimestamp(it.updatedAt) },
        remote = ConflictTimestamp(remote.updatedAt),
        localHasUnpushedChange = localHasUnpushedChange,
    )

/** Decide whether an incoming remote instance should overwrite the local row. */
fun shouldApplyRemoteReminderInstance(
    local: ReminderInstanceWithConflictFields?,
    remote: ReminderInstanceWithConflictFields,
    localHasUnpushedChange: Boolean = false,
): Boolean =
    ffiShouldApplyRemoteReminderInstance(
        local = local?.let { ConflictInstanceFields(it.updatedAt, it.status.toFfi()) },
        remote = ConflictInstanceFields(remote.updatedAt, remote.status.toFfi()),
        localHasUnpushedChange = localHasUnpushedChange,
    )

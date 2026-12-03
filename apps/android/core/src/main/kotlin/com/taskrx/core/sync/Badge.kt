package com.taskrx.core.sync

import uniffi.taskrx_core.SyncBadge as FfiSyncBadge
import uniffi.taskrx_core.SyncWorkerStatus as FfiSyncWorkerStatus
import uniffi.taskrx_core.syncBadge as ffiSyncBadge

/** What the push worker last did. */
enum class SyncWorkerStatus { Idle, Syncing, Error, Offline }

enum class SyncBadge { Synced, Pending, Syncing, Offline, Error }

private fun SyncWorkerStatus.toFfi(): FfiSyncWorkerStatus =
    when (this) {
        SyncWorkerStatus.Idle -> FfiSyncWorkerStatus.IDLE
        SyncWorkerStatus.Syncing -> FfiSyncWorkerStatus.SYNCING
        SyncWorkerStatus.Error -> FfiSyncWorkerStatus.ERROR
        SyncWorkerStatus.Offline -> FfiSyncWorkerStatus.OFFLINE
    }

private fun FfiSyncBadge.toDomain(): SyncBadge =
    when (this) {
        FfiSyncBadge.SYNCED -> SyncBadge.Synced
        FfiSyncBadge.PENDING -> SyncBadge.Pending
        FfiSyncBadge.SYNCING -> SyncBadge.Syncing
        FfiSyncBadge.OFFLINE -> SyncBadge.Offline
        FfiSyncBadge.ERROR -> SyncBadge.Error
    }

/** The badge for the current moment, delegated to `taskrx_core`. */
fun syncBadge(
    signedIn: Boolean,
    connected: Boolean?,
    worker: SyncWorkerStatus,
    hasPending: Boolean,
    hasStuck: Boolean,
): SyncBadge = ffiSyncBadge(signedIn, connected, worker.toFfi(), hasPending, hasStuck).toDomain()

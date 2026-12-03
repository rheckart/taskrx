//! What the header's sync badge shows. Kotlin: `core/sync/Badge.kt`.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum SyncWorkerStatus {
    Idle,
    Syncing,
    Error,
    Offline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum SyncBadge {
    Synced,
    Pending,
    Syncing,
    Offline,
    Error,
}

pub fn sync_badge(
    signed_in: bool,
    connected: Option<bool>,
    worker: SyncWorkerStatus,
    has_pending: bool,
    has_stuck: bool,
) -> SyncBadge {
    if !signed_in || connected == Some(false) || worker == SyncWorkerStatus::Offline {
        SyncBadge::Offline
    } else if worker == SyncWorkerStatus::Syncing {
        SyncBadge::Syncing
    } else if has_stuck {
        SyncBadge::Error
    } else if has_pending {
        SyncBadge::Pending
    } else if worker == SyncWorkerStatus::Error {
        SyncBadge::Error
    } else {
        SyncBadge::Synced
    }
}

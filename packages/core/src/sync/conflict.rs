//! Pure sync-conflict decisions when applying a remote pull locally.
//! Kotlin: `core/sync/Conflict.kt`.

use crate::domain::{InstanceStatus, Notice, Reminder, ReminderInstance, WatchedSource};

pub trait Timestamped {
    fn updated_at(&self) -> i64;
}

pub trait StatusTracked: Timestamped {
    fn status(&self) -> InstanceStatus;
}

impl Timestamped for Reminder {
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
}

impl Timestamped for Notice {
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
}

impl Timestamped for WatchedSource {
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
}

impl Timestamped for ReminderInstance {
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
}

impl StatusTracked for ReminderInstance {
    fn status(&self) -> InstanceStatus {
        self.status
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct ConflictTimestamp {
    pub updated_at: i64,
}

impl Timestamped for ConflictTimestamp {
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct ConflictInstanceFields {
    pub updated_at: i64,
    pub status: InstanceStatus,
}

impl Timestamped for ConflictInstanceFields {
    fn updated_at(&self) -> i64 {
        self.updated_at
    }
}

impl StatusTracked for ConflictInstanceFields {
    fn status(&self) -> InstanceStatus {
        self.status
    }
}

pub fn should_apply_remote_reminder<T: Timestamped>(
    local: Option<&T>,
    remote: &T,
    local_has_unpushed_change: bool,
) -> bool {
    let Some(local) = local else {
        return true;
    };
    if local_has_unpushed_change {
        return false;
    }
    remote.updated_at() > local.updated_at()
}

pub fn should_apply_remote_reminder_instance<T: StatusTracked>(
    local: Option<&T>,
    remote: &T,
    local_has_unpushed_change: bool,
) -> bool {
    let Some(local) = local else {
        return true;
    };
    if local_has_unpushed_change {
        return false;
    }
    if local.status() == InstanceStatus::Completed {
        return remote.status() == InstanceStatus::Pending
            && remote.updated_at() > local.updated_at();
    }
    if remote.status() == InstanceStatus::Completed {
        return true;
    }
    if local.status() == InstanceStatus::Missed
        && matches!(
            remote.status(),
            InstanceStatus::Skipped | InstanceStatus::Snoozed
        )
    {
        return true;
    }
    remote.updated_at() > local.updated_at()
}

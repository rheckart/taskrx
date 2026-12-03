//! Pure exact-alarm and notification permission state derivation.
//! Kotlin: `core/notifications/PermissionState.kt`.

pub const ANDROID_ALARM_NOT_SUPPORTED: i32 = -1;
pub const ANDROID_ALARM_DISABLED: i32 = 0;
pub const ANDROID_ALARM_ENABLED: i32 = 1;

pub const NOTIFICATION_AUTH_NOT_DETERMINED: i32 = -1;
pub const NOTIFICATION_AUTH_DENIED: i32 = 0;
pub const NOTIFICATION_AUTH_AUTHORIZED: i32 = 1;
pub const NOTIFICATION_AUTH_PROVISIONAL: i32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum PermissionStatus {
    Authorized,
    Denied,
    Partial,
    Undetermined,
}

impl PermissionStatus {
    pub fn wire(self) -> &'static str {
        match self {
            Self::Authorized => "authorized",
            Self::Denied => "denied",
            Self::Partial => "partial",
            Self::Undetermined => "undetermined",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct PermissionSnapshotInput {
    pub notification_authorization: i32,
    pub android_alarm: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct PermissionSnapshot {
    pub status: PermissionStatus,
    pub notification_granted: bool,
    pub exact_alarm_granted: bool,
}

/// True when the app is permitted to schedule exact alarms.
pub fn is_exact_alarm_granted(alarm: Option<i32>) -> bool {
    match alarm {
        None => true,
        Some(a) => a != ANDROID_ALARM_DISABLED,
    }
}

/// Derives the normalized permission state from raw platform numeric values.
pub fn derive_permission_status(input: PermissionSnapshotInput) -> PermissionSnapshot {
    let exact_alarm_granted = is_exact_alarm_granted(input.android_alarm);
    let notification_granted = input.notification_authorization == NOTIFICATION_AUTH_AUTHORIZED
        || input.notification_authorization == NOTIFICATION_AUTH_PROVISIONAL;

    let status = if notification_granted {
        if exact_alarm_granted {
            PermissionStatus::Authorized
        } else {
            PermissionStatus::Partial
        }
    } else if input.notification_authorization == NOTIFICATION_AUTH_DENIED {
        PermissionStatus::Denied
    } else {
        PermissionStatus::Undetermined
    };

    PermissionSnapshot {
        status,
        notification_granted,
        exact_alarm_granted,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum PermissionRemedy {
    Request,
    NotificationSettings,
    AlarmSettings,
}

impl PermissionRemedy {
    pub fn wire(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::NotificationSettings => "notification-settings",
            Self::AlarmSettings => "alarm-settings",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum PermissionSeverity {
    Blocking,
    Degraded,
}

impl PermissionSeverity {
    pub fn wire(self) -> &'static str {
        match self {
            Self::Blocking => "blocking",
            Self::Degraded => "degraded",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PermissionGap {
    pub severity: PermissionSeverity,
    pub title: String,
    pub body: String,
    pub remedy: PermissionRemedy,
    pub remedy_label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct PermissionGateInput {
    pub snapshot: PermissionSnapshot,
    pub asked: bool,
}

/// Whether to show the OS notification prompt now.
pub fn should_request_notification_permission(input: &PermissionGateInput) -> bool {
    input.snapshot.status == PermissionStatus::Undetermined && !input.asked
}

/// What to tell the person when held permissions mean a reminder cannot arrive on time.
pub fn derive_permission_gap(input: &PermissionGateInput) -> Option<PermissionGap> {
    let snapshot = input.snapshot;

    if snapshot.status == PermissionStatus::Denied {
        return Some(PermissionGap {
            severity: PermissionSeverity::Blocking,
            title: "Reminders are turned off".to_string(),
            body: "Notifications are switched off for this app, so every reminder it posts is discarded. Doses and tasks are still scheduled, and none of them will reach you.".to_string(),
            remedy: PermissionRemedy::NotificationSettings,
            remedy_label: "Open notification settings".to_string(),
        });
    }

    if snapshot.status == PermissionStatus::Undetermined {
        if !input.asked {
            return None;
        }
        return Some(PermissionGap {
            severity: PermissionSeverity::Blocking,
            title: "Reminders are turned off".to_string(),
            body: "Notifications have not been allowed yet, so nothing this app schedules will reach you.".to_string(),
            remedy: PermissionRemedy::Request,
            remedy_label: "Allow notifications".to_string(),
        });
    }

    if !snapshot.exact_alarm_granted {
        return Some(PermissionGap {
            severity: PermissionSeverity::Degraded,
            title: "Reminders may arrive late".to_string(),
            body: "Exact alarms are turned off for this app, so a reminder can be held back by the system until the phone is next awake. It will still arrive.".to_string(),
            remedy: PermissionRemedy::AlarmSettings,
            remedy_label: "Open alarm settings".to_string(),
        });
    }

    None
}

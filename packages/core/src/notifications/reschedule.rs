//! The reschedule diff: "diff, don't rebuild". Kotlin: `core/notifications/Reschedule.kt`.

use std::collections::{HashMap, HashSet};

use super::delivery::{NotificationSpec, SNOOZE_ID_PREFIX};
use super::tier::Tier;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ArmedNotification {
    pub id: String,
    pub tier: Tier,
    pub degraded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReschedulePlan {
    pub cancel: Vec<String>,
    pub create: Vec<NotificationSpec>,
}

pub fn plan_reschedule(
    desired: &[NotificationSpec],
    armed: &[ArmedNotification],
    exact_allowed: bool,
    rearm: &HashSet<Tier>,
) -> ReschedulePlan {
    let desired_ids: HashSet<&str> = desired.iter().map(|s| s.id.as_str()).collect();
    let cancel: Vec<String> = armed
        .iter()
        .map(|a| &a.id)
        .filter(|id| !desired_ids.contains(id.as_str()) && !id.starts_with(SNOOZE_ID_PREFIX))
        .cloned()
        .collect();

    let armed_by_id: HashMap<&str, &ArmedNotification> =
        armed.iter().map(|a| (a.id.as_str(), a)).collect();
    let create: Vec<NotificationSpec> = desired
        .iter()
        .filter(|spec| {
            let Some(current) = armed_by_id.get(spec.id.as_str()) else {
                return true;
            };
            rearm.contains(&current.tier)
                || (current.degraded && exact_allowed && spec.tier == Tier::Medication)
                || (!current.degraded && !exact_allowed && spec.tier == Tier::Medication)
        })
        .cloned()
        .collect();

    ReschedulePlan { cancel, create }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum RearmCause {
    Boot,
    PackageReplaced,
    TimeChanged,
    ExactAlarmPermissionChanged,
}

pub fn rearm_cause_of(action: Option<&str>) -> Option<RearmCause> {
    match action {
        Some("android.intent.action.BOOT_COMPLETED") => Some(RearmCause::Boot),
        Some("android.intent.action.MY_PACKAGE_REPLACED") => Some(RearmCause::PackageReplaced),
        Some("android.intent.action.TIME_SET" | "android.intent.action.TIMEZONE_CHANGED") => {
            Some(RearmCause::TimeChanged)
        }
        Some("android.app.action.SCHEDULE_EXACT_ALARM_PERMISSION_STATE_CHANGED") => {
            Some(RearmCause::ExactAlarmPermissionChanged)
        }
        _ => None,
    }
}

pub fn tiers_to_rearm(cause: RearmCause) -> HashSet<Tier> {
    match cause {
        RearmCause::Boot | RearmCause::PackageReplaced => HashSet::from([Tier::Medication]),
        RearmCause::TimeChanged => HashSet::from([Tier::Medication, Tier::Task]),
        RearmCause::ExactAlarmPermissionChanged => HashSet::new(),
    }
}

pub fn snoozes_to_rearm(
    stored: &[NotificationSpec],
    cause: RearmCause,
    now: i64,
) -> Vec<NotificationSpec> {
    let lost = tiers_to_rearm(cause);
    stored
        .iter()
        .filter(|s| lost.contains(&s.tier) && s.fire_at > now)
        .cloned()
        .collect()
}

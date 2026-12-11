//! How each Tier is delivered, and the identity of every notification the app arms.
//! Kotlin: `core/notifications/Delivery.kt`.

use std::collections::{HashMap, HashSet};

use jiff::tz::TimeZone;

use crate::asneeded::as_needed_status;
use crate::domain::{
    DEFAULT_PROFILE_ID, DEFAULT_PROFILE_NAME, Profile, Reminder, ReminderKind, ScheduleTimes,
    SpacingRule, normalize_profile_id,
};
use crate::schedule::{ScheduledOccurrence, select_medication_horizon, select_task_horizon};
use crate::spacing::{batch_group_for_reminder, batch_group_map};

use super::nag::NAG_ID_PREFIX;
use super::tier::{Tier, tier_for};

pub const MEDICATION_CHANNEL_ID: &str = "medication_reminders";
pub const MEDICATION_CHANNEL_NAME: &str = "Medication Reminders";
pub const TASK_CHANNEL_ID: &str = "task_reminders";
pub const TASK_CHANNEL_NAME: &str = "Task Reminders";

pub const MAX_MEDICATION_TRIGGERS: usize = 64;
pub const MAX_TASK_TRIGGERS: usize = 32;

pub const TASK_ID_PREFIX: &str = "task-";
pub const SNOOZE_ID_PREFIX: &str = "snooze-";
pub const READY_ID_PREFIX: &str = "ready-";

pub fn medication_notification_id(reminder_id: &str, scheduled_time: i64) -> String {
    format!("{reminder_id}-{scheduled_time}")
}

pub fn task_id_prefix_for(reminder_id: &str) -> String {
    format!("{TASK_ID_PREFIX}{reminder_id}-")
}

pub fn task_notification_id(reminder_id: &str, scheduled_time: i64) -> String {
    format!("{}{scheduled_time}", task_id_prefix_for(reminder_id))
}

pub fn snooze_notification_id(
    reminder_id: &str,
    scheduled_time: i64,
    snooze_until: i64,
) -> String {
    format!(
        "{SNOOZE_ID_PREFIX}{}-{snooze_until}",
        medication_notification_id(reminder_id, scheduled_time)
    )
}

pub fn ready_notification_id(reminder_id: &str, ready_at: i64) -> String {
    format!("{READY_ID_PREFIX}{reminder_id}-{ready_at}")
}

pub fn belongs_to_reminder(id: &str, reminder_id: &str) -> bool {
    id.starts_with(&format!("{reminder_id}-"))
        || id.starts_with(&task_id_prefix_for(reminder_id))
        || id.starts_with(&format!("{SNOOZE_ID_PREFIX}{reminder_id}-"))
        || id.starts_with(&format!("{READY_ID_PREFIX}{reminder_id}-"))
        || id.starts_with(&format!("{NAG_ID_PREFIX}{reminder_id}-"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum Mechanism {
    AlarmClock,
    WorkRequest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum ChannelImportance {
    High,
    Default,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TierDelivery {
    pub channel_id: String,
    pub channel_name: String,
    pub importance: ChannelImportance,
    pub mechanism: Mechanism,
}

pub fn delivery_for(tier: Tier) -> TierDelivery {
    match tier {
        Tier::Medication => TierDelivery {
            channel_id: MEDICATION_CHANNEL_ID.to_string(),
            channel_name: MEDICATION_CHANNEL_NAME.to_string(),
            importance: ChannelImportance::High,
            mechanism: Mechanism::AlarmClock,
        },
        Tier::Task => TierDelivery {
            channel_id: TASK_CHANNEL_ID.to_string(),
            channel_name: TASK_CHANNEL_NAME.to_string(),
            importance: ChannelImportance::Default,
            mechanism: Mechanism::WorkRequest,
        },
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotificationSpec {
    pub id: String,
    pub tier: Tier,
    pub fire_at: i64,
    pub title: String,
    pub body: String,
    pub reminder_id: String,
    pub profile_id: String,
    pub scheduled_time: i64,
    pub snoozed: bool,
    pub as_needed: bool,
    /// Deterministic shade batch group matching `batch_slots_with_spacing` (ADR 0024).
    /// `None` for the default group (or non-batched notifications like tasks/as-needed);
    /// `Some("g1")` etc. when split apart by an active `SpacingRule`.
    pub batch_group: Option<String>,
}

fn dosage_label(dosage: Option<&str>) -> String {
    match dosage {
        Some(d) => format!(" ({d})"),
        None => String::new(),
    }
}

pub fn medication_spec(occurrence: &ScheduledOccurrence) -> NotificationSpec {
    NotificationSpec {
        id: medication_notification_id(&occurrence.reminder_id, occurrence.fire_at),
        tier: Tier::Medication,
        fire_at: occurrence.fire_at,
        title: occurrence.name.clone(),
        body: format!("Time to take{}", dosage_label(occurrence.dosage.as_deref())),
        reminder_id: occurrence.reminder_id.clone(),
        profile_id: occurrence.profile_id.clone(),
        scheduled_time: occurrence.fire_at,
        snoozed: false,
        as_needed: false,
        batch_group: None,
    }
}

pub fn task_spec(occurrence: &ScheduledOccurrence) -> NotificationSpec {
    NotificationSpec {
        id: task_notification_id(&occurrence.reminder_id, occurrence.fire_at),
        tier: Tier::Task,
        fire_at: occurrence.fire_at,
        title: occurrence.name.clone(),
        body: "Time to do it".to_string(),
        reminder_id: occurrence.reminder_id.clone(),
        profile_id: occurrence.profile_id.clone(),
        scheduled_time: occurrence.fire_at,
        snoozed: false,
        as_needed: false,
        batch_group: None,
    }
}

pub fn as_needed_ready_spec(reminder: &Reminder, ready_at: i64) -> NotificationSpec {
    NotificationSpec {
        id: ready_notification_id(&reminder.id, ready_at),
        tier: Tier::Medication,
        fire_at: ready_at,
        title: reminder.name.clone(),
        body: format!(
            "You can take another dose{}",
            dosage_label(reminder.dosage.as_deref())
        ),
        reminder_id: reminder.id.clone(),
        profile_id: reminder.profile_id.clone(),
        scheduled_time: ready_at,
        snoozed: false,
        as_needed: true,
        batch_group: None,
    }
}

pub fn snooze_spec(
    reminder: &Reminder,
    scheduled_time: i64,
    snooze_until: i64,
    now: i64,
) -> NotificationSpec {
    let rounded = (((snooze_until - now) as f64 / 60_000.0) + 0.5).floor() as i64;
    let minutes = rounded.max(1);
    NotificationSpec {
        id: snooze_notification_id(&reminder.id, scheduled_time, snooze_until),
        tier: tier_for(reminder.kind),
        fire_at: snooze_until,
        title: format!(
            "{}{} (snoozed)",
            reminder.name,
            dosage_label(reminder.dosage.as_deref())
        ),
        body: format!("Reminder snoozed for {minutes} minutes"),
        reminder_id: reminder.id.clone(),
        profile_id: reminder.profile_id.clone(),
        scheduled_time,
        snoozed: true,
        as_needed: false,
        batch_group: None,
    }
}

pub fn format_profile_title(title: &str, profile_name: Option<&str>) -> String {
    match profile_name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => format!("[{name}] {title}"),
        None => title.to_string(),
    }
}

fn profile_label_for<'a>(profiles: &'a [Profile], profile_id: &str) -> Option<&'a str> {
    if profiles.iter().filter(|p| p.active).count() <= 1 {
        return None;
    }
    let pid = normalize_profile_id(Some(profile_id));
    profiles
        .iter()
        .find(|p| p.id == pid)
        .map(|p| p.name.as_str())
        .or_else(|| (pid == DEFAULT_PROFILE_ID).then_some(DEFAULT_PROFILE_NAME))
}

pub fn snooze_spec_for_profiles(
    reminder: &Reminder,
    profiles: &[Profile],
    scheduled_time: i64,
    snooze_until: i64,
    now: i64,
) -> NotificationSpec {
    let mut spec = snooze_spec(reminder, scheduled_time, snooze_until, now);
    spec.title = format_profile_title(&spec.title, profile_label_for(profiles, &spec.profile_id));
    spec
}

/// Snooze spec carrying both multi-profile title prefixing and spacing-aware `batch_group`.
pub fn snooze_spec_with_spacing(
    reminder: &Reminder,
    profiles: &[Profile],
    spacing_rules: &[SpacingRule],
    scheduled_time: i64,
    snooze_until: i64,
    now: i64,
) -> NotificationSpec {
    let mut spec = snooze_spec_for_profiles(reminder, profiles, scheduled_time, snooze_until, now);
    if reminder.kind == ReminderKind::Medication {
        spec.batch_group = batch_group_for_reminder(&spec.profile_id, &spec.reminder_id, spacing_rules);
    }
    spec
}

pub fn desired_notifications_for_profiles(
    reminders: &[Reminder],
    profiles: &[Profile],
    now: i64,
    tz: &TimeZone,
    answered: &HashSet<(String, i64)>,
    takings: &HashMap<String, Vec<i64>>,
) -> Vec<NotificationSpec> {
    desired_notifications_with_spacing(reminders, profiles, &[], now, tz, answered, takings)
}

/// Desired notifications carrying multi-profile title prefixing (ADR 0023) and deterministic
/// `batch_group` split tags derived from active `SpacingRule`s (ADR 0024) so Android's shade
/// never silently re-merges spaced medications.
pub fn desired_notifications_with_spacing(
    reminders: &[Reminder],
    profiles: &[Profile],
    spacing_rules: &[SpacingRule],
    now: i64,
    tz: &TimeZone,
    answered: &HashSet<(String, i64)>,
    takings: &HashMap<String, Vec<i64>>,
) -> Vec<NotificationSpec> {
    let mut specs = desired_notifications(reminders, now, tz, answered, takings);
    let prefix_profiles = profiles.iter().filter(|p| p.active).count() > 1;
    let groups = batch_group_map(spacing_rules);
    for spec in &mut specs {
        if prefix_profiles {
            spec.title =
                format_profile_title(&spec.title, profile_label_for(profiles, &spec.profile_id));
        }
        if spec.tier == Tier::Medication && !spec.as_needed {
            let norm_profile = normalize_profile_id(Some(&spec.profile_id));
            spec.batch_group = groups
                .get(&(norm_profile, spec.reminder_id.trim().to_string()))
                .cloned();
        }
    }
    specs
}

pub fn desired_notifications(
    reminders: &[Reminder],
    now: i64,
    tz: &TimeZone,
    answered: &HashSet<(String, i64)>,
    takings: &HashMap<String, Vec<i64>>,
) -> Vec<NotificationSpec> {
    let extra = answered.len() as i64;
    let med_picked = select_medication_horizon(
        reminders,
        now,
        MAX_MEDICATION_TRIGGERS as i64 + extra,
        tz,
    );
    let task_picked =
        select_task_horizon(reminders, now, MAX_TASK_TRIGGERS as i64 + extra, tz);

    let mut out: Vec<NotificationSpec> = med_picked
        .into_iter()
        .filter(|o| !answered.contains(&(o.reminder_id.clone(), o.fire_at)))
        .take(MAX_MEDICATION_TRIGGERS)
        .map(|o| medication_spec(&o))
        .collect();

    out.extend(
        task_picked
            .into_iter()
            .filter(|o| !answered.contains(&(o.reminder_id.clone(), o.fire_at)))
            .take(MAX_TASK_TRIGGERS)
            .map(|o| task_spec(&o)),
    );

    out.extend(as_needed_ready_specs(reminders, takings, now));
    out
}

fn as_needed_ready_specs(
    reminders: &[Reminder],
    takings: &HashMap<String, Vec<i64>>,
    now: i64,
) -> Vec<NotificationSpec> {
    let mut specs = Vec::new();
    for reminder in reminders {
        let ScheduleTimes::AsNeeded {
            min_gap_minutes,
            max_per_24h,
        } = reminder.schedule
        else {
            continue;
        };
        if !reminder.active || reminder.kind != ReminderKind::Medication {
            continue;
        }
        let dose_times = takings.get(&reminder.id).map(Vec::as_slice).unwrap_or(&[]);
        let Some(ready_at) = as_needed_status(min_gap_minutes, max_per_24h, dose_times, now).ready_at
        else {
            continue;
        };
        if ready_at > now {
            specs.push(as_needed_ready_spec(reminder, ready_at));
        }
    }
    specs
}

//! The bounded notification Horizons for medications and tasks. Kotlin: `core/schedule/Horizon.kt`.

use jiff::tz::TimeZone;

use crate::domain::Reminder;
use crate::notifications::{enters_medication_horizon, enters_task_horizon};
use crate::schedule::occurrences::{ScheduledOccurrence, next_occurrences};

fn select_horizon(
    reminders: &[Reminder],
    from_ms: i64,
    max_total: i64,
    tz: &TimeZone,
    admits: impl Fn(&Reminder) -> bool,
) -> Vec<ScheduledOccurrence> {
    if max_total <= 0 {
        return Vec::new();
    }
    let mut candidates = Vec::new();
    for reminder in reminders {
        if !reminder.active || !admits(reminder) {
            continue;
        }
        candidates.extend(next_occurrences(reminder, from_ms, max_total, tz).unwrap_or_default());
    }
    candidates.sort_by(|a, b| {
        a.fire_at
            .cmp(&b.fire_at)
            .then_with(|| a.profile_id.cmp(&b.profile_id))
            .then_with(|| a.reminder_id.cmp(&b.reminder_id))
    });
    candidates.truncate(max_total as usize);
    candidates
}

/// The medication Horizon: the next `max_total` occurrences across all active medication reminders,
/// soonest first, ties broken by `(profile_id, reminder_id)`.
pub fn select_medication_horizon(
    reminders: &[Reminder],
    from_ms: i64,
    max_total: i64,
    tz: &TimeZone,
) -> Vec<ScheduledOccurrence> {
    select_horizon(reminders, from_ms, max_total, tz, enters_medication_horizon)
}

/// The task Horizon: the next `max_total` occurrences across all active task reminders,
/// soonest first, ties broken by `(profile_id, reminder_id)`.
pub fn select_task_horizon(
    reminders: &[Reminder],
    from_ms: i64,
    max_total: i64,
    tz: &TimeZone,
) -> Vec<ScheduledOccurrence> {
    select_horizon(reminders, from_ms, max_total, tz, enters_task_horizon)
}

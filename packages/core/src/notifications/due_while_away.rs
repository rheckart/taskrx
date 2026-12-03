//! Doses that came due while the phone was off. Kotlin: `core/notifications/DueWhileAway.kt`.

use std::collections::HashSet;

use jiff::tz::TimeZone;

use crate::domain::Reminder;
use crate::schedule::{ScheduledOccurrence, next_occurrences};
use crate::sweep::GRACE_PERIOD_MS;

use super::delivery::{NotificationSpec, medication_spec};
use super::tier::enters_medication_horizon;

const LOOKBACK_OCCURRENCES: i64 = 64;

pub fn due_while_away(
    reminders: &[Reminder],
    now: i64,
    handled: &HashSet<(String, i64)>,
    tz: &TimeZone,
) -> Vec<NotificationSpec> {
    let window_start = now - GRACE_PERIOD_MS;
    let mut occurrences: Vec<ScheduledOccurrence> = reminders
        .iter()
        .filter(|r| r.active && enters_medication_horizon(r))
        .flat_map(|r| {
            next_occurrences(r, window_start - 1, LOOKBACK_OCCURRENCES, tz).unwrap_or_default()
        })
        .filter(|o| o.fire_at <= now && !handled.contains(&(o.reminder_id.clone(), o.fire_at)))
        .collect();
    occurrences.sort_by(|a, b| {
        a.fire_at
            .cmp(&b.fire_at)
            .then_with(|| a.reminder_id.cmp(&b.reminder_id))
    });
    occurrences.iter().map(medication_spec).collect()
}

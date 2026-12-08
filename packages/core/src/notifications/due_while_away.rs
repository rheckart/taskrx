//! Doses that came due while the phone was off. Kotlin: `core/notifications/DueWhileAway.kt`.

use std::collections::HashSet;

use jiff::tz::TimeZone;

use crate::domain::{Reminder, SpacingRule, normalize_profile_id};
use crate::schedule::{ScheduledOccurrence, next_occurrences};
use crate::spacing::batch_group_map;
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
    due_while_away_with_spacing(reminders, &[], now, handled, tz)
}

/// Doses that came due while the phone was off, carrying deterministic spacing `batch_group` tags.
pub fn due_while_away_with_spacing(
    reminders: &[Reminder],
    spacing_rules: &[SpacingRule],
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
    let groups = batch_group_map(spacing_rules);
    occurrences
        .iter()
        .map(|occ| {
            let mut spec = medication_spec(occ);
            let norm_profile = normalize_profile_id(Some(&spec.profile_id));
            spec.batch_group = groups
                .get(&(norm_profile, spec.reminder_id.trim().to_string()))
                .cloned();
            spec
        })
        .collect()
}

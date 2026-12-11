//! Repeat-until-answered Nag planning for unanswered Medication occurrences.
//!
//! Nags are strictly Medication-tier only, never shrink the 64-dose Medication Horizon,
//! stay strictly inside the Grace Period (`< scheduled_time + grace_period_ms`), and never
//! mutate occurrence status (`Pending` remains `Pending` until answered or swept to `Missed`).
//! Kotlin: `core/notifications/Nag.kt`.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::domain::InstanceStatus;
use crate::schedule::ScheduledOccurrence;
use crate::sweep::GRACE_PERIOD_MS;

use super::delivery::NotificationSpec;
use super::tier::Tier;

const MS_PER_MINUTE: i64 = 60_000;

/// Deterministic prefix for nag notification IDs (`nag-{reminderId}-{scheduledTime}-{index}`),
/// disjoint from dose (`{reminderId}-{scheduledTime}`), task (`task-...`), snooze (`snooze-...`),
/// and as-needed (`ready-...`) namespaces.
pub const NAG_ID_PREFIX: &str = "nag-";

/// Default follow-up offsets in minutes after `scheduled_time`.
pub const DEFAULT_NAG_OFFSETS_MINUTES: [i32; 3] = [5, 15, 30];

/// Default maximum number of nag follow-ups per occurrence.
pub const DEFAULT_MAX_NAGS: i32 = 3;

/// Policy governing repeat-until-answered nags for unanswered medication occurrences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct NagPolicy {
    /// Positive minute offsets after `scheduled_time` at which follow-ups may fire.
    pub offsets_minutes: Vec<i32>,
    /// Maximum number of nags armed for a single occurrence (`<= 0` disables nagging).
    pub max_nags: i32,
    /// Grace period window in milliseconds; every nag must fire strictly before
    /// `scheduled_time + grace_period_ms`.
    pub grace_period_ms: i64,
}

impl Default for NagPolicy {
    fn default() -> Self {
        default_nag_policy()
    }
}

/// Returns the default nag policy: offsets `[5, 15, 30]` min, max 3 nags, within `GRACE_PERIOD_MS`.
pub fn default_nag_policy() -> NagPolicy {
    NagPolicy {
        offsets_minutes: DEFAULT_NAG_OFFSETS_MINUTES.to_vec(),
        max_nags: DEFAULT_MAX_NAGS,
        grace_period_ms: GRACE_PERIOD_MS,
    }
}

/// Parsed components of a deterministic nag notification ID (`nag-{reminderId}-{scheduledTime}-{index}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct ParsedNagId {
    pub reminder_id: String,
    pub scheduled_time: i64,
    pub index: i32,
}

/// A single planned nag follow-up slot carrying its stable 1-based `index` out of `total`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct NagSlot {
    pub index: i32,
    pub total: i32,
    pub fire_at: i64,
}

/// Builds the deterministic nag notification ID `nag-{reminderId}-{scheduledTime}-{index}`.
pub fn nag_notification_id(reminder_id: &str, scheduled_time: i64, index: i32) -> String {
    format!("{NAG_ID_PREFIX}{reminder_id}-{scheduled_time}-{index}")
}

fn is_ascii_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Parses a deterministic nag notification ID (`nag-{reminderId}-{scheduledTime}-{index}`),
/// safely handling hyphens inside `reminder_id` (such as UUIDs).
pub fn parse_nag_notification_id(id: &str) -> Option<ParsedNagId> {
    let rest = id.strip_prefix(NAG_ID_PREFIX)?;
    let (before_index, index_str) = rest.rsplit_once('-')?;
    if !is_ascii_digits(index_str) {
        return None;
    }
    let index = index_str.parse::<i32>().ok()?;
    let (reminder_id, scheduled_str) = before_index.rsplit_once('-')?;
    if reminder_id.is_empty() || !is_ascii_digits(scheduled_str) {
        return None;
    }
    let scheduled_time = scheduled_str.parse::<i64>().ok()?;
    Some(ParsedNagId {
        reminder_id: reminder_id.to_string(),
        scheduled_time,
        index,
    })
}

/// Returns `true` if `id` is a well-formed nag notification ID.
pub fn is_nag_notification_id(id: &str) -> bool {
    parse_nag_notification_id(id).is_some()
}

/// Returns `true` if `id` is a nag notification ID for `(reminder_id, scheduled_time)`.
pub fn is_nag_for_occurrence(id: &str, reminder_id: &str, scheduled_time: i64) -> bool {
    if reminder_id.is_empty() {
        return false;
    }
    let prefix = format!("{NAG_ID_PREFIX}{reminder_id}-{scheduled_time}-");
    id.strip_prefix(&prefix)
        .is_some_and(|idx| is_ascii_digits(idx) && idx.parse::<i32>().is_ok())
}

/// Computes the canonical nag slots (`index`, `total`, `fire_at`) for a single occurrence.
///
/// Rules:
/// - Medication-tier ONLY (`Tier::Task` always returns empty).
/// - Unanswered only: `status` must be `None` or `Some(InstanceStatus::Pending)`.
///   `Completed`, `Skipped`, `Missed`, and `Snoozed` return empty.
/// - Positive unique offsets sorted ascending, strictly `< scheduled_time + policy.grace_period_ms`,
///   capped to `policy.max_nags`, then filtered to `fire_at > now` while preserving stable
///   1-based indices so re-running reschedule after nag 1 fires does not renumber nag 2 and nag 3.
pub fn nag_plan_slots(
    occurrence: &ScheduledOccurrence,
    status: Option<InstanceStatus>,
    tier: Tier,
    now: i64,
    policy: &NagPolicy,
) -> Vec<NagSlot> {
    if tier != Tier::Medication {
        return Vec::new();
    }
    if matches!(
        status,
        Some(
            InstanceStatus::Completed
                | InstanceStatus::Skipped
                | InstanceStatus::Missed
                | InstanceStatus::Snoozed
        )
    ) {
        return Vec::new();
    }
    if policy.max_nags <= 0 || policy.grace_period_ms <= 0 {
        return Vec::new();
    }

    let scheduled_time = occurrence.fire_at;
    let grace_deadline = scheduled_time.saturating_add(policy.grace_period_ms);

    let mut offsets: Vec<i32> = policy
        .offsets_minutes
        .iter()
        .copied()
        .filter(|&m| m > 0)
        .collect();
    offsets.sort_unstable();
    offsets.dedup();

    let mut canonical_fire_times: Vec<i64> = Vec::new();
    for minutes in offsets {
        if canonical_fire_times.len() >= policy.max_nags as usize {
            break;
        }
        let delta = i64::from(minutes).saturating_mul(MS_PER_MINUTE);
        let Some(fire_at) = scheduled_time.checked_add(delta) else {
            continue;
        };
        if fire_at < grace_deadline {
            canonical_fire_times.push(fire_at);
        }
    }

    let total = canonical_fire_times.len() as i32;
    canonical_fire_times
        .into_iter()
        .enumerate()
        .filter_map(|(i, fire_at)| {
            if fire_at > now {
                Some(NagSlot {
                    index: (i as i32) + 1,
                    total,
                    fire_at,
                })
            } else {
                None
            }
        })
        .collect()
}

/// Computes the follow-up nag fire timestamps (epoch ms) for an unanswered Medication occurrence.
///
/// Strictly Medication-tier only, returns empty for tasks or answered/snoozed occurrences,
/// bounded by `policy.max_nags` and strictly `< occurrence.fire_at + policy.grace_period_ms`.
/// Nag firing never changes occurrence status (`Pending` stays `Pending`).
pub fn nag_plan(
    occurrence: &ScheduledOccurrence,
    status: Option<InstanceStatus>,
    tier: Tier,
    now: i64,
    policy: &NagPolicy,
) -> Vec<i64> {
    nag_plan_slots(occurrence, status, tier, now, policy)
        .into_iter()
        .map(|slot| slot.fire_at)
        .collect()
}

/// Builds a Medication-tier nag [`NotificationSpec`] from a base occurrence spec.
///
/// Preserves `reminder_id`, `profile_id`, `scheduled_time`, `title`, and `batch_group` so the
/// Android poster can replace the active shade notification for `(reminder_id, scheduled_time)`
/// with updated reminder copy instead of stacking duplicate cards.
pub fn nag_spec(base: &NotificationSpec, fire_at: i64, index: i32, total: i32) -> NotificationSpec {
    NotificationSpec {
        id: nag_notification_id(&base.reminder_id, base.scheduled_time, index),
        tier: Tier::Medication,
        fire_at,
        title: base.title.clone(),
        body: format!("Reminder {index} of {total}: {}", base.body),
        reminder_id: base.reminder_id.clone(),
        profile_id: base.profile_id.clone(),
        scheduled_time: base.scheduled_time,
        snoozed: false,
        as_needed: false,
        batch_group: base.batch_group.clone(),
    }
}

/// Expands nag [`NotificationSpec`]s ONLY for scheduled Medication occurrences already present in
/// `horizon_specs`, never modifying or shrinking the 64-dose Medication Horizon.
///
/// Tasks, snoozes, as-needed prompts, existing nag specs, and non-`Pending` occurrences are ignored.
/// Duplicate `(reminder_id, scheduled_time)` entries in `horizon_specs` are expanded at most once.
pub fn expand_horizon_nags(
    horizon_specs: &[NotificationSpec],
    statuses: &HashMap<(String, i64), InstanceStatus>,
    now: i64,
    policy: &NagPolicy,
) -> Vec<NotificationSpec> {
    let mut seen_occurrences: HashSet<(&str, i64)> = HashSet::new();
    let mut out = Vec::new();

    for spec in horizon_specs {
        if spec.tier != Tier::Medication
            || spec.as_needed
            || spec.snoozed
            || is_nag_notification_id(&spec.id)
        {
            continue;
        }
        if !seen_occurrences.insert((spec.reminder_id.as_str(), spec.scheduled_time)) {
            continue;
        }
        let status = statuses
            .get(&(spec.reminder_id.clone(), spec.scheduled_time))
            .copied();
        let occ = ScheduledOccurrence {
            occurrence_id: spec.id.clone(),
            reminder_id: spec.reminder_id.clone(),
            profile_id: spec.profile_id.clone(),
            name: spec.title.clone(),
            dosage: None,
            fire_at: spec.scheduled_time,
            dose_units: None,
        };
        for slot in nag_plan_slots(&occ, status, spec.tier, now, policy) {
            out.push(nag_spec(spec, slot.fire_at, slot.index, slot.total));
        }
    }

    out.sort_by(|a, b| {
        a.fire_at
            .cmp(&b.fire_at)
            .then_with(|| a.reminder_id.cmp(&b.reminder_id))
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

/// Returns all `horizon_specs` untouched followed by their expanded Medication-tier nag specs,
/// ensuring the 64-dose Medication Horizon budget is never reduced by nag follow-ups.
pub fn with_horizon_nags(
    horizon_specs: &[NotificationSpec],
    statuses: &HashMap<(String, i64), InstanceStatus>,
    now: i64,
    policy: &NagPolicy,
) -> Vec<NotificationSpec> {
    let mut combined = horizon_specs.to_vec();
    combined.extend(expand_horizon_nags(horizon_specs, statuses, now, policy));
    combined
}

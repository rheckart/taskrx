//! Several doses due at one moment, answered together. Kotlin: `core/batch/Batch.kt`.

use crate::domain::{
    DEFAULT_PROFILE_ID, ReminderKind, SpacingRule, is_answerable, normalize_profile_id,
};
use crate::spacing::batch_group_map;
use crate::timeline::TimelineRow;

pub const MIN_BATCH_SIZE: usize = 2;

#[derive(Debug, Clone, PartialEq)]
pub struct BatchSlot {
    pub profile_id: String,
    pub scheduled_time: i64,
    /// Deterministic split group (`None` for the default group, `Some("g1")` etc. when split by
    /// an active [`SpacingRule`]). Mirrors [`crate::notifications::NotificationSpec::batch_group`].
    pub batch_group: Option<String>,
    pub rows: Vec<TimelineRow>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum BatchAction {
    Take,
    Snooze,
    Skip,
}

impl BatchAction {
    pub const ALL: [BatchAction; 3] = [Self::Take, Self::Snooze, Self::Skip];

    pub fn wire(self) -> &'static str {
        match self {
            Self::Take => "take",
            Self::Snooze => "snooze",
            Self::Skip => "skip",
        }
    }

    pub fn from_wire(wire: Option<&str>) -> Option<Self> {
        Self::ALL.into_iter().find(|a| Some(a.wire()) == wire)
    }
}

/// The open medication rows grouped by `(profile_id, scheduled_time)`, keeping only groups with
/// at least two doses, in the order each `(profile_id, moment)` first appears.
pub fn batch_slots(rows: &[TimelineRow]) -> Vec<BatchSlot> {
    batch_slots_with_spacing(rows, &[])
}

/// The open medication rows grouped by `(profile_id, scheduled_time, batch_group)`, where active
/// [`SpacingRule`]s deterministically separate incompatible Reminders into distinct groups so
/// spaced medications are never combined into one batch (ADR 0024).
pub fn batch_slots_with_spacing(
    rows: &[TimelineRow],
    spacing_rules: &[SpacingRule],
) -> Vec<BatchSlot> {
    let groups = batch_group_map(spacing_rules);
    let mut slots: Vec<BatchSlot> = Vec::new();
    for row in rows
        .iter()
        .filter(|r| r.kind == ReminderKind::Medication && is_answerable(r.status))
    {
        let norm_profile = normalize_profile_id(Some(&row.profile_id));
        let group = groups
            .get(&(norm_profile, row.reminder_id.trim().to_string()))
            .cloned();
        match slots.iter_mut().find(|s| {
            s.profile_id.as_str() == row.profile_id.as_str()
                && s.scheduled_time == row.scheduled_time
                && s.batch_group == group
        }) {
            Some(slot) => slot.rows.push(row.clone()),
            None => slots.push(BatchSlot {
                profile_id: row.profile_id.clone(),
                scheduled_time: row.scheduled_time,
                batch_group: group,
                rows: vec![row.clone()],
            }),
        }
    }
    slots.retain(|slot| slot.rows.len() >= MIN_BATCH_SIZE);
    slots
}

pub fn batch_notification_id(scheduled_time: i64) -> String {
    format!("batch-{scheduled_time}")
}

pub fn batch_notification_id_for_profile(profile_id: &str, scheduled_time: i64) -> String {
    let normalized = normalize_profile_id(Some(profile_id));
    if normalized == DEFAULT_PROFILE_ID {
        batch_notification_id(scheduled_time)
    } else {
        format!("batch-{normalized}-{scheduled_time}")
    }
}

/// Deterministic shade notification ID for a batch scoped by `(profile_id, scheduled_time, batch_group)`.
/// Preserves `batch-{time}` and `batch-{profile}-{time}` when `batch_group` is `None` or blank.
pub fn batch_notification_id_for_group(
    profile_id: &str,
    scheduled_time: i64,
    batch_group: Option<&str>,
) -> String {
    let base = batch_notification_id_for_profile(profile_id, scheduled_time);
    match batch_group.map(str::trim).filter(|g| !g.is_empty()) {
        Some(group) => format!("{base}-{group}"),
        None => base,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BatchText {
    pub title: String,
    pub body: String,
}

/// "N doses due", and the names sorted as Kotlin's `sorted()` orders strings (by UTF-16 unit).
pub fn batch_text(names: &[String]) -> BatchText {
    let mut sorted = names.to_vec();
    sorted.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    BatchText {
        title: format!("{} doses due", names.len()),
        body: sorted.join(", "),
    }
}

/// Batch notification text, optionally prefixed with `"[<profile_name>] "` for multi-profile views.
pub fn batch_text_for_profile(names: &[String], profile_name: Option<&str>) -> BatchText {
    let base = batch_text(names);
    match profile_name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => BatchText {
            title: format!("[{name}] {}", base.title),
            body: base.body,
        },
        None => base,
    }
}

//! Reminders, Instances, Notices and the lists a Reminder carries, with their JSON shapes.
//! Kotlin: `core/domain/Reminder.kt`, `Pause.kt`, `OccurrenceOverride.kt`, `Notice.kt`.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::enums::{InstanceStatus, NoticeResolution, Priority, ReminderKind, SourceKind};
use super::schedule::ScheduleTimes;

pub const DEFAULT_PROFILE_ID: &str = "self";
pub const DEFAULT_PROFILE_NAME: &str = "Me";

/// Canonical tag marking a Task [`Reminder`] as an appointment (strictly no third `Kind`, ADR 0001).
pub const APPOINTMENT_TAG: &str = "appointment";

/// Returns `true` if `reminder` is a [`ReminderKind::Task`] carrying the [`APPOINTMENT_TAG`] tag
/// (trimmed, ASCII case-insensitive). Medications always return `false` per ADR 0001.
pub fn is_appointment(reminder: &Reminder) -> bool {
    reminder.kind == ReminderKind::Task
        && reminder
            .tags
            .iter()
            .any(|tag| tag.trim().eq_ignore_ascii_case(APPOINTMENT_TAG))
}

pub fn default_profile_id() -> String {
    DEFAULT_PROFILE_ID.to_string()
}

/// Normalizes a profile id, trimming whitespace and falling back to `"self"` when empty or `None`.
pub fn normalize_profile_id(raw: Option<&str>) -> String {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(id) => id.to_string(),
        None => default_profile_id(),
    }
}

/// Whose commitments a Reminder belongs to within one Relay/MasterKey account (ADR 0023).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub active: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

/// How a Reminder resolves calendar-based schedule times across timezone changes (ADR 0024).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, uniffi::Enum)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TimezonePolicy {
    /// Resolve wall-clock times in the device's current local timezone (default).
    #[default]
    FollowLocalClock,
    /// Pin wall-clock times to a fixed IANA timezone (e.g., `"America/New_York"`), observing that
    /// zone's civil calendar and DST rules regardless of travel.
    FixedZone {
        #[serde(rename = "zoneId")]
        zone_id: String,
    },
}

/// A user-declared minimum time separation between two Reminders in one Profile (ADR 0024).
///
/// Strictly user-declared gap arithmetic — carries no clinical adjudication or safety verdict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct SpacingRule {
    pub id: String,
    pub user_id: String,
    #[serde(default = "default_profile_id")]
    pub profile_id: String,
    pub reminder_a_id: String,
    pub reminder_b_id: String,
    pub min_gap_minutes: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub active: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

/// How a [`PlanStep`] computes its proposed target time from a [`Plan`]'s anchor `T0` (ADR 0024).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PlanStepOffset {
    /// Elapsed offset in minutes from `Plan.anchor_at` (negative = before T0, positive = after T0).
    MinutesFromAnchor {
        #[serde(rename = "offsetMinutes")]
        offset_minutes: i64,
    },
    /// Civil calendar day offset from `Plan`'s anchor date at a wall-clock `"HH:MM"` time.
    CivilDayTime {
        #[serde(rename = "offsetDays")]
        offset_days: i32,
        time: String,
    },
}

/// How explicitly approving a [`PlanStep`]'s proposal updates its linked Reminder (ADR 0024).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "camelCase")]
pub enum PlanStepAction {
    /// Update the Reminder's concrete Schedule (e.g. `Once`, `Phased`, `Cycle`, `Interval`, `Daily`).
    #[default]
    UpdateSchedule,
    /// Write an `OccurrenceOverride` (ADR 0013) on one occurrence (tasks only; respects `move_refusal`).
    OverrideOccurrence,
}

/// One step in an anchored [`Plan`] tying a Reminder to an offset from `T0` (ADR 0024).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct PlanStep {
    pub id: String,
    pub reminder_id: String,
    pub offset: PlanStepOffset,
    #[serde(default)]
    pub action: PlanStepAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// A named, profile-scoped anchor moment `T0` coordinating multiple Reminders via human-approved
/// proposals (ADR 0024). Never mutates Reminders automatically and is never consulted by
/// `next_occurrences`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub id: String,
    pub user_id: String,
    #[serde(default = "default_profile_id")]
    pub profile_id: String,
    pub name: String,
    pub anchor_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_date: Option<String>,
    #[serde(default)]
    pub steps: Vec<PlanStep>,
    pub active: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct Reminder {
    pub id: String,
    pub user_id: String,
    #[serde(default = "default_profile_id")]
    pub profile_id: String,
    pub kind: ReminderKind,
    pub name: String,
    #[serde(default)]
    pub dosage: Option<String>,
    #[serde(default)]
    pub instructions: Option<String>,
    pub schedule: ScheduleTimes,
    #[serde(default)]
    pub timezone_policy: TimezonePolicy,
    pub priority: Priority,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub pills_remaining: Option<f64>,
    #[serde(default)]
    pub pills_per_dose: Option<f64>,
    #[serde(default)]
    pub refill_reminder_days: Option<i32>,
    #[serde(default)]
    pub caregiver_ids: Vec<String>,
    pub active: bool,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(default)]
    pub pauses: Vec<PauseWindow>,
    #[serde(default)]
    pub overrides: Vec<OccurrenceOverride>,
    #[serde(default)]
    pub notice_rules: Vec<NoticeRule>,
}

/// The record of what became of one Occurrence. `reminder_id` is the parent's LOCAL id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct ReminderInstance {
    pub id: String,
    pub reminder_id: String,
    pub user_id: String,
    pub reminder_kind: ReminderKind,
    pub scheduled_time: i64,
    pub status: InstanceStatus,
    #[serde(default)]
    pub completed_at: Option<i64>,
    #[serde(default)]
    pub snoozed_until: Option<i64>,
    #[serde(default)]
    pub snooze_count: i32,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub units_consumed: Option<f64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct Caregiver {
    pub id: String,
    pub user_id: String,
    pub caregiver_user_id: String,
    #[serde(default)]
    pub relationship: Option<String>,
    pub notify_for_missed_medication: bool,
    pub notify_for_missed_task: bool,
    #[serde(default)]
    pub channels: Vec<String>,
    #[serde(default)]
    pub device_tokens: Vec<String>,
    pub created_at: i64,
}

/// A span in which a Reminder produces nothing. `until` absent is "until resumed".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct PauseWindow {
    pub from: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
}

/// One Occurrence moved off its scheduled moment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct OccurrenceOverride {
    pub from: i64,
    pub to: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice_id: Option<String>,
}

/// A watched source a notice may be proposed against this Reminder from. Empty `terms`: any notice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct NoticeRule {
    pub source_kind: SourceKind,
    pub source_value: String,
    #[serde(default)]
    pub terms: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub id: String,
    pub user_id: String,
    pub source_kind: SourceKind,
    pub source_value: String,
    pub title: String,
    #[serde(default)]
    pub sentence: Option<String>,
    pub received_at: i64,
    #[serde(default)]
    pub external_id: Option<String>,
    pub resolution: NoticeResolution,
    #[serde(default)]
    pub resolved_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct WatchedSource {
    pub id: String,
    pub user_id: String,
    pub kind: SourceKind,
    pub value: String,
    pub label: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A JSON number with no fractional part, as a whole millisecond count; `None` for anything
/// else. Convex delivers float64, so `1700000000000.0` and `1.7E12` are as good as the integer.
pub fn whole(value: Option<&Value>) -> Option<i64> {
    let number = value?.as_f64()?;
    // `as` saturates past the i64 range, as Kotlin's `toLong` does.
    if number % 1.0 == 0.0 {
        Some(number as i64)
    } else {
        None
    }
}

/// Whether `instant` falls inside any of `windows`: the start counts, the end does not.
pub fn is_paused_at(windows: &[PauseWindow], instant: i64) -> bool {
    windows
        .iter()
        .any(|w| instant >= w.from && w.until.is_none_or(|u| instant < u))
}

pub fn pauses_to_json(windows: &[PauseWindow]) -> Value {
    Value::Array(
        windows
            .iter()
            .map(|w| {
                let mut o = Map::new();
                o.insert("from".into(), json!(w.from));
                if let Some(until) = w.until {
                    o.insert("until".into(), json!(until));
                }
                Value::Object(o)
            })
            .collect(),
    )
}

/// The windows, or none for anything that is not a well-formed array of them: an unread pause
/// is the safe misreading, since the Reminder is then simply not paused.
pub fn pauses_from_json(value: Option<&Value>) -> Vec<PauseWindow> {
    let Some(Value::Array(items)) = value else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(window) = item.as_object() else {
            return Vec::new();
        };
        let Some(from) = whole(window.get("from")) else {
            return Vec::new();
        };
        let until = match window.get("until") {
            None => None,
            Some(u) => match whole(Some(u)) {
                Some(u) => Some(u),
                None => return Vec::new(),
            },
        };
        if until.is_some_and(|u| u <= from) {
            return Vec::new();
        }
        out.push(PauseWindow { from, until });
    }
    out
}

pub fn overrides_to_json(overrides: &[OccurrenceOverride]) -> Value {
    Value::Array(
        overrides
            .iter()
            .map(|o| {
                let mut m = Map::new();
                m.insert("from".into(), json!(o.from));
                m.insert("to".into(), json!(o.to));
                if let Some(id) = &o.notice_id {
                    m.insert("noticeId".into(), json!(id));
                }
                Value::Object(m)
            })
            .collect(),
    )
}

/// The moves, or none for anything that is not a well-formed array of them: every moment then
/// stays where the Schedule put it.
pub fn overrides_from_json(value: Option<&Value>) -> Vec<OccurrenceOverride> {
    let Some(Value::Array(items)) = value else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(entry) = item.as_object() else {
            return Vec::new();
        };
        let (Some(from), Some(to)) = (whole(entry.get("from")), whole(entry.get("to"))) else {
            return Vec::new();
        };
        if to <= from {
            return Vec::new();
        }
        let notice_id = match entry.get("noticeId") {
            None => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(_) => return Vec::new(),
        };
        out.push(OccurrenceOverride {
            from,
            to,
            notice_id,
        });
    }
    out
}

/// The canonical spelling of a source: an email lowercased and holding an `@`, an app or share
/// exact but trimmed. `None` when it cannot be one.
pub fn normalize_source_value(kind: SourceKind, raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    match kind {
        SourceKind::Email => {
            let lower = trimmed.to_lowercase();
            lower.contains('@').then_some(lower)
        }
        SourceKind::App | SourceKind::Share => Some(trimmed.to_string()),
    }
}

/// `"water bill, collection"`: split on commas, trimmed, empties dropped.
pub fn parse_notice_terms(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn notice_rules_to_json(rules: &[NoticeRule]) -> Value {
    Value::Array(
        rules
            .iter()
            .map(|r| json!({ "sourceKind": r.source_kind.wire(), "sourceValue": r.source_value, "terms": r.terms }))
            .collect(),
    )
}

/// The rules, or none for anything that is not a well-formed array of them: no rule proposes
/// nothing, which is safe.
pub fn notice_rules_from_json(value: Option<&Value>) -> Vec<NoticeRule> {
    let Some(Value::Array(items)) = value else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(entry) = item.as_object() else {
            return Vec::new();
        };
        let Some(kind) = entry
            .get("sourceKind")
            .and_then(Value::as_str)
            .and_then(SourceKind::from_wire)
        else {
            return Vec::new();
        };
        let Some(raw) = entry.get("sourceValue").and_then(Value::as_str) else {
            return Vec::new();
        };
        let Some(source_value) = normalize_source_value(kind, raw) else {
            return Vec::new();
        };
        let terms = match entry.get("terms") {
            None => Vec::new(),
            Some(Value::Array(terms)) => {
                let mut read = Vec::with_capacity(terms.len());
                for term in terms {
                    let Some(t) = term.as_str() else {
                        return Vec::new();
                    };
                    read.push(t.to_string());
                }
                read
            }
            Some(_) => return Vec::new(),
        };
        out.push(NoticeRule {
            source_kind: kind,
            source_value,
            terms,
        });
    }
    out
}

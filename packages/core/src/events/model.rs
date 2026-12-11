//! Wire envelopes, domain events, patch fields, legacy snapshot DTOs, and reports.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::domain::{
    DAYS_OF_MONTH, InstanceStatus, Notice, NoticeResolution, NoticeRule, OccurrenceOverride,
    PauseWindow, PhaseRule, PlanStep, Priority, Reminder, ReminderInstance, ReminderKind,
    ScheduleTimes, SourceKind, TimezonePolicy, WatchedSource, default_profile_id,
    normalize_profile_id, notice_rules_from_json, overrides_from_json, parse_civil_date,
    parse_schedule_times, pauses_from_json, whole,
};

use super::hlc::Hlc;

mod flex_num {
    use serde::{Deserialize, Deserializer};
    use serde_json::Value;

    fn as_whole_i64(value: &Value) -> Result<i64, String> {
        if let Some(n) = value.as_i64() {
            return Ok(n);
        }
        if let Some(n) = value.as_u64() {
            return i64::try_from(n).map_err(|_| format!("Integer out of i64 range: {n}"));
        }
        if let Some(f) = value.as_f64()
            && f.is_finite()
            && f.fract() == 0.0
            && f >= (i64::MIN as f64)
            && f <= (i64::MAX as f64)
        {
            return Ok(f as i64);
        }
        Err(format!("Expected whole integer, got {value}"))
    }

    pub fn de_i64<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
        let v = Value::deserialize(deserializer)?;
        as_whole_i64(&v).map_err(serde::de::Error::custom)
    }

    pub fn de_opt_i64<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<i64>, D::Error> {
        let v = Option::<Value>::deserialize(deserializer)?;
        match v {
            None | Some(Value::Null) => Ok(None),
            Some(val) => as_whole_i64(&val)
                .map(Some)
                .map_err(serde::de::Error::custom),
        }
    }

    pub fn de_u32<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
        let v = Value::deserialize(deserializer)?;
        let n = as_whole_i64(&v).map_err(serde::de::Error::custom)?;
        u32::try_from(n).map_err(|_| serde::de::Error::custom(format!("Out of u32 range: {n}")))
    }

    pub fn de_i32<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i32, D::Error> {
        let v = Value::deserialize(deserializer)?;
        let n = as_whole_i64(&v).map_err(serde::de::Error::custom)?;
        i32::try_from(n).map_err(|_| serde::de::Error::custom(format!("Out of i32 range: {n}")))
    }

    pub fn de_opt_i32<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<i32>, D::Error> {
        let v = Option::<Value>::deserialize(deserializer)?;
        match v {
            None | Some(Value::Null) => Ok(None),
            Some(val) => {
                let n = as_whole_i64(&val).map_err(serde::de::Error::custom)?;
                i32::try_from(n)
                    .map(Some)
                    .map_err(|_| serde::de::Error::custom(format!("Out of i32 range: {n}")))
            }
        }
    }
}

/// Encrypted envelope stored in SQLite and relayed across the untrusted server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireEvent {
    pub event_id: String,
    #[serde(deserialize_with = "flex_num::de_i64")]
    pub hlc_wall_ms: i64,
    #[serde(deserialize_with = "flex_num::de_u32")]
    pub hlc_counter: u32,
    pub device_id: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "flex_num::de_opt_i64"
    )]
    pub server_seq: Option<i64>,
    pub kind: String,
    pub nonce: String,
    pub ciphertext: String,
}

impl WireEvent {
    pub fn hlc(&self) -> Hlc {
        Hlc {
            wall_ms: self.hlc_wall_ms,
            counter: self.hlc_counter,
            device_id: self.device_id.clone(),
        }
    }
}

/// Explicit tri-state patch field so callers can distinguish leaving a nullable field
/// unchanged from explicitly clearing it to `None`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "op", content = "value", rename_all = "camelCase")]
pub enum PatchField<T> {
    #[default]
    Unchanged,
    Set(T),
    Clear,
}

impl<T> PatchField<T> {
    pub fn is_unchanged(&self) -> bool {
        matches!(self, Self::Unchanged)
    }

    pub fn apply(self, current: Option<T>) -> Option<T> {
        match self {
            Self::Unchanged => current,
            Self::Set(val) => Some(val),
            Self::Clear => None,
        }
    }
}

/// Per-field LWW patch covering every mutable field on [`Reminder`] plus `rxcui`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReminderEventPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "PatchField::is_unchanged")]
    pub rxcui: PatchField<String>,
    #[serde(default, skip_serializing_if = "PatchField::is_unchanged")]
    pub dosage: PatchField<String>,
    #[serde(default, skip_serializing_if = "PatchField::is_unchanged")]
    pub instructions: PatchField<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<ScheduleTimes>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone_policy: Option<TimezonePolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "PatchField::is_unchanged")]
    pub pills_remaining: PatchField<f64>,
    #[serde(default, skip_serializing_if = "PatchField::is_unchanged")]
    pub pills_per_dose: PatchField<f64>,
    #[serde(default, skip_serializing_if = "PatchField::is_unchanged")]
    pub refill_reminder_days: PatchField<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caregiver_ids: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pauses: Option<Vec<PauseWindow>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overrides: Option<Vec<OccurrenceOverride>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice_rules: Option<Vec<NoticeRule>>,
}

/// Encrypted domain event variants persisted inside `WireEvent.ciphertext`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DomainEvent {
    #[serde(rename_all = "camelCase")]
    ReminderCreated {
        reminder_id: String,
        user_id: String,
        #[serde(default = "default_profile_id")]
        profile_id: String,
        kind: ReminderKind,
        name: String,
        #[serde(default)]
        rxcui: Option<String>,
        #[serde(default)]
        dosage: Option<String>,
        #[serde(default)]
        instructions: Option<String>,
        schedule: ScheduleTimes,
        #[serde(default)]
        timezone_policy: TimezonePolicy,
        priority: Priority,
        #[serde(default)]
        tags: Vec<String>,
        #[serde(default)]
        pills_remaining: Option<f64>,
        #[serde(default)]
        pills_per_dose: Option<f64>,
        #[serde(default)]
        refill_reminder_days: Option<i32>,
        #[serde(default)]
        caregiver_ids: Vec<String>,
        #[serde(default = "default_true")]
        active: bool,
        #[serde(default)]
        pauses: Vec<PauseWindow>,
        #[serde(default)]
        overrides: Vec<OccurrenceOverride>,
        #[serde(default)]
        notice_rules: Vec<NoticeRule>,
        created_at: i64,
        updated_at: i64,
    },
    #[serde(rename_all = "camelCase")]
    ReminderFieldUpdated {
        reminder_id: String,
        patch: ReminderEventPatch,
        updated_at: i64,
    },
    #[serde(rename_all = "camelCase")]
    SupplySet {
        reminder_id: String,
        #[serde(default)]
        pills_remaining: Option<f64>,
        updated_at: i64,
    },
    #[serde(rename_all = "camelCase")]
    OccurrenceAnswered {
        instance_id: String,
        reminder_id: String,
        user_id: String,
        reminder_kind: ReminderKind,
        scheduled_time: i64,
        status: InstanceStatus,
        #[serde(default)]
        completed_at: Option<i64>,
        #[serde(default)]
        snoozed_until: Option<i64>,
        #[serde(default)]
        snooze_count_delta: i32,
        #[serde(default)]
        notes: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        units_consumed: Option<f64>,
        created_at: i64,
        updated_at: i64,
    },
    #[serde(rename_all = "camelCase")]
    OccurrenceReopened {
        instance_id: String,
        reminder_id: String,
        scheduled_time: i64,
        #[serde(default)]
        supersedes: Vec<String>,
        updated_at: i64,
    },
    #[serde(rename_all = "camelCase")]
    NoticeRecorded {
        notice_id: String,
        user_id: String,
        source_kind: SourceKind,
        source_value: String,
        title: String,
        #[serde(default)]
        sentence: Option<String>,
        received_at: i64,
        #[serde(default)]
        external_id: Option<String>,
        #[serde(default = "default_notice_resolution")]
        resolution: NoticeResolution,
        #[serde(default)]
        resolved_at: Option<i64>,
        created_at: i64,
        updated_at: i64,
    },
    #[serde(rename_all = "camelCase")]
    NoticeResolved {
        notice_id: String,
        resolution: NoticeResolution,
        #[serde(default)]
        resolved_at: Option<i64>,
        updated_at: i64,
    },
    #[serde(rename_all = "camelCase")]
    NoticeDeleted {
        notice_id: String,
        deleted_at: i64,
    },
    #[serde(rename_all = "camelCase")]
    WatchedSourceUpserted {
        source_id: String,
        user_id: String,
        kind: SourceKind,
        value: String,
        label: String,
        created_at: i64,
        updated_at: i64,
    },
    #[serde(rename_all = "camelCase")]
    WatchedSourceDeleted {
        source_id: String,
        deleted_at: i64,
    },
    #[serde(rename_all = "camelCase")]
    LocalUserAdopted {
        from_user_id: String,
        to_user_id: String,
    },
    #[serde(rename_all = "camelCase")]
    ProfileUpserted {
        profile_id: String,
        user_id: String,
        name: String,
        created_at: i64,
        updated_at: i64,
    },
    #[serde(rename_all = "camelCase")]
    ProfileArchived {
        profile_id: String,
        archived_at: i64,
    },
    #[serde(rename_all = "camelCase")]
    SpacingRuleUpserted {
        rule_id: String,
        user_id: String,
        #[serde(default = "default_profile_id")]
        profile_id: String,
        reminder_a_id: String,
        reminder_b_id: String,
        min_gap_minutes: i32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(default = "default_true")]
        active: bool,
        created_at: i64,
        updated_at: i64,
    },
    #[serde(rename_all = "camelCase")]
    SpacingRuleDeleted {
        rule_id: String,
        deleted_at: i64,
    },
    #[serde(rename_all = "camelCase")]
    PlanUpserted {
        plan_id: String,
        user_id: String,
        #[serde(default = "default_profile_id")]
        profile_id: String,
        name: String,
        anchor_at: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        anchor_date: Option<String>,
        #[serde(default)]
        steps: Vec<PlanStep>,
        #[serde(default = "default_true")]
        active: bool,
        created_at: i64,
        updated_at: i64,
    },
    #[serde(rename_all = "camelCase")]
    PlanDeleted {
        plan_id: String,
        deleted_at: i64,
    },
    #[serde(rename_all = "camelCase")]
    TemplateUpserted {
        template_id: String,
        user_id: String,
        name: String,
        kind: ReminderKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dosage: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instructions: Option<String>,
        schedule: ScheduleTimes,
        #[serde(default)]
        timezone_policy: TimezonePolicy,
        #[serde(default)]
        tags: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pills_per_dose: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refill_reminder_days: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rxcui: Option<String>,
        created_at: i64,
        updated_at: i64,
    },
    #[serde(rename_all = "camelCase")]
    TemplateDeleted {
        template_id: String,
        deleted_at: i64,
    },
    /// Forward-compatibility fallback for `e2ee_v1` event types introduced by newer clients.
    #[serde(skip_serializing)]
    Unknown,
}

fn default_true() -> bool {
    true
}

fn default_priority() -> Priority {
    Priority::Normal
}

fn default_notice_resolution() -> NoticeResolution {
    NoticeResolution::None
}

fn legacy_time(value: &Value) -> Option<String> {
    let text = value.as_str()?;
    let (h, m) = text.split_once(':')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !(1..=2).contains(&h.len()) || m.len() != 2 || !digits(h) || !digits(m) {
        return None;
    }
    let (hour, minute): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    if hour > 23 || minute > 59 {
        return None;
    }
    Some(format!("{hour:02}:{minute:02}"))
}

fn legacy_times(value: Option<&Value>) -> Option<Vec<String>> {
    value?.as_array()?.iter().map(legacy_time).collect()
}

fn legacy_whole_in(value: &Value, range: std::ops::RangeInclusive<i64>) -> Option<i32> {
    whole(Some(value))
        .filter(|n| range.contains(n))
        .map(|n| n as i32)
}

fn legacy_opt_dose_units(value: Option<&Value>) -> Option<Option<f64>> {
    match value {
        None | Some(Value::Null) => Some(None),
        Some(v) => {
            let n = v.as_f64()?;
            (n.is_finite() && n > 0.0).then_some(Some(n))
        }
    }
}

/// Parses legacy Convex-format `ScheduleTimes` JSON (float64 numbers, unpadded `"H:MM"`).
pub(crate) fn schedule_from_legacy_json(value: &Value) -> Option<ScheduleTimes> {
    let o = value.as_object()?;
    let positive = 1..=i64::from(i32::MAX);
    match o.get("type")?.as_str()? {
        "daily" => legacy_times(o.get("times")).map(|times| ScheduleTimes::Daily { times }),
        "interval" => {
            let hours = whole(o.get("hours")).filter(|h| positive.contains(h))?;
            let start_at = whole(o.get("startAt"))?;
            Some(ScheduleTimes::Interval {
                hours: hours as i32,
                start_at,
            })
        }
        "weekly" => Some(ScheduleTimes::Weekly {
            days_of_week: o
                .get("daysOfWeek")?
                .as_array()?
                .iter()
                .map(|d| legacy_whole_in(d, 0..=6))
                .collect::<Option<Vec<_>>>()?,
            times: legacy_times(o.get("times"))?,
        }),
        "monthly" => Some(ScheduleTimes::Monthly {
            days_of_month: o
                .get("daysOfMonth")?
                .as_array()?
                .iter()
                .map(|d| legacy_whole_in(d, DAYS_OF_MONTH))
                .collect::<Option<Vec<_>>>()?,
            times: legacy_times(o.get("times"))?,
        }),
        "once" => whole(o.get("at")).map(|at| ScheduleTimes::Once { at }),
        "none" => Some(ScheduleTimes::None),
        "asNeeded" => {
            let gap = whole(o.get("minGapMinutes")).filter(|g| positive.contains(g))?;
            let max = match o.get("maxPer24h") {
                None => None,
                Some(m) => Some(whole(Some(m)).filter(|n| positive.contains(n))? as i32),
            };
            Some(ScheduleTimes::AsNeeded {
                min_gap_minutes: gap as i32,
                max_per_24h: max,
            })
        }
        "cycle" => {
            let anchor = o.get("anchorDate")?.as_str()?;
            parse_civil_date(anchor)?;
            let active_days = whole(o.get("activeDays")).filter(|d| positive.contains(d))? as i32;
            let off_days = whole(o.get("offDays")).filter(|d| positive.contains(d))? as i32;
            active_days.checked_add(off_days)?;
            let times = legacy_times(o.get("times"))?;
            let dose_units = legacy_opt_dose_units(o.get("doseUnits"))?;
            Some(ScheduleTimes::Cycle {
                anchor_date: anchor.to_string(),
                active_days,
                off_days,
                times,
                dose_units,
            })
        }
        "phased" => {
            let anchor = o.get("anchorDate")?.as_str()?;
            parse_civil_date(anchor)?;
            let arr = o.get("phases")?.as_array()?;
            let mut phases = Vec::with_capacity(arr.len());
            let mut total_days: i32 = 0;
            for item in arr {
                let p = item.as_object()?;
                let duration_days =
                    whole(p.get("durationDays")).filter(|d| positive.contains(d))? as i32;
                total_days = total_days.checked_add(duration_days)?;
                let times = match p.get("times") {
                    None | Some(Value::Null) => Vec::new(),
                    Some(v) => legacy_times(Some(v))?,
                };
                let dose_units = legacy_opt_dose_units(p.get("doseUnits"))?;
                phases.push(PhaseRule {
                    duration_days,
                    times,
                    dose_units,
                });
            }
            Some(ScheduleTimes::Phased {
                anchor_date: anchor.to_string(),
                phases,
            })
        }
        _ => None,
    }
}

fn parse_schedule_value(val: &Value) -> Result<ScheduleTimes, String> {
    if let Some(raw_str) = val.as_str() {
        let parsed: Value =
            serde_json::from_str(raw_str).map_err(|e| format!("Invalid schedule JSON: {e}"))?;
        return parse_schedule_value(&parsed);
    }
    if let Ok(s) = serde_json::from_value::<ScheduleTimes>(val.clone()) {
        return Ok(s);
    }
    if let Some(s) = schedule_from_legacy_json(val) {
        return Ok(s);
    }
    if let Some(s) = parse_schedule_times(Some(val)) {
        return Ok(s);
    }
    Err(format!("Unrecognized schedule shape: {val}"))
}

fn de_legacy_schedule<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<ScheduleTimes, D::Error> {
    let val = Value::deserialize(deserializer)?;
    parse_schedule_value(&val).map_err(serde::de::Error::custom)
}

fn de_legacy_strings<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<String>, D::Error> {
    let opt = Option::<Value>::deserialize(deserializer)?;
    match opt {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(s)) => {
            let parsed: Value = serde_json::from_str(&s).map_err(serde::de::Error::custom)?;
            serde_json::from_value(parsed).map_err(serde::de::Error::custom)
        }
        Some(v) => serde_json::from_value(v).map_err(serde::de::Error::custom),
    }
}

fn de_legacy_pauses<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<PauseWindow>, D::Error> {
    let opt = Option::<Value>::deserialize(deserializer)?;
    match opt {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(s)) => {
            let parsed: Value = serde_json::from_str(&s).map_err(serde::de::Error::custom)?;
            Ok(pauses_from_json(Some(&parsed)))
        }
        Some(v) => Ok(pauses_from_json(Some(&v))),
    }
}

fn de_legacy_overrides<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<OccurrenceOverride>, D::Error> {
    let opt = Option::<Value>::deserialize(deserializer)?;
    match opt {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(s)) => {
            let parsed: Value = serde_json::from_str(&s).map_err(serde::de::Error::custom)?;
            Ok(overrides_from_json(Some(&parsed)))
        }
        Some(v) => Ok(overrides_from_json(Some(&v))),
    }
}

fn de_legacy_notice_rules<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<NoticeRule>, D::Error> {
    let opt = Option::<Value>::deserialize(deserializer)?;
    match opt {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(s)) => {
            let parsed: Value = serde_json::from_str(&s).map_err(serde::de::Error::custom)?;
            Ok(notice_rules_from_json(Some(&parsed)))
        }
        Some(v) => Ok(notice_rules_from_json(Some(&v))),
    }
}

fn de_legacy_profile_id<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let opt = Option::<String>::deserialize(deserializer)?;
    Ok(normalize_profile_id(opt.as_deref()))
}

/// Legacy Room / Convex reminder row imported into deterministic events.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyReminder {
    pub id: String,
    pub user_id: String,
    #[serde(default = "default_profile_id", deserialize_with = "de_legacy_profile_id")]
    pub profile_id: String,
    pub kind: ReminderKind,
    pub name: String,
    #[serde(default)]
    pub rxcui: Option<String>,
    #[serde(default)]
    pub dosage: Option<String>,
    #[serde(default)]
    pub instructions: Option<String>,
    #[serde(deserialize_with = "de_legacy_schedule")]
    pub schedule: ScheduleTimes,
    #[serde(default)]
    pub timezone_policy: TimezonePolicy,
    #[serde(default = "default_priority")]
    pub priority: Priority,
    #[serde(default, deserialize_with = "de_legacy_strings")]
    pub tags: Vec<String>,
    #[serde(default)]
    pub pills_remaining: Option<f64>,
    #[serde(default)]
    pub pills_per_dose: Option<f64>,
    #[serde(default, deserialize_with = "flex_num::de_opt_i32")]
    pub refill_reminder_days: Option<i32>,
    #[serde(default, deserialize_with = "de_legacy_strings")]
    pub caregiver_ids: Vec<String>,
    #[serde(default = "default_true")]
    pub active: bool,
    #[serde(deserialize_with = "flex_num::de_i64")]
    pub created_at: i64,
    #[serde(deserialize_with = "flex_num::de_i64")]
    pub updated_at: i64,
    #[serde(default, deserialize_with = "de_legacy_pauses")]
    pub pauses: Vec<PauseWindow>,
    #[serde(default, deserialize_with = "de_legacy_overrides")]
    pub overrides: Vec<OccurrenceOverride>,
    #[serde(default, deserialize_with = "de_legacy_notice_rules")]
    pub notice_rules: Vec<NoticeRule>,
}

impl From<Reminder> for LegacyReminder {
    fn from(r: Reminder) -> Self {
        Self {
            id: r.id,
            user_id: r.user_id,
            profile_id: r.profile_id,
            kind: r.kind,
            name: r.name,
            rxcui: None,
            dosage: r.dosage,
            instructions: r.instructions,
            schedule: r.schedule,
            timezone_policy: r.timezone_policy,
            priority: r.priority,
            tags: r.tags,
            pills_remaining: r.pills_remaining,
            pills_per_dose: r.pills_per_dose,
            refill_reminder_days: r.refill_reminder_days,
            caregiver_ids: r.caregiver_ids,
            active: r.active,
            created_at: r.created_at,
            updated_at: r.updated_at,
            pauses: r.pauses,
            overrides: r.overrides,
            notice_rules: r.notice_rules,
        }
    }
}

/// Legacy Room / Convex reminder instance row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyInstance {
    pub id: String,
    pub reminder_id: String,
    pub user_id: String,
    pub reminder_kind: ReminderKind,
    #[serde(deserialize_with = "flex_num::de_i64")]
    pub scheduled_time: i64,
    pub status: InstanceStatus,
    #[serde(default, deserialize_with = "flex_num::de_opt_i64")]
    pub completed_at: Option<i64>,
    #[serde(default, deserialize_with = "flex_num::de_opt_i64")]
    pub snoozed_until: Option<i64>,
    #[serde(default, deserialize_with = "flex_num::de_i32")]
    pub snooze_count: i32,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub units_consumed: Option<f64>,
    #[serde(deserialize_with = "flex_num::de_i64")]
    pub created_at: i64,
    #[serde(deserialize_with = "flex_num::de_i64")]
    pub updated_at: i64,
}

impl From<ReminderInstance> for LegacyInstance {
    fn from(i: ReminderInstance) -> Self {
        Self {
            id: i.id,
            reminder_id: i.reminder_id,
            user_id: i.user_id,
            reminder_kind: i.reminder_kind,
            scheduled_time: i.scheduled_time,
            status: i.status,
            completed_at: i.completed_at,
            snoozed_until: i.snoozed_until,
            snooze_count: i.snooze_count,
            notes: i.notes,
            units_consumed: i.units_consumed,
            created_at: i.created_at,
            updated_at: i.updated_at,
        }
    }
}

/// Legacy Room / Convex notice row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyNotice {
    pub id: String,
    pub user_id: String,
    pub source_kind: SourceKind,
    pub source_value: String,
    pub title: String,
    #[serde(default)]
    pub sentence: Option<String>,
    #[serde(deserialize_with = "flex_num::de_i64")]
    pub received_at: i64,
    #[serde(default)]
    pub external_id: Option<String>,
    #[serde(default = "default_notice_resolution")]
    pub resolution: NoticeResolution,
    #[serde(default, deserialize_with = "flex_num::de_opt_i64")]
    pub resolved_at: Option<i64>,
    #[serde(deserialize_with = "flex_num::de_i64")]
    pub created_at: i64,
    #[serde(deserialize_with = "flex_num::de_i64")]
    pub updated_at: i64,
}

impl From<Notice> for LegacyNotice {
    fn from(n: Notice) -> Self {
        Self {
            id: n.id,
            user_id: n.user_id,
            source_kind: n.source_kind,
            source_value: n.source_value,
            title: n.title,
            sentence: n.sentence,
            received_at: n.received_at,
            external_id: n.external_id,
            resolution: n.resolution,
            resolved_at: n.resolved_at,
            created_at: n.created_at,
            updated_at: n.updated_at,
        }
    }
}

/// Legacy Room / Convex watched source row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyWatchSource {
    pub id: String,
    pub user_id: String,
    pub kind: SourceKind,
    pub value: String,
    pub label: String,
    #[serde(deserialize_with = "flex_num::de_i64")]
    pub created_at: i64,
    #[serde(deserialize_with = "flex_num::de_i64")]
    pub updated_at: i64,
}

impl From<WatchedSource> for LegacyWatchSource {
    fn from(w: WatchedSource) -> Self {
        Self {
            id: w.id,
            user_id: w.user_id,
            kind: w.kind,
            value: w.value,
            label: w.label,
            created_at: w.created_at,
            updated_at: w.updated_at,
        }
    }
}

/// Snapshot of legacy local Room / server rows to import into the event log.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacySnapshot {
    #[serde(default)]
    pub reminders: Vec<LegacyReminder>,
    #[serde(default)]
    pub instances: Vec<LegacyInstance>,
    #[serde(default)]
    pub notices: Vec<LegacyNotice>,
    #[serde(default)]
    pub watch_sources: Vec<LegacyWatchSource>,
}

/// Result summary of `import_legacy_snapshot`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub reminders_imported: i32,
    pub instances_imported: i32,
    pub notices_imported: i32,
    pub watch_sources_imported: i32,
    pub events_created: i32,
    pub events_skipped: i32,
}

/// Result summary of `ingest_remote`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct IngestReport {
    pub accepted: i32,
    pub duplicates: i32,
    pub rejected: i32,
    pub highest_server_seq: Option<i64>,
}

/// Server acknowledgement for a pushed `WireEvent`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushAck {
    pub event_id: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "flex_num::de_opt_i64"
    )]
    pub server_seq: Option<i64>,
}

//! Minimal test-only fixture decoders for the 11 domain golden fixture suites.

use serde::Deserialize;
use serde_json::Value;
use taskrx_core::domain::{
    DAYS_OF_MONTH, InstanceStatus, Notice, NoticeResolution, Priority, Reminder, ReminderInstance,
    ReminderKind, ScheduleTimes, SourceKind, default_profile_id, normalize_profile_id,
    notice_rules_from_json, overrides_from_json, pauses_from_json, whole,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FixtureReminder {
    local_id: String,
    user_id: String,
    #[serde(default)]
    profile_id: Option<String>,
    kind: String,
    name: String,
    dosage: Option<String>,
    instructions: Option<String>,
    schedule: Value,
    priority: String,
    #[serde(default)]
    tags: Vec<String>,
    pills_remaining: Option<f64>,
    pills_per_dose: Option<f64>,
    refill_reminder_days: Option<f64>,
    #[serde(default)]
    caregiver_ids: Vec<String>,
    active: bool,
    created_at: f64,
    updated_at: f64,
    pauses: Option<Value>,
    overrides: Option<Value>,
    notice_rules: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FixtureInstance {
    local_id: String,
    user_id: String,
    reminder_id: String,
    reminder_kind: String,
    scheduled_time: f64,
    status: String,
    completed_at: Option<f64>,
    snoozed_until: Option<f64>,
    #[serde(default)]
    snooze_count: f64,
    notes: Option<String>,
    #[serde(default)]
    units_consumed: Option<f64>,
    created_at: f64,
    updated_at: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FixtureNotice {
    local_id: String,
    user_id: String,
    source_kind: String,
    source_value: String,
    title: String,
    sentence: Option<String>,
    received_at: f64,
    external_id: Option<String>,
    resolution: String,
    resolved_at: Option<f64>,
    created_at: f64,
    updated_at: f64,
}

fn fixture_time(value: &Value) -> Option<String> {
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

fn fixture_times(value: Option<&Value>) -> Option<Vec<String>> {
    value?.as_array()?.iter().map(fixture_time).collect()
}

fn whole_in(value: &Value, range: std::ops::RangeInclusive<i64>) -> Option<i32> {
    whole(Some(value))
        .filter(|n| range.contains(n))
        .map(|n| n as i32)
}

pub fn schedule_from_fixture(value: Option<&Value>) -> Option<ScheduleTimes> {
    let o = value?.as_object()?;
    let positive = 1..=i64::from(i32::MAX);
    match o.get("type")?.as_str()? {
        "daily" => fixture_times(o.get("times")).map(|times| ScheduleTimes::Daily { times }),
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
                .map(|d| whole_in(d, 0..=6))
                .collect::<Option<Vec<_>>>()?,
            times: fixture_times(o.get("times"))?,
        }),
        "monthly" => Some(ScheduleTimes::Monthly {
            days_of_month: o
                .get("daysOfMonth")?
                .as_array()?
                .iter()
                .map(|d| whole_in(d, DAYS_OF_MONTH))
                .collect::<Option<Vec<_>>>()?,
            times: fixture_times(o.get("times"))?,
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
        _ => None,
    }
}

pub fn schedule_to_fixture(schedule: &ScheduleTimes) -> Value {
    serde_json::to_value(schedule).expect("ScheduleTimes serializes cleanly")
}

pub fn reminder_from_fixture(doc: &Value) -> Result<Reminder, String> {
    let f: FixtureReminder = serde_json::from_value(doc.clone()).map_err(|e| e.to_string())?;
    let kind = ReminderKind::from_wire(&f.kind).ok_or("a reminder of an unknown kind")?;
    Ok(Reminder {
        id: f.local_id,
        user_id: f.user_id,
        profile_id: f
            .profile_id
            .as_deref()
            .map(|p| normalize_profile_id(Some(p)))
            .unwrap_or_else(default_profile_id),
        kind,
        name: f.name,
        dosage: f.dosage,
        instructions: f.instructions,
        schedule: schedule_from_fixture(Some(&f.schedule)).unwrap_or(ScheduleTimes::None),
        timezone_policy: taskrx_core::domain::TimezonePolicy::FollowLocalClock,
        priority: Priority::from_wire(&f.priority).unwrap_or(Priority::Normal),
        tags: f.tags,
        pills_remaining: f.pills_remaining,
        pills_per_dose: f.pills_per_dose,
        refill_reminder_days: f.refill_reminder_days.map(|d| d as i32),
        caregiver_ids: f.caregiver_ids,
        active: f.active,
        created_at: f.created_at as i64,
        updated_at: f.updated_at as i64,
        pauses: pauses_from_json(f.pauses.as_ref()),
        overrides: overrides_from_json(f.overrides.as_ref()),
        notice_rules: notice_rules_from_json(f.notice_rules.as_ref()),
    })
}

pub fn instances_from_fixture(list: &Value) -> Result<Vec<ReminderInstance>, String> {
    let docs: Vec<FixtureInstance> =
        serde_json::from_value(list.clone()).map_err(|e| e.to_string())?;
    docs.into_iter()
        .map(|d| {
            Ok(ReminderInstance {
                id: d.local_id,
                reminder_id: d.reminder_id,
                user_id: d.user_id,
                reminder_kind: ReminderKind::from_wire(&d.reminder_kind)
                    .ok_or("an instance of an unknown kind or status")?,
                scheduled_time: d.scheduled_time as i64,
                status: InstanceStatus::from_wire(&d.status)
                    .ok_or("an instance of an unknown kind or status")?,
                completed_at: d.completed_at.map(|v| v as i64),
                snoozed_until: d.snoozed_until.map(|v| v as i64),
                snooze_count: d.snooze_count as i32,
                notes: d.notes,
                units_consumed: d.units_consumed,
                created_at: d.created_at as i64,
                updated_at: d.updated_at as i64,
            })
        })
        .collect()
}

pub fn notice_from_fixture(doc: &Value) -> Result<Notice, String> {
    let d: FixtureNotice = serde_json::from_value(doc.clone()).map_err(|e| e.to_string())?;
    Ok(Notice {
        id: d.local_id,
        user_id: d.user_id,
        source_kind: SourceKind::from_wire(&d.source_kind)
            .ok_or("a notice of an unknown kind")?,
        source_value: d.source_value,
        title: d.title,
        sentence: d.sentence,
        received_at: d.received_at as i64,
        external_id: d.external_id,
        resolution: NoticeResolution::from_wire(&d.resolution)
            .ok_or("a notice of an unknown resolution")?,
        resolved_at: d.resolved_at.map(|v| v as i64),
        created_at: d.created_at as i64,
        updated_at: d.updated_at as i64,
    })
}

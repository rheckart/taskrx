//! The JSON a `sync_queue` row carries. Kotlin: `core/sync/SyncPayloads.kt`.

use serde_json::{Map, Value, json};

use crate::domain::{
    InstanceStatus, NoticeResolution, NoticeRule, OccurrenceOverride, PauseWindow, Priority,
    ReminderKind, ScheduleTimes, SourceKind, notice_rules_to_json, overrides_to_json,
    pauses_to_json,
};
use crate::sync::server_schedule::schedule_to_server;

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SyncReminderPayloadInput {
    pub local_id: String,
    pub user_id: String,
    pub kind: ReminderKind,
    pub name: String,
    pub rxcui: Option<String>,
    pub dosage: Option<String>,
    pub instructions: Option<String>,
    pub schedule: ScheduleTimes,
    pub priority: Option<Priority>,
    pub tags: Option<Vec<String>>,
    pub pills_remaining: Option<f64>,
    pub pills_per_dose: Option<f64>,
    pub refill_reminder_days: Option<i32>,
    pub caregiver_ids: Option<Vec<String>>,
    pub active: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub pauses: Option<Vec<PauseWindow>>,
    pub overrides: Option<Vec<OccurrenceOverride>>,
    pub notice_rules: Option<Vec<NoticeRule>>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SyncNoticePayloadInput {
    pub local_id: String,
    pub user_id: String,
    pub source_kind: SourceKind,
    pub source_value: String,
    pub title: String,
    pub sentence: Option<String>,
    pub received_at: i64,
    pub external_id: Option<String>,
    pub resolution: NoticeResolution,
    pub resolved_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SyncWatchSourcePayloadInput {
    pub local_id: String,
    pub user_id: String,
    pub kind: SourceKind,
    pub value: String,
    pub label: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SyncInstancePayloadInput {
    pub local_id: String,
    pub user_id: String,
    pub reminder_id: String,
    pub reminder_kind: ReminderKind,
    pub scheduled_time: i64,
    pub status: InstanceStatus,
    pub completed_at: Option<i64>,
    pub snoozed_until: Option<i64>,
    pub snooze_count: i32,
    pub notes: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

pub fn schedule_for_server(schedule: &ScheduleTimes) -> Value {
    schedule_to_server(schedule)
}

pub fn reminder_payload(input: &SyncReminderPayloadInput) -> Value {
    json!({
        "localId": input.local_id,
        "userId": input.user_id,
        "kind": input.kind.wire(),
        "name": input.name,
        "rxcui": input.rxcui,
        "dosage": input.dosage,
        "instructions": input.instructions,
        "schedule": schedule_for_server(&input.schedule),
        "priority": input.priority.map(Priority::wire),
        "tags": input.tags,
        "pillsRemaining": input.pills_remaining,
        "pillsPerDose": input.pills_per_dose,
        "refillReminderDays": input.refill_reminder_days,
        "caregiverIds": input.caregiver_ids,
        "active": input.active,
        "createdAt": input.created_at,
        "updatedAt": input.updated_at,
        "pauses": input.pauses.as_deref().map(pauses_to_json).unwrap_or(Value::Null),
        "overrides": input.overrides.as_deref().map(overrides_to_json).unwrap_or(Value::Null),
        "noticeRules": input.notice_rules.as_deref().map(notice_rules_to_json).unwrap_or(Value::Null),
    })
}

pub fn reminder_delete_payload(local_id: &str, user_id: &str, deleted_at: i64) -> Value {
    json!({
        "localId": local_id,
        "userId": user_id,
        "deletedAt": deleted_at,
    })
}

pub fn notice_payload(input: &SyncNoticePayloadInput) -> Value {
    json!({
        "localId": input.local_id,
        "userId": input.user_id,
        "sourceKind": input.source_kind.wire(),
        "sourceValue": input.source_value,
        "title": input.title,
        "sentence": input.sentence,
        "receivedAt": input.received_at,
        "externalId": input.external_id,
        "resolution": input.resolution.wire(),
        "resolvedAt": input.resolved_at,
        "createdAt": input.created_at,
        "updatedAt": input.updated_at,
    })
}

pub fn watch_source_payload(input: &SyncWatchSourcePayloadInput) -> Value {
    json!({
        "localId": input.local_id,
        "userId": input.user_id,
        "kind": input.kind.wire(),
        "value": input.value,
        "label": input.label,
        "createdAt": input.created_at,
        "updatedAt": input.updated_at,
    })
}

pub fn notice_delete_payload(user_id: &str, deleted_at: i64, convex_id: Option<&str>) -> Value {
    let mut map = Map::new();
    map.insert("userId".into(), json!(user_id));
    map.insert("deletedAt".into(), json!(deleted_at));
    if let Some(id) = convex_id {
        map.insert("convexId".into(), json!(id));
    }
    Value::Object(map)
}

pub fn watch_source_delete_payload(
    user_id: &str,
    deleted_at: i64,
    convex_id: Option<&str>,
) -> Value {
    let mut map = Map::new();
    map.insert("userId".into(), json!(user_id));
    map.insert("deletedAt".into(), json!(deleted_at));
    if let Some(id) = convex_id {
        map.insert("convexId".into(), json!(id));
    }
    Value::Object(map)
}

pub fn instance_payload(input: &SyncInstancePayloadInput) -> Value {
    json!({
        "localId": input.local_id,
        "userId": input.user_id,
        "reminderId": input.reminder_id,
        "reminderKind": input.reminder_kind.wire(),
        "scheduledTime": input.scheduled_time,
        "status": input.status.wire(),
        "completedAt": input.completed_at,
        "snoozedUntil": input.snoozed_until,
        "snoozeCount": input.snooze_count,
        "notes": input.notes,
        "createdAt": input.created_at,
        "updatedAt": input.updated_at,
    })
}

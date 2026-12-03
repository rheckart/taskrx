//! One-time zero-data-loss Convex -> Relay migrator (`taskrx-relay migrate-convex`).
//!
//! Reads either a `npx convex export` directory (`<table>/documents.jsonl`) or a single JSON
//! snapshot file, resolves Convex `_id` -> `localId` foreign keys, encrypts all records via
//! `taskrx_core::events::EventStore::import_legacy_snapshot`, and idempotently writes the
//! encrypted envelopes, user mailbox pubkey, email watch senders, and mailbox cursor into
//! the relay SQLite database.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use taskrx_core::domain::{SourceKind, normalize_source_value, whole};
use taskrx_core::events::{EventStore, ImportReport, LegacySnapshot, MasterKey};

use crate::RelayError;
use crate::auth::normalize_email;
use crate::db::RelayDb;

#[derive(Debug, Clone)]
pub struct MigrateArgs {
    pub input: PathBuf,
    pub email: String,
    pub user_id: Option<String>,
    pub recovery_key: String,
    pub db: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationReport {
    pub user_id: String,
    pub email: String,
    pub reminders_imported: usize,
    pub instances_imported: usize,
    pub notices_imported: usize,
    pub watch_sources_imported: usize,
    pub total_events: usize,
    pub events_inserted: usize,
    pub events_skipped: usize,
    pub latest_seq: i64,
    pub watched_emails_count: usize,
    pub mailbox_cursor: Option<i64>,
}

struct ParsedConvexExport {
    reminders: Vec<Map<String, Value>>,
    instances: Vec<Map<String, Value>>,
    notices: Vec<Map<String, Value>>,
    watch_sources: Vec<Map<String, Value>>,
    mailbox_cursor: Option<i64>,
}

/// Runs the Convex -> Relay migration synchronously against `args.db`.
pub fn run_migration(args: &MigrateArgs, now_ms: i64) -> Result<MigrationReport, RelayError> {
    let email = normalize_email(&args.email)?;
    let master_key = MasterKey::from_recovery_key(&args.recovery_key)?;
    let mailbox_pubkey = master_key.mailbox_pubkey_base64();

    let export = load_convex_export(&args.input)?;
    let db = RelayDb::open(&args.db)?;

    let user_id = db.upsert_migrated_user(
        args.user_id.as_deref(),
        &email,
        &mailbox_pubkey,
        now_ms,
    )?;

    let snapshot = build_legacy_snapshot(&export, &user_id)?;

    let store = EventStore::open_in_memory(master_key, "convex-migrator")?;
    let import_report: ImportReport = store.import_legacy_snapshot(&snapshot, now_ms)?;

    let projected_reminders = store.list_reminders(&user_id, None, true)?;
    let projected_instances = store.list_instances(&user_id, None, None, None, None, None)?;
    let projected_notices = store.list_notices(&user_id, None)?;
    let projected_watch_sources = store.list_watch_sources(&user_id)?;

    if projected_reminders.len() != snapshot.reminders.len() {
        return Err(RelayError::Internal(format!(
            "Verification mismatch: expected {} reminders, projected {}",
            snapshot.reminders.len(),
            projected_reminders.len()
        )));
    }
    if projected_instances.len() != snapshot.instances.len() {
        return Err(RelayError::Internal(format!(
            "Verification mismatch: expected {} instances, projected {}",
            snapshot.instances.len(),
            projected_instances.len()
        )));
    }
    if projected_notices.len() != snapshot.notices.len() {
        return Err(RelayError::Internal(format!(
            "Verification mismatch: expected {} notices, projected {}",
            snapshot.notices.len(),
            projected_notices.len()
        )));
    }
    if projected_watch_sources.len() != snapshot.watch_sources.len() {
        return Err(RelayError::Internal(format!(
            "Verification mismatch: expected {} watch_sources, projected {}",
            snapshot.watch_sources.len(),
            projected_watch_sources.len()
        )));
    }

    // Verify supply counts did not double-deduct across imported completed doses.
    let projected_map: HashMap<String, Option<f64>> = projected_reminders
        .iter()
        .map(|r| (r.id.clone(), r.pills_remaining))
        .collect();
    for rem in &snapshot.reminders {
        if let Some(expected) = rem.pills_remaining {
            let actual = projected_map.get(&rem.id).copied().flatten();
            let matches = actual.is_some_and(|v| (v - expected).abs() < 1e-9);
            if !matches {
                return Err(RelayError::Internal(format!(
                    "Supply verification mismatch on reminder '{}': expected {:?}, got {:?}",
                    rem.id,
                    Some(expected),
                    actual
                )));
            }
        }
    }

    let wire_events = store.pending_events()?;
    let total_events = wire_events.len();
    let inserted = db.append_events(&user_id, wire_events, now_ms)?;
    let events_inserted = inserted.inserted.len();
    let events_skipped = total_events.saturating_sub(events_inserted);

    let mut watched_emails = Vec::new();
    let mut seen_emails = HashSet::new();
    for ws in &snapshot.watch_sources {
        if ws.kind == SourceKind::Email
            && let Some(norm) = normalize_source_value(SourceKind::Email, &ws.value)
            && seen_emails.insert(norm.clone())
        {
            watched_emails.push(norm);
        }
    }
    db.add_watched_emails(&user_id, &watched_emails)?;

    if let Some(cursor) = export.mailbox_cursor {
        db.advance_mailbox_cursor_if_newer(cursor, now_ms)?;
    }

    Ok(MigrationReport {
        user_id,
        email,
        reminders_imported: usize::try_from(import_report.reminders_imported).unwrap_or(0),
        instances_imported: usize::try_from(import_report.instances_imported).unwrap_or(0),
        notices_imported: usize::try_from(import_report.notices_imported).unwrap_or(0),
        watch_sources_imported: usize::try_from(import_report.watch_sources_imported).unwrap_or(0),
        total_events,
        events_inserted,
        events_skipped,
        latest_seq: inserted.latest_seq,
        watched_emails_count: watched_emails.len(),
        mailbox_cursor: export.mailbox_cursor,
    })
}

fn load_convex_export(input: &Path) -> Result<ParsedConvexExport, RelayError> {
    if !input.exists() {
        return Err(RelayError::BadRequest(format!(
            "Migration input path does not exist: {}",
            input.display()
        )));
    }

    if input.is_dir() {
        load_convex_export_dir(input)
    } else {
        load_convex_export_json(input)
    }
}

fn find_table_jsonl(dir: &Path, table: &str) -> Option<PathBuf> {
    let nested = dir.join(table).join("documents.jsonl");
    if nested.is_file() {
        return Some(nested);
    }
    let flat = dir.join(format!("{table}.jsonl"));
    if flat.is_file() {
        return Some(flat);
    }
    None
}

fn read_jsonl_objects(path: &Path) -> Result<Vec<Map<String, Value>>, RelayError> {
    let raw = fs::read_to_string(path)?;
    let mut rows = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let val: Value = serde_json::from_str(trimmed).map_err(|e| {
            RelayError::BadRequest(format!(
                "Invalid JSONL in {} line {}: {e}",
                path.display(),
                idx + 1
            ))
        })?;
        let obj = val.as_object().cloned().ok_or_else(|| {
            RelayError::BadRequest(format!(
                "Expected JSON object in {} line {}",
                path.display(),
                idx + 1
            ))
        })?;
        rows.push(obj);
    }
    Ok(rows)
}

fn load_convex_export_dir(dir: &Path) -> Result<ParsedConvexExport, RelayError> {
    let rem_path = find_table_jsonl(dir, "reminders");
    let inst_path = find_table_jsonl(dir, "reminderInstances");
    let notice_path = find_table_jsonl(dir, "notices");
    let ws_path = find_table_jsonl(dir, "watchSources");
    let ms_path = find_table_jsonl(dir, "mailboxState");

    if rem_path.is_none()
        && inst_path.is_none()
        && notice_path.is_none()
        && ws_path.is_none()
        && ms_path.is_none()
    {
        return Err(RelayError::BadRequest(format!(
            "Directory {} does not contain Convex export tables (expected <table>/documents.jsonl)",
            dir.display()
        )));
    }

    let reminders = rem_path.as_deref().map(read_jsonl_objects).transpose()?.unwrap_or_default();
    let instances = inst_path.as_deref().map(read_jsonl_objects).transpose()?.unwrap_or_default();
    let notices = notice_path.as_deref().map(read_jsonl_objects).transpose()?.unwrap_or_default();
    let watch_sources = ws_path.as_deref().map(read_jsonl_objects).transpose()?.unwrap_or_default();
    let mailbox_rows = ms_path.as_deref().map(read_jsonl_objects).transpose()?.unwrap_or_default();

    let mailbox_cursor = extract_max_cursor(&mailbox_rows);

    Ok(ParsedConvexExport {
        reminders,
        instances,
        notices,
        watch_sources,
        mailbox_cursor,
    })
}

fn load_convex_export_json(path: &Path) -> Result<ParsedConvexExport, RelayError> {
    let raw = fs::read_to_string(path)?;
    let root: Value = serde_json::from_str(&raw)?;
    let obj = root.as_object().ok_or_else(|| {
        RelayError::BadRequest("JSON snapshot root must be a JSON object".to_string())
    })?;

    let reminders = extract_object_array(obj.get("reminders"), "reminders")?;
    let instances = if obj.contains_key("reminderInstances") {
        extract_object_array(obj.get("reminderInstances"), "reminderInstances")?
    } else {
        extract_object_array(obj.get("instances"), "instances")?
    };
    let notices = extract_object_array(obj.get("notices"), "notices")?;
    let watch_sources = extract_object_array(obj.get("watchSources"), "watchSources")?;

    let mailbox_cursor = match obj.get("mailboxState") {
        None | Some(Value::Null) => None,
        Some(Value::Object(m)) => extract_cursor_from_map(m),
        Some(Value::Array(arr)) => {
            let rows: Vec<Map<String, Value>> =
                arr.iter().filter_map(|v| v.as_object().cloned()).collect();
            extract_max_cursor(&rows)
        }
        Some(_) => {
            return Err(RelayError::BadRequest(
                "mailboxState must be an object, array, or null".to_string(),
            ));
        }
    };

    Ok(ParsedConvexExport {
        reminders,
        instances,
        notices,
        watch_sources,
        mailbox_cursor,
    })
}

fn extract_object_array(
    value: Option<&Value>,
    field: &str,
) -> Result<Vec<Map<String, Value>>, RelayError> {
    let Some(val) = value else {
        return Ok(Vec::new());
    };
    if val.is_null() {
        return Ok(Vec::new());
    }
    let arr = val.as_array().ok_or_else(|| {
        RelayError::BadRequest(format!("Snapshot field '{field}' must be an array"))
    })?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let obj = item.as_object().cloned().ok_or_else(|| {
            RelayError::BadRequest(format!("Snapshot '{field}' entries must be JSON objects"))
        })?;
        out.push(obj);
    }
    Ok(out)
}

fn extract_cursor_from_map(map: &Map<String, Value>) -> Option<i64> {
    whole(map.get("cursor"))
}

fn extract_max_cursor(rows: &[Map<String, Value>]) -> Option<i64> {
    rows.iter().filter_map(extract_cursor_from_map).max()
}

fn doc_local_id(doc: &Map<String, Value>) -> Result<String, RelayError> {
    if let Some(local_id) = doc
        .get("localId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Ok(local_id.to_string());
    }
    if let Some(id) = doc
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Ok(id.to_string());
    }
    if let Some(convex_id) = doc
        .get("_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Ok(convex_id.to_string());
    }
    Err(RelayError::BadRequest(
        "Convex document is missing localId, id, and _id".to_string(),
    ))
}

fn ensure_timestamps(doc: &mut Map<String, Value>) {
    if !doc.contains_key("createdAt")
        && let Some(ct) = doc.get("_creationTime").cloned()
    {
        doc.insert("createdAt".to_string(), ct);
    }
    if !doc.contains_key("updatedAt")
        && let Some(ca) = doc.get("createdAt").cloned()
    {
        doc.insert("updatedAt".to_string(), ca);
    }
}

fn build_legacy_snapshot(
    export: &ParsedConvexExport,
    target_user_id: &str,
) -> Result<LegacySnapshot, RelayError> {
    let mut reminder_id_map: HashMap<String, String> = HashMap::new();
    let mut known_reminder_local_ids: HashSet<String> = HashSet::new();

    for doc in &export.reminders {
        let local_id = doc_local_id(doc)?;
        known_reminder_local_ids.insert(local_id.clone());
        if let Some(convex_id) = doc
            .get("_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            reminder_id_map.insert(convex_id.to_string(), local_id);
        }
    }

    let mut notice_id_map: HashMap<String, String> = HashMap::new();
    for doc in &export.notices {
        let local_id = doc_local_id(doc)?;
        if let Some(convex_id) = doc
            .get("_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            notice_id_map.insert(convex_id.to_string(), local_id);
        }
    }

    let mut reminders_out = Vec::with_capacity(export.reminders.len());
    for raw_doc in &export.reminders {
        let mut doc = raw_doc.clone();
        let local_id = doc_local_id(&doc)?;
        doc.insert("id".to_string(), Value::String(local_id));
        doc.insert("userId".to_string(), Value::String(target_user_id.to_string()));
        ensure_timestamps(&mut doc);

        if doc.get("deletedAt").is_some_and(|v| !v.is_null()) {
            doc.insert("active".to_string(), Value::Bool(false));
        }

        if let Some(Value::Array(overrides)) = doc.get_mut("overrides") {
            for ov in overrides.iter_mut() {
                if let Some(ov_obj) = ov.as_object_mut()
                    && let Some(nid) = ov_obj.get("noticeId").and_then(Value::as_str)
                    && let Some(mapped) = notice_id_map.get(nid)
                {
                    ov_obj.insert("noticeId".to_string(), Value::String(mapped.clone()));
                }
            }
        }

        reminders_out.push(Value::Object(doc));
    }

    let mut instances_out = Vec::with_capacity(export.instances.len());
    for raw_doc in &export.instances {
        let mut doc = raw_doc.clone();
        let local_id = doc_local_id(&doc)?;
        doc.insert("id".to_string(), Value::String(local_id));
        doc.insert("userId".to_string(), Value::String(target_user_id.to_string()));
        ensure_timestamps(&mut doc);

        let raw_rid = doc
            .get("reminderId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                RelayError::BadRequest("Convex reminderInstance is missing reminderId".to_string())
            })?
            .to_string();

        let resolved_rid = if let Some(mapped) = reminder_id_map.get(&raw_rid) {
            mapped.clone()
        } else if known_reminder_local_ids.contains(&raw_rid) {
            raw_rid
        } else {
            return Err(RelayError::BadRequest(format!(
                "Convex reminderInstance references unknown reminderId '{raw_rid}'"
            )));
        };
        doc.insert("reminderId".to_string(), Value::String(resolved_rid));
        instances_out.push(Value::Object(doc));
    }

    let mut notices_out = Vec::with_capacity(export.notices.len());
    for raw_doc in &export.notices {
        let mut doc = raw_doc.clone();
        let local_id = doc_local_id(&doc)?;
        doc.insert("id".to_string(), Value::String(local_id));
        doc.insert("userId".to_string(), Value::String(target_user_id.to_string()));
        ensure_timestamps(&mut doc);
        notices_out.push(Value::Object(doc));
    }

    let mut watch_sources_out = Vec::with_capacity(export.watch_sources.len());
    for raw_doc in &export.watch_sources {
        let mut doc = raw_doc.clone();
        let local_id = doc_local_id(&doc)?;
        doc.insert("id".to_string(), Value::String(local_id));
        doc.insert("userId".to_string(), Value::String(target_user_id.to_string()));
        ensure_timestamps(&mut doc);
        watch_sources_out.push(Value::Object(doc));
    }

    let snapshot_val = serde_json::json!({
        "reminders": reminders_out,
        "instances": instances_out,
        "notices": notices_out,
        "watchSources": watch_sources_out,
    });

    serde_json::from_value(snapshot_val)
        .map_err(|e| RelayError::BadRequest(format!("Failed to parse Convex snapshot: {e}")))
}

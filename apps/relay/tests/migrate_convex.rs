use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::json;
use taskrx_core::domain::{
    InstanceStatus, NoticeResolution, NoticeRule, OccurrenceOverride, PauseWindow, Priority,
    ReminderKind, ScheduleTimes, SourceKind,
};
use taskrx_core::events::{EventStore, MasterKey};
use uuid::Uuid;

use taskrx_relay::db::RelayDb;
use taskrx_relay::migrate::{MigrateArgs, run_migration};

struct TempWorkspace {
    path: PathBuf,
}

impl TempWorkspace {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!("{prefix}_{}", Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn migrate_convex_export_directory_zero_data_loss_and_idempotency() {
    let ws = TempWorkspace::new("taskrx_migrate_dir");
    let export_dir = ws.path().join("convex_export");
    for table in [
        "reminders",
        "reminderInstances",
        "notices",
        "watchSources",
        "mailboxState",
    ] {
        fs::create_dir_all(export_dir.join(table)).unwrap();
    }

    let med_convex_id = "k17_convex_med_1";
    let task_convex_id = "k17_convex_task_1";
    let deleted_convex_id = "k17_convex_deleted_1";
    let notice_convex_id = "k57_convex_notice_1";

    // Reminders JSONL using Convex float64 numbers, _id references, rxcui, pauses, overrides, noticeRules
    let reminders_jsonl = [
        json!({
            "_id": med_convex_id,
            "_creationTime": 1_700_000_000_000.0,
            "userId": "clerk_user_abc",
            "localId": "rem-med-local-1",
            "kind": "medication",
            "name": "Metformin",
            "rxcui": "6809",
            "dosage": "500mg",
            "instructions": "Take with dinner",
            "schedule": { "type": "interval", "hours": 12.0, "startAt": 1_700_000_000_000.0 },
            "priority": "high",
            "tags": ["diabetes", "daily"],
            "pillsRemaining": 26.0,
            "pillsPerDose": 2.0,
            "refillReminderDays": 7.0,
            "caregiverIds": ["cg_1"],
            "active": true,
            "createdAt": 1_700_000_000_000.0,
            "updatedAt": 1_700_000_500_000.0,
            "pauses": [{ "from": 1_700_100_000_000.0, "until": 1_700_200_000_000.0 }],
            "noticeRules": [{
                "sourceKind": "email",
                "sourceValue": "rx@pharmacy.org",
                "terms": ["refill", "pickup"]
            }]
        }),
        json!({
            "_id": task_convex_id,
            "_creationTime": 1_700_000_010_000.0,
            "userId": "clerk_user_abc",
            "localId": "rem-task-local-1",
            "kind": "task",
            "name": "Water bill",
            "schedule": { "type": "weekly", "daysOfWeek": [1.0, 4.0], "times": ["09:00"] },
            "priority": "normal",
            "tags": ["bills"],
            "caregiverIds": [],
            "active": true,
            "createdAt": 1_700_000_010_000.0,
            "updatedAt": 1_700_000_600_000.0,
            "overrides": [{ "from": 1_700_500_000_000.0, "to": 1_700_600_000_000.0, "noticeId": notice_convex_id }]
        }),
        json!({
            "_id": deleted_convex_id,
            "_creationTime": 1_699_000_000_000.0,
            "userId": "clerk_user_abc",
            "localId": "rem-old-local-1",
            "kind": "task",
            "name": "Old task",
            "schedule": { "type": "none" },
            "priority": "low",
            "tags": [],
            "caregiverIds": [],
            "active": true,
            "deletedAt": 1_699_500_000_000.0,
            "createdAt": 1_699_000_000_000.0,
            "updatedAt": 1_699_500_000_000.0
        }),
    ]
    .into_iter()
    .map(|v| serde_json::to_string(&v).unwrap())
    .collect::<Vec<_>>()
    .join("\n");
    fs::write(export_dir.join("reminders/documents.jsonl"), reminders_jsonl).unwrap();

    // reminderInstances reference Convex _id (k17_convex_med_1, k17_convex_task_1)
    let instances_jsonl = [
        json!({
            "_id": "inst_c_1",
            "userId": "clerk_user_abc",
            "localId": "inst-med-completed-1",
            "reminderId": med_convex_id,
            "reminderKind": "medication",
            "scheduledTime": 1_700_010_000_000.0,
            "status": "completed",
            "completedAt": 1_700_010_060_000.0,
            "snoozeCount": 0.0,
            "createdAt": 1_700_010_000_000.0,
            "updatedAt": 1_700_010_060_000.0
        }),
        json!({
            "_id": "inst_c_2",
            "userId": "clerk_user_abc",
            "localId": "inst-med-completed-2",
            "reminderId": med_convex_id,
            "reminderKind": "medication",
            "scheduledTime": 1_700_053_200_000.0,
            "status": "completed",
            "completedAt": 1_700_053_250_000.0,
            "snoozeCount": 1.0,
            "notes": "after meal",
            "createdAt": 1_700_053_200_000.0,
            "updatedAt": 1_700_053_250_000.0
        }),
        json!({
            "_id": "inst_c_3",
            "userId": "clerk_user_abc",
            "localId": "inst-task-snoozed-1",
            "reminderId": task_convex_id,
            "reminderKind": "task",
            "scheduledTime": 1_700_600_000_000.0,
            "status": "snoozed",
            "snoozedUntil": 1_700_601_800_000.0,
            "snoozeCount": 2.0,
            "createdAt": 1_700_600_000_000.0,
            "updatedAt": 1_700_600_100_000.0
        }),
    ]
    .into_iter()
    .map(|v| serde_json::to_string(&v).unwrap())
    .collect::<Vec<_>>()
    .join("\n");
    fs::write(
        export_dir.join("reminderInstances/documents.jsonl"),
        instances_jsonl,
    )
    .unwrap();

    let notices_jsonl = serde_json::to_string(&json!({
        "_id": notice_convex_id,
        "userId": "clerk_user_abc",
        "localId": "notice-local-1",
        "sourceKind": "email",
        "sourceValue": "billing@citywater.gov",
        "title": "Due date changed",
        "sentence": "Due date moved to November 20.",
        "receivedAt": 1_700_400_000_000.0,
        "externalId": "jmap-ext-1",
        "resolution": "applied",
        "resolvedAt": 1_700_450_000_000.0,
        "createdAt": 1_700_400_000_000.0,
        "updatedAt": 1_700_450_000_000.0
    }))
    .unwrap();
    fs::write(export_dir.join("notices/documents.jsonl"), notices_jsonl).unwrap();

    let watch_sources_jsonl = [
        json!({
            "_id": "ws_c_1",
            "userId": "clerk_user_abc",
            "localId": "ws-email-1",
            "kind": "email",
            "value": "Billing@CityWater.GOV",
            "label": "City Water",
            "createdAt": 1_700_000_000_000.0,
            "updatedAt": 1_700_000_000_000.0
        }),
        json!({
            "_id": "ws_c_2",
            "userId": "clerk_user_abc",
            "localId": "ws-app-1",
            "kind": "app",
            "value": "com.pharmacy.app",
            "label": "Pharmacy App",
            "createdAt": 1_700_000_100_000.0,
            "updatedAt": 1_700_000_100_000.0
        }),
    ]
    .into_iter()
    .map(|v| serde_json::to_string(&v).unwrap())
    .collect::<Vec<_>>()
    .join("\n");
    fs::write(
        export_dir.join("watchSources/documents.jsonl"),
        watch_sources_jsonl,
    )
    .unwrap();

    let mailbox_state_jsonl = serde_json::to_string(&json!({
        "_id": "ms_1",
        "cursor": 1_700_999_000_000.0,
        "updatedAt": 1_700_999_000_000.0
    }))
    .unwrap();
    fs::write(
        export_dir.join("mailboxState/documents.jsonl"),
        mailbox_state_jsonl,
    )
    .unwrap();

    let master_key = MasterKey::generate();
    let recovery_key = master_key.to_recovery_key();
    let db_path = ws.path().join("relay.db");

    let report1 = run_migration(
        &MigrateArgs {
            input: export_dir.clone(),
            email: "Rob@Example.COM".to_string(),
            user_id: Some("usr_rob_custom".to_string()),
            recovery_key: recovery_key.clone(),
            db: db_path.clone(),
        },
        1_701_000_000_000,
    )
    .unwrap();

    assert_eq!(report1.user_id, "usr_rob_custom");
    assert_eq!(report1.email, "rob@example.com");
    assert_eq!(report1.reminders_imported, 3);
    assert_eq!(report1.instances_imported, 3);
    assert_eq!(report1.notices_imported, 1);
    assert_eq!(report1.watch_sources_imported, 2);
    // 3 reminders + 1 supply + 3 instances + 1 notice + 2 watch sources = 10 events
    assert_eq!(report1.total_events, 10);
    assert_eq!(report1.events_inserted, 10);
    assert_eq!(report1.events_skipped, 0);
    assert_eq!(report1.latest_seq, 10);
    assert_eq!(report1.watched_emails_count, 1);
    assert_eq!(report1.mailbox_cursor, Some(1_700_999_000_000));

    // Verify relay DB state & full client E2EE projection
    let db = RelayDb::open(&db_path).unwrap();
    assert_eq!(
        db.get_user_mailbox_pubkey("usr_rob_custom").unwrap().as_deref(),
        Some(master_key.mailbox_pubkey_base64().as_str())
    );
    assert_eq!(
        db.list_user_watched_emails("usr_rob_custom").unwrap(),
        vec!["billing@citywater.gov".to_string()]
    );
    assert_eq!(db.get_mailbox_cursor().unwrap(), Some(1_700_999_000_000));

    let page = db.get_events_after("usr_rob_custom", 0, 100).unwrap();
    assert_eq!(page.events.len(), 10);

    let client_store = EventStore::open_in_memory(master_key, "dev-client").unwrap();
    let ingest = client_store.ingest_remote(&page.events).unwrap();
    assert_eq!(ingest.accepted, 10);
    assert_eq!(ingest.rejected, 0);

    let med = client_store.get_reminder("rem-med-local-1").unwrap().unwrap();
    assert_eq!(med.name, "Metformin");
    assert_eq!(med.kind, ReminderKind::Medication);
    assert_eq!(med.priority, Priority::High);
    // Crucial: 2 historical completed doses MUST NOT double-deduct pills_remaining (remains 26.0!)
    assert_eq!(med.pills_remaining, Some(26.0));
    assert_eq!(med.pills_per_dose, Some(2.0));
    assert_eq!(med.refill_reminder_days, Some(7));
    assert_eq!(
        med.schedule,
        ScheduleTimes::Interval {
            hours: 12,
            start_at: 1_700_000_000_000
        }
    );
    assert_eq!(
        med.pauses,
        vec![PauseWindow {
            from: 1_700_100_000_000,
            until: Some(1_700_200_000_000)
        }]
    );
    assert_eq!(
        med.notice_rules,
        vec![NoticeRule {
            source_kind: SourceKind::Email,
            source_value: "rx@pharmacy.org".to_string(),
            terms: vec!["refill".to_string(), "pickup".to_string()],
        }]
    );
    assert_eq!(
        client_store.get_reminder_rxcui("rem-med-local-1").unwrap().as_deref(),
        Some("6809")
    );

    let task = client_store.get_reminder("rem-task-local-1").unwrap().unwrap();
    assert_eq!(
        task.overrides,
        vec![OccurrenceOverride {
            from: 1_700_500_000_000,
            to: 1_700_600_000_000,
            notice_id: Some("notice-local-1".to_string()),
        }]
    );

    let deleted = client_store.get_reminder("rem-old-local-1").unwrap().unwrap();
    assert!(!deleted.active);

    // Instances resolved Convex _id -> localId!
    let med_instances = client_store
        .list_instances("usr_rob_custom", Some("rem-med-local-1"), None, None, None, None)
        .unwrap();
    assert_eq!(med_instances.len(), 2);
    assert!(med_instances.iter().all(|i| i.status == InstanceStatus::Completed));

    let task_inst = client_store.get_instance("inst-task-snoozed-1").unwrap().unwrap();
    assert_eq!(task_inst.reminder_id, "rem-task-local-1");
    assert_eq!(task_inst.status, InstanceStatus::Snoozed);
    assert_eq!(task_inst.snooze_count, 2);

    let notice = client_store.get_notice("notice-local-1").unwrap().unwrap();
    assert_eq!(notice.resolution, NoticeResolution::Applied);
    assert_eq!(notice.external_id.as_deref(), Some("jmap-ext-1"));

    // Idempotent re-run at a later timestamp inserts 0 events and keeps latest_seq == 10
    let report2 = run_migration(
        &MigrateArgs {
            input: export_dir,
            email: "rob@example.com".to_string(),
            user_id: Some("usr_rob_custom".to_string()),
            recovery_key,
            db: db_path,
        },
        1_702_000_000_000,
    )
    .unwrap();
    assert_eq!(report2.events_inserted, 0);
    assert_eq!(report2.events_skipped, 10);
    assert_eq!(report2.latest_seq, 10);
}

#[test]
fn migrate_convex_single_json_snapshot_via_cli_binary() {
    let ws = TempWorkspace::new("taskrx_migrate_json");
    let json_path = ws.path().join("snapshot.json");
    let db_path = ws.path().join("relay.db");

    let snapshot = json!({
        "reminders": [{
            "_id": "conv_r1",
            "localId": "local-r1",
            "userId": "clerk_legacy",
            "kind": "medication",
            "name": "Atorvastatin",
            "rxcui": "83367",
            "schedule": { "type": "daily", "times": ["21:00"] },
            "priority": "normal",
            "tags": [],
            "pillsRemaining": 14.0,
            "pillsPerDose": 1.0,
            "caregiverIds": [],
            "active": true,
            "createdAt": 1000,
            "updatedAt": 2000
        }],
        "reminderInstances": [{
            "_id": "conv_i1",
            "localId": "local-i1",
            "userId": "clerk_legacy",
            "reminderId": "conv_r1",
            "reminderKind": "medication",
            "scheduledTime": 1500,
            "status": "completed",
            "completedAt": 1600,
            "snoozeCount": 0,
            "createdAt": 1500,
            "updatedAt": 1600
        }],
        "notices": [],
        "watchSources": [{
            "_id": "conv_ws1",
            "localId": "local-ws1",
            "userId": "clerk_legacy",
            "kind": "email",
            "value": "Clinic@Health.Org",
            "label": "Clinic",
            "createdAt": 500,
            "updatedAt": 500
        }],
        "mailboxState": { "cursor": 1_700_555_000_000.0, "updatedAt": 1_700_555_000_000.0 }
    });
    fs::write(&json_path, serde_json::to_string_pretty(&snapshot).unwrap()).unwrap();

    let key = MasterKey::generate();
    let rec = key.to_recovery_key();

    let output = Command::new(env!("CARGO_BIN_EXE_taskrx-relay"))
        .args([
            "migrate-convex",
            "--input",
            json_path.to_str().unwrap(),
            "--email",
            "cli@example.com",
            "--recovery-key",
            &rec,
            "--db",
            db_path.to_str().unwrap(),
        ])
        .output()
        .expect("run taskrx-relay CLI");

    assert!(
        output.status.success(),
        "CLI failed: stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("reminders_imported:     1"));
    assert!(stdout.contains("instances_imported:     1"));
    assert!(stdout.contains("watch_sources_imported: 1"));
    assert!(stdout.contains("events_inserted:        4"));
    assert!(stdout.contains("latest_seq:             4"));

    // Verify deterministic user_id derivation + decryption
    let db = RelayDb::open(&db_path).unwrap();
    let uid = db
        .upsert_migrated_user(None, "cli@example.com", &key.mailbox_pubkey_base64(), 3000)
        .unwrap();
    assert!(uid.starts_with("usr_"));
    let events = db.get_events_after(&uid, 0, 100).unwrap().events;
    let store = EventStore::open_in_memory(key, "verify").unwrap();
    assert_eq!(store.ingest_remote(&events).unwrap().accepted, 4);
    let rem = store.get_reminder("local-r1").unwrap().unwrap();
    assert_eq!(rem.pills_remaining, Some(14.0));
}

#[test]
fn migrate_convex_rejects_broken_references_and_does_not_rewind_cursor() {
    let ws = TempWorkspace::new("taskrx_migrate_err");
    let json_path = ws.path().join("bad.json");
    let db_path = ws.path().join("relay.db");
    let db = RelayDb::open(&db_path).unwrap();
    db.set_mailbox_cursor(2_000_000_000_000, 2_000_000_000_000).unwrap();

    fs::write(
        &json_path,
        serde_json::to_string(&json!({
            "reminders": [],
            "reminderInstances": [{
                "_id": "i1",
                "reminderId": "missing_parent",
                "reminderKind": "task",
                "scheduledTime": 1000,
                "status": "pending",
                "snoozeCount": 0,
                "createdAt": 1000,
                "updatedAt": 1000
            }]
        }))
        .unwrap(),
    )
    .unwrap();

    let key = MasterKey::generate();
    let err = run_migration(
        &MigrateArgs {
            input: json_path.clone(),
            email: "err@example.com".to_string(),
            user_id: None,
            recovery_key: key.to_recovery_key(),
            db: db_path.clone(),
        },
        1000,
    )
    .unwrap_err();
    assert!(err.to_string().contains("unknown reminderId"));

    // Valid snapshot with an older cursor does NOT rewind a newer cursor
    fs::write(
        &json_path,
        serde_json::to_string(&json!({
            "reminders": [],
            "reminderInstances": [],
            "mailboxState": { "cursor": 1_500_000_000_000.0 }
        }))
        .unwrap(),
    )
    .unwrap();

    run_migration(
        &MigrateArgs {
            input: json_path,
            email: "err@example.com".to_string(),
            user_id: None,
            recovery_key: key.to_recovery_key(),
            db: db_path,
        },
        1000,
    )
    .unwrap();
    assert_eq!(db.get_mailbox_cursor().unwrap(), Some(2_000_000_000_000));
}

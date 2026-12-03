use serde_json::json;
use taskrx_core::domain::{
    InstanceStatus, NoticeResolution, Priority, ReminderKind, ScheduleTimes, SourceKind,
};
use taskrx_core::sync::push::functions;
use taskrx_core::sync::{
    BACKOFF_MAX_MS, ConflictInstanceFields, ConflictTimestamp, MAX_ATTEMPTS, QueueFailureOutcome,
    QueuePhase, SyncBadge, SyncInstancePayloadInput, SyncNoticePayloadInput,
    SyncReminderPayloadInput, SyncWatchSourcePayloadInput, SyncWorkerStatus, after_failure,
    backoff_millis, instance_payload, is_dead_letter_due, notice_delete_payload, notice_payload,
    queue_phase, reminder_delete_payload, reminder_payload, schedule_for_server,
    should_apply_remote_reminder, should_apply_remote_reminder_instance, sync_badge,
    watch_source_delete_payload, watch_source_payload,
};

#[test]
fn conflict_resolution_rules() {
    let ts = |t| ConflictTimestamp { updated_at: t };
    assert!(should_apply_remote_reminder(None, &ts(100), false));
    assert!(should_apply_remote_reminder(Some(&ts(100)), &ts(200), false));
    assert!(!should_apply_remote_reminder(Some(&ts(200)), &ts(100), false));
    assert!(!should_apply_remote_reminder(Some(&ts(100)), &ts(100), false));
    assert!(!should_apply_remote_reminder(Some(&ts(100)), &ts(200), true));
    assert!(should_apply_remote_reminder(None, &ts(200), true));

    let row = |updated_at, status| ConflictInstanceFields { updated_at, status };
    assert!(should_apply_remote_reminder_instance(None, &row(100, InstanceStatus::Pending), false));
    assert!(should_apply_remote_reminder_instance(
        Some(&row(100, InstanceStatus::Pending)),
        &row(200, InstanceStatus::Skipped),
        false
    ));
    assert!(!should_apply_remote_reminder_instance(
        Some(&row(200, InstanceStatus::Pending)),
        &row(100, InstanceStatus::Skipped),
        false
    ));

    for st in [InstanceStatus::Skipped, InstanceStatus::Snoozed, InstanceStatus::Missed] {
        assert!(!should_apply_remote_reminder_instance(
            Some(&row(100, InstanceStatus::Completed)),
            &row(200, st),
            false
        ));
    }

    assert!(should_apply_remote_reminder_instance(
        Some(&row(100, InstanceStatus::Completed)),
        &row(200, InstanceStatus::Pending),
        false
    ));
    assert!(!should_apply_remote_reminder_instance(
        Some(&row(200, InstanceStatus::Completed)),
        &row(100, InstanceStatus::Pending),
        false
    ));
    assert!(!should_apply_remote_reminder_instance(
        Some(&row(100, InstanceStatus::Completed)),
        &row(100, InstanceStatus::Pending),
        false
    ));

    for local in InstanceStatus::ALL {
        for remote in InstanceStatus::ALL {
            assert!(!should_apply_remote_reminder_instance(
                Some(&row(100, *local)),
                &row(900, *remote),
                true
            ));
        }
    }

    assert!(!should_apply_remote_reminder_instance(
        Some(&row(100, InstanceStatus::Completed)),
        &row(200, InstanceStatus::Completed),
        false
    ));
    assert!(should_apply_remote_reminder_instance(
        Some(&row(100, InstanceStatus::Snoozed)),
        &row(200, InstanceStatus::Completed),
        false
    ));
    for st in [
        InstanceStatus::Missed,
        InstanceStatus::Snoozed,
        InstanceStatus::Skipped,
        InstanceStatus::Pending,
    ] {
        assert!(should_apply_remote_reminder_instance(
            Some(&row(200, st)),
            &row(100, InstanceStatus::Completed),
            false
        ));
    }
    for st in [InstanceStatus::Skipped, InstanceStatus::Snoozed] {
        assert!(should_apply_remote_reminder_instance(
            Some(&row(200, InstanceStatus::Missed)),
            &row(100, st),
            false
        ));
    }
    assert!(!should_apply_remote_reminder_instance(
        Some(&row(200, InstanceStatus::Missed)),
        &row(100, InstanceStatus::Pending),
        false
    ));
}

#[test]
fn retry_policy_queue_lifecycle_and_badge() {
    let pauses: Vec<i64> = (1..=7).map(backoff_millis).collect();
    assert_eq!(pauses, vec![1_000, 2_000, 4_000, 8_000, 16_000, 30_000, 30_000]);
    assert_eq!(backoff_millis(0), 1_000);
    assert_eq!(backoff_millis(-3), 1_000);
    assert_eq!(backoff_millis(i32::MAX), 30_000);

    assert_eq!(MAX_ATTEMPTS, 5);
    assert!(!is_dead_letter_due(0));
    assert!(!is_dead_letter_due(3));
    assert!(is_dead_letter_due(4));
    assert!(is_dead_letter_due(9));

    assert_eq!(queue_phase(false), QueuePhase::Waiting);
    assert_eq!(queue_phase(true), QueuePhase::DeadLettered);

    for (before, pause) in [1_000, 2_000, 4_000, 8_000].into_iter().enumerate() {
        assert_eq!(
            after_failure(before as i32),
            QueueFailureOutcome::Retry {
                attempts: before as i32 + 1,
                pause_ms: pause
            }
        );
    }
    assert_eq!(
        after_failure(4),
        QueueFailureOutcome::DeadLetter {
            attempts: 5,
            pause_ms: 16_000
        }
    );
    assert_eq!(
        after_failure(9),
        QueueFailureOutcome::DeadLetter {
            attempts: 10,
            pause_ms: BACKOFF_MAX_MS
        }
    );

    assert_eq!(sync_badge(true, Some(true), SyncWorkerStatus::Idle, false, false), SyncBadge::Synced);
    assert_eq!(sync_badge(true, None, SyncWorkerStatus::Idle, false, false), SyncBadge::Synced);
    assert_eq!(sync_badge(false, Some(true), SyncWorkerStatus::Idle, false, false), SyncBadge::Offline);
    assert_eq!(sync_badge(true, Some(false), SyncWorkerStatus::Idle, true, true), SyncBadge::Offline);
    assert_eq!(sync_badge(true, Some(true), SyncWorkerStatus::Offline, false, false), SyncBadge::Offline);
    assert_eq!(sync_badge(true, Some(true), SyncWorkerStatus::Syncing, true, true), SyncBadge::Syncing);
    assert_eq!(sync_badge(true, Some(true), SyncWorkerStatus::Error, true, false), SyncBadge::Pending);
    assert_eq!(sync_badge(true, Some(true), SyncWorkerStatus::Idle, true, true), SyncBadge::Error);
    assert_eq!(sync_badge(true, Some(true), SyncWorkerStatus::Error, false, false), SyncBadge::Error);
}

#[test]
fn push_function_constants_and_sync_payloads() {
    assert_eq!(functions::REMINDERS_GET_BY_LOCAL_ID, "reminders:getByLocalId");
    assert_eq!(functions::INSTANCES_GET_BY_LOCAL_ID, "reminderInstances:getByLocalId");
    assert_eq!(functions::NOTICES_GET_BY_LOCAL_ID, "notices:getByLocalId");
    assert_eq!(functions::WATCH_SOURCES_GET_BY_LOCAL_ID, "watchSources:getByLocalId");
    assert_eq!(functions::RXNORM_SEARCH, "rxnorm:search");

    let sched = ScheduleTimes::Daily {
        times: vec!["09:00".into()],
    };
    assert_eq!(schedule_for_server(&sched), json!({"type": "daily", "times": ["09:00"]}));

    let rp = reminder_payload(&SyncReminderPayloadInput {
        local_id: "r1".into(),
        user_id: "u1".into(),
        kind: ReminderKind::Medication,
        name: "Med".into(),
        rxcui: Some("123".into()),
        dosage: Some("10mg".into()),
        instructions: None,
        schedule: sched,
        priority: Some(Priority::High),
        tags: Some(vec!["am".into()]),
        pills_remaining: Some(30.0),
        pills_per_dose: Some(1.0),
        refill_reminder_days: Some(7),
        caregiver_ids: Some(vec![]),
        active: true,
        created_at: 100,
        updated_at: 200,
        pauses: None,
        overrides: None,
        notice_rules: None,
    });
    assert_eq!(rp["localId"], "r1");
    assert_eq!(rp["kind"], "medication");
    assert_eq!(rp["priority"], "high");

    assert_eq!(
        reminder_delete_payload("r1", "u1", 500),
        json!({"localId": "r1", "userId": "u1", "deletedAt": 500})
    );

    let np = notice_payload(&SyncNoticePayloadInput {
        local_id: "n1".into(),
        user_id: "u1".into(),
        source_kind: SourceKind::Email,
        source_value: "a@b.c".into(),
        title: "Bins".into(),
        sentence: None,
        received_at: 10,
        external_id: None,
        resolution: NoticeResolution::None,
        resolved_at: None,
        created_at: 10,
        updated_at: 10,
    });
    assert_eq!(np["sourceKind"], "email");
    assert_eq!(notice_delete_payload("u1", 50, Some("c1")), json!({"userId": "u1", "deletedAt": 50, "convexId": "c1"}));
    assert_eq!(notice_delete_payload("u1", 50, None), json!({"userId": "u1", "deletedAt": 50}));

    let wp = watch_source_payload(&SyncWatchSourcePayloadInput {
        local_id: "w1".into(),
        user_id: "u1".into(),
        kind: SourceKind::App,
        value: "com.city".into(),
        label: "City".into(),
        created_at: 1,
        updated_at: 2,
    });
    assert_eq!(wp["kind"], "app");
    assert_eq!(watch_source_delete_payload("u1", 9, Some("w_c")), json!({"userId": "u1", "deletedAt": 9, "convexId": "w_c"}));

    let ip = instance_payload(&SyncInstancePayloadInput {
        local_id: "i1".into(),
        user_id: "u1".into(),
        reminder_id: "r1".into(),
        reminder_kind: ReminderKind::Task,
        scheduled_time: 1000,
        status: InstanceStatus::Completed,
        completed_at: Some(1100),
        snoozed_until: None,
        snooze_count: 0,
        notes: Some("done".into()),
        created_at: 1000,
        updated_at: 1100,
    });
    assert_eq!(ip["status"], "completed");
    assert_eq!(ip["reminderKind"], "task");
}

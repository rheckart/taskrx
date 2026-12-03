use taskrx_core::domain::InstanceStatus;
use taskrx_core::sync::{
    BACKOFF_MAX_MS, ConflictInstanceFields, ConflictTimestamp, MAX_ATTEMPTS, QueueFailureOutcome,
    QueuePhase, SyncBadge, SyncWorkerStatus, after_failure, backoff_millis, is_dead_letter_due,
    queue_phase, should_apply_remote_reminder, should_apply_remote_reminder_instance, sync_badge,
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

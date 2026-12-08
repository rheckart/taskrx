use std::collections::{HashMap, HashSet};

use jiff::tz::TimeZone;
use taskrx_core::domain::{Priority, Reminder, ReminderKind, ScheduleTimes, default_profile_id};
use taskrx_core::notifications::{
    ANDROID_ALARM_DISABLED, ANDROID_ALARM_ENABLED, ANDROID_ALARM_NOT_SUPPORTED, ArmedNotification,
    ChannelImportance, MAX_MEDICATION_TRIGGERS, MAX_TASK_TRIGGERS, MEDICATION_CHANNEL_ID,
    Mechanism, NOTIFICATION_AUTH_AUTHORIZED, NOTIFICATION_AUTH_DENIED,
    NOTIFICATION_AUTH_NOT_DETERMINED, NOTIFICATION_AUTH_PROVISIONAL, NotificationSpec,
    PermissionGateInput, PermissionRemedy, PermissionSeverity, PermissionSnapshot,
    PermissionSnapshotInput, PermissionStatus, RearmCause, SNOOZE_ID_PREFIX, TASK_CHANNEL_ID,
    TASK_ID_PREFIX, TIERS, TapOutcome, TapTarget, Tier, android_alarm_setting, answer_route,
    belongs_to_reminder, delivery_for, derive_permission_gap, derive_permission_status,
    desired_notifications, due_while_away, enters_medication_horizon, enters_task_horizon,
    is_exact_alarm_granted, medication_notification_id, medication_spec,
    notification_authorization, plan_reschedule, ready_notification_id, rearm_cause_of,
    resolve_tap, should_request_notification_permission, snooze_notification_id, snooze_spec,
    snoozes_to_rearm, task_notification_id, task_spec, tier_for, tiers_to_rearm,
};
use taskrx_core::schedule::{ScheduledOccurrence, next_occurrences};
use taskrx_core::sweep::GRACE_PERIOD_MS;

fn utc() -> TimeZone {
    TimeZone::UTC
}

fn oct12(hour: i8, minute: i8) -> i64 {
    jiff::civil::date(2026, 10, 12)
        .at(hour, minute, 0, 0)
        .to_zoned(utc())
        .unwrap()
        .timestamp()
        .as_millisecond()
}

fn make_reminder(id: &str, kind: ReminderKind, priority: Priority, schedule: ScheduleTimes, active: bool) -> Reminder {
    Reminder {
        id: id.into(),
        user_id: "u".into(),
        profile_id: default_profile_id(),
        kind,
        name: format!("Name {id}"),
        dosage: None,
        instructions: None,
        schedule,
        timezone_policy: taskrx_core::domain::TimezonePolicy::FollowLocalClock,
        priority,
        tags: Vec::new(),
        pills_remaining: None,
        pills_per_dose: None,
        refill_reminder_days: None,
        caregiver_ids: Vec::new(),
        active,
        created_at: 0,
        updated_at: 0,
        pauses: Vec::new(),
        overrides: Vec::new(),
        notice_rules: Vec::new(),
    }
}

fn daily(id: &str, kind: ReminderKind, times: &[&str]) -> Reminder {
    make_reminder(
        id,
        kind,
        Priority::Normal,
        ScheduleTimes::Daily {
            times: times.iter().map(|s| (*s).to_string()).collect(),
        },
        true,
    )
}

#[test]
fn tier_partitions_kinds_cleanly() {
    assert_eq!(tier_for(ReminderKind::Medication), Tier::Medication);
    assert_eq!(tier_for(ReminderKind::Task), Tier::Task);
    assert_eq!(TIERS.iter().map(|t| t.wire()).collect::<Vec<_>>(), vec!["medication", "task"]);

    let low_med = make_reminder(
        "m",
        ReminderKind::Medication,
        Priority::Low,
        ScheduleTimes::Daily { times: vec!["09:00".into()] },
        true,
    );
    let crit_task = make_reminder(
        "t",
        ReminderKind::Task,
        Priority::Critical,
        ScheduleTimes::Daily { times: vec!["09:00".into()] },
        true,
    );
    assert!(enters_medication_horizon(&low_med));
    assert!(!enters_task_horizon(&low_med));
    assert!(!enters_medication_horizon(&crit_task));
    assert!(enters_task_horizon(&crit_task));
}

#[test]
fn platform_permission_and_state_derivation() {
    assert_eq!(android_alarm_setting(30, false), ANDROID_ALARM_NOT_SUPPORTED);
    assert_eq!(android_alarm_setting(34, true), ANDROID_ALARM_ENABLED);
    assert_eq!(android_alarm_setting(34, false), ANDROID_ALARM_DISABLED);

    assert_eq!(notification_authorization(34, true, true, false), NOTIFICATION_AUTH_AUTHORIZED);
    assert_eq!(notification_authorization(34, true, false, false), NOTIFICATION_AUTH_DENIED);
    assert_eq!(notification_authorization(34, false, false, false), NOTIFICATION_AUTH_NOT_DETERMINED);
    assert_eq!(notification_authorization(34, false, false, true), NOTIFICATION_AUTH_DENIED);
    assert_eq!(notification_authorization(32, false, true, false), NOTIFICATION_AUTH_AUTHORIZED);
    assert_eq!(notification_authorization(32, false, false, false), NOTIFICATION_AUTH_DENIED);

    assert!(is_exact_alarm_granted(None));
    assert!(is_exact_alarm_granted(Some(ANDROID_ALARM_NOT_SUPPORTED)));
    assert!(is_exact_alarm_granted(Some(ANDROID_ALARM_ENABLED)));
    assert!(!is_exact_alarm_granted(Some(ANDROID_ALARM_DISABLED)));

    assert_eq!(
        derive_permission_status(PermissionSnapshotInput {
            notification_authorization: NOTIFICATION_AUTH_AUTHORIZED,
            android_alarm: Some(ANDROID_ALARM_ENABLED),
        }),
        PermissionSnapshot {
            status: PermissionStatus::Authorized,
            notification_granted: true,
            exact_alarm_granted: true,
        }
    );
    assert_eq!(
        derive_permission_status(PermissionSnapshotInput {
            notification_authorization: NOTIFICATION_AUTH_PROVISIONAL,
            android_alarm: Some(ANDROID_ALARM_DISABLED),
        })
        .status,
        PermissionStatus::Partial
    );
    assert_eq!(
        derive_permission_status(PermissionSnapshotInput {
            notification_authorization: NOTIFICATION_AUTH_DENIED,
            android_alarm: Some(ANDROID_ALARM_ENABLED),
        })
        .status,
        PermissionStatus::Denied
    );
    assert_eq!(
        derive_permission_status(PermissionSnapshotInput {
            notification_authorization: 99,
            android_alarm: Some(ANDROID_ALARM_ENABLED),
        }),
        PermissionSnapshot {
            status: PermissionStatus::Undetermined,
            notification_granted: false,
            exact_alarm_granted: true,
        }
    );

    let undet = PermissionSnapshot {
        status: PermissionStatus::Undetermined,
        notification_granted: false,
        exact_alarm_granted: true,
    };
    assert!(should_request_notification_permission(&PermissionGateInput {
        snapshot: undet,
        asked: false,
    }));
    assert!(!should_request_notification_permission(&PermissionGateInput {
        snapshot: undet,
        asked: true,
    }));
    assert!(derive_permission_gap(&PermissionGateInput { snapshot: undet, asked: false }).is_none());
    let gap_undet = derive_permission_gap(&PermissionGateInput { snapshot: undet, asked: true }).unwrap();
    assert_eq!(gap_undet.severity, PermissionSeverity::Blocking);
    assert_eq!(gap_undet.remedy, PermissionRemedy::Request);

    let denied_both = PermissionSnapshot {
        status: PermissionStatus::Denied,
        notification_granted: false,
        exact_alarm_granted: false,
    };
    let gap_denied = derive_permission_gap(&PermissionGateInput {
        snapshot: denied_both,
        asked: false,
    })
    .unwrap();
    assert_eq!(gap_denied.remedy, PermissionRemedy::NotificationSettings);
    assert!(!gap_denied.body.contains("POST_NOTIFICATIONS"));

    let partial = PermissionSnapshot {
        status: PermissionStatus::Partial,
        notification_granted: true,
        exact_alarm_granted: false,
    };
    let gap_partial = derive_permission_gap(&PermissionGateInput {
        snapshot: partial,
        asked: true,
    })
    .unwrap();
    assert_eq!(gap_partial.severity, PermissionSeverity::Degraded);
    assert_eq!(gap_partial.remedy, PermissionRemedy::AlarmSettings);
}

#[test]
fn delivery_ids_specs_and_budgets() {
    assert_eq!(MEDICATION_CHANNEL_ID, "medication_reminders");
    assert_eq!(TASK_CHANNEL_ID, "task_reminders");
    assert_eq!(MAX_MEDICATION_TRIGGERS, 64);
    assert_eq!(MAX_TASK_TRIGGERS, 32);

    let med_id = medication_notification_id("r1", 1000);
    assert_eq!(med_id, "r1-1000");
    assert!(!med_id.starts_with(TASK_ID_PREFIX));
    assert!(!med_id.starts_with(SNOOZE_ID_PREFIX));
    assert_eq!(task_notification_id("r1", 1000), "task-r1-1000");
    assert_eq!(snooze_notification_id("r1", 1000, 2000), "snooze-r1-1000-2000");
    assert_eq!(ready_notification_id("r1", 2000), "ready-r1-2000");

    assert!(belongs_to_reminder("r1-5", "r1"));
    assert!(belongs_to_reminder("task-r1-5", "r1"));
    assert!(belongs_to_reminder("snooze-r1-5-9", "r1"));
    assert!(belongs_to_reminder("ready-r1-5", "r1"));
    assert!(!belongs_to_reminder("ready-r2-5", "r1"));

    let d_med = delivery_for(Tier::Medication);
    assert_eq!(d_med.importance, ChannelImportance::High);
    assert_eq!(d_med.mechanism, Mechanism::AlarmClock);
    let d_task = delivery_for(Tier::Task);
    assert_eq!(d_task.importance, ChannelImportance::Default);
    assert_eq!(d_task.mechanism, Mechanism::WorkRequest);

    let occ = ScheduledOccurrence {
        occurrence_id: "o".into(),
        reminder_id: "r1".into(),
        profile_id: default_profile_id(),
        name: "Metformin".into(),
        dosage: Some("500mg".into()),
        fire_at: 1000,
        dose_units: Some(1.0),
    };
    assert_eq!(medication_spec(&occ).body, "Time to take (500mg)");
    assert_eq!(task_spec(&ScheduledOccurrence { dosage: None, ..occ.clone() }).body, "Time to do it");

    let mut r = daily("r1", ReminderKind::Medication, &["09:00"]);
    r.dosage = Some("5mg".into());
    let snooze = snooze_spec(&r, 1000, 601_000, 1000);
    assert_eq!(snooze.title, "Name r1 (5mg) (snoozed)");
    assert_eq!(snooze.body, "Reminder snoozed for 10 minutes");
    assert!(snooze.snoozed);
    assert_eq!(snooze_spec(&daily("t1", ReminderKind::Task, &["09:00"]), 1, 5_000, 1_000).body, "Reminder snoozed for 1 minutes");

    let doses = daily("m", ReminderKind::Medication, &["08:00", "20:00"]);
    let task = daily("t", ReminderKind::Task, &["08:00", "20:00"]);
    let eight = 8 * 3_600_000;
    let answered = HashSet::from([("m".into(), eight), ("t".into(), eight)]);
    let desired = desired_notifications(&[doses, task], 0, &utc(), &answered, &HashMap::new());
    assert_eq!(desired.iter().filter(|s| s.tier == Tier::Medication).count(), MAX_MEDICATION_TRIGGERS);
    assert_eq!(desired.iter().filter(|s| s.tier == Tier::Task).count(), MAX_TASK_TRIGGERS);
    assert!(desired.iter().all(|s| s.scheduled_time != eight));

    let hour = 3_600_000;
    let now = 1_000 * hour;
    let mut tylenol = make_reminder(
        "t",
        ReminderKind::Medication,
        Priority::Normal,
        ScheduleTimes::AsNeeded {
            min_gap_minutes: 240,
            max_per_24h: Some(5),
        },
        true,
    );
    tylenol.name = "Tylenol".into();
    tylenol.dosage = Some("500mg".into());
    let takings = HashMap::from([("t".into(), vec![now - 23 * hour, now - 22 * hour, now - 21 * hour, now - 20 * hour, now - 19 * hour])]);
    let specs = desired_notifications(&[tylenol], now, &utc(), &HashSet::new(), &takings);
    assert_eq!(specs.len(), 1);
    assert_eq!(specs[0].fire_at, now + hour);
    assert!(specs[0].as_needed);
    assert_eq!(specs[0].body, "You can take another dose (500mg)");
}

#[test]
fn due_while_away_grace_boundary_and_ordering() {
    let m1 = daily("m1", ReminderKind::Medication, &["09:00"]);
    let away = due_while_away(std::slice::from_ref(&m1), oct12(9, 40), &HashSet::new(), &utc());
    assert_eq!(away.len(), 1);
    assert_eq!(away[0], medication_spec(&next_occurrences(&m1, oct12(8, 0), 1, &utc()).unwrap()[0]));

    assert!(due_while_away(std::slice::from_ref(&m1), oct12(8, 59), &HashSet::new(), &utc()).is_empty());
    assert_eq!(due_while_away(std::slice::from_ref(&m1), oct12(9, 0), &HashSet::new(), &utc()).len(), 1);
    assert_eq!(due_while_away(std::slice::from_ref(&m1), oct12(9, 0) + GRACE_PERIOD_MS, &HashSet::new(), &utc()).len(), 1);
    assert!(due_while_away(std::slice::from_ref(&m1), oct12(9, 0) + GRACE_PERIOD_MS + 1, &HashSet::new(), &utc()).is_empty());

    let handled = HashSet::from([("m1".into(), oct12(9, 0))]);
    assert!(due_while_away(std::slice::from_ref(&m1), oct12(9, 40), &handled, &utc()).is_empty());

    let reminders = vec![
        daily("c", ReminderKind::Medication, &["09:00"]),
        daily("a", ReminderKind::Medication, &["09:30"]),
        daily("b", ReminderKind::Medication, &["09:00", "10:00"]),
        daily("task", ReminderKind::Task, &["09:00"]),
    ];
    let ordered = due_while_away(&reminders, oct12(10, 15), &HashSet::new(), &utc());
    let pairs: Vec<(String, i64)> = ordered.into_iter().map(|s| (s.reminder_id, s.scheduled_time)).collect();
    assert_eq!(
        pairs,
        vec![
            ("b".into(), oct12(9, 0)),
            ("c".into(), oct12(9, 0)),
            ("a".into(), oct12(9, 30)),
            ("b".into(), oct12(10, 0)),
        ]
    );
}

#[test]
fn reschedule_diff_rearm_and_tap_routing() {
    let spec = |id: &str, tier: Tier, fire_at: i64| NotificationSpec {
        id: id.into(),
        tier,
        fire_at,
        title: "t".into(),
        body: "b".into(),
        reminder_id: "r".into(),
        profile_id: default_profile_id(),
        scheduled_time: 1,
        snoozed: false,
        as_needed: false,
        batch_group: None,
    };
    let plan = plan_reschedule(
        &[spec("a", Tier::Medication, 100), spec("b", Tier::Medication, 200)],
        &[
            ArmedNotification { id: "b".into(), tier: Tier::Medication, degraded: false },
            ArmedNotification { id: "stale".into(), tier: Tier::Medication, degraded: false },
            ArmedNotification { id: "snooze-a-1-2".into(), tier: Tier::Medication, degraded: false },
        ],
        true,
        &HashSet::new(),
    );
    assert_eq!(plan.cancel, vec!["stale"]);
    assert_eq!(plan.create.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["a"]);

    let upgrade = plan_reschedule(
        &[spec("a", Tier::Medication, 100)],
        &[ArmedNotification { id: "a".into(), tier: Tier::Medication, degraded: true }],
        true,
        &HashSet::new(),
    );
    assert_eq!(upgrade.create.len(), 1);
    assert!(upgrade.cancel.is_empty());

    assert_eq!(rearm_cause_of(Some("android.intent.action.BOOT_COMPLETED")), Some(RearmCause::Boot));
    assert_eq!(rearm_cause_of(Some("android.intent.action.MY_PACKAGE_REPLACED")), Some(RearmCause::PackageReplaced));
    assert_eq!(rearm_cause_of(Some("android.intent.action.TIME_SET")), Some(RearmCause::TimeChanged));
    assert_eq!(rearm_cause_of(Some("android.intent.action.TIMEZONE_CHANGED")), Some(RearmCause::TimeChanged));
    assert_eq!(
        rearm_cause_of(Some("android.app.action.SCHEDULE_EXACT_ALARM_PERMISSION_STATE_CHANGED")),
        Some(RearmCause::ExactAlarmPermissionChanged)
    );
    assert_eq!(rearm_cause_of(None), None);
    assert_eq!(tiers_to_rearm(RearmCause::Boot), HashSet::from([Tier::Medication]));
    assert_eq!(tiers_to_rearm(RearmCause::TimeChanged), HashSet::from([Tier::Medication, Tier::Task]));

    let fut = spec("snooze-a", Tier::Medication, 200);
    let past = spec("snooze-b", Tier::Medication, 50);
    let t_fut = spec("snooze-c", Tier::Task, 200);
    assert_eq!(snoozes_to_rearm(&[fut.clone(), past, t_fut.clone()], RearmCause::Boot, 100), vec![fut.clone()]);
    assert_eq!(snoozes_to_rearm(&[fut.clone(), t_fut.clone()], RearmCause::TimeChanged, 100), vec![fut, t_fut]);

    let ok = resolve_tap(true, Some("tap"), Some("r1"), None, Some("1000"));
    assert_eq!(
        ok,
        TapOutcome::Navigate {
            target: TapTarget {
                reminder_id: "r1".into(),
                scheduled_time: 1000
            },
            route: "dose/log?reminderId=r1&scheduledTime=1000".into()
        }
    );
    assert_eq!(ok.log_line(), "[tap] navigating to dose/log?reminderId=r1&scheduledTime=1000");
    assert_eq!(answer_route(&TapTarget { reminder_id: "a b&c".into(), scheduled_time: 1 }), "dose/log?reminderId=a%20b%26c&scheduledTime=1");
    assert_eq!(resolve_tap(false, None, None, None, None).log_line(), "[tap] ignored: action=null");
    assert_eq!(resolve_tap(true, Some("tap"), None, Some("old"), Some("soon")), TapOutcome::NoUsableData);
}

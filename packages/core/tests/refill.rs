use jiff::tz::TimeZone;
use taskrx_core::domain::{
    InstanceStatus, Priority, Reminder, ReminderKind, ScheduleTimes, default_profile_id,
};
use taskrx_core::refill::{
    PlanRefillOptions, ReconcileRefillsInput, RefillDecision, RefillProjection, RefillReconciliation,
    SupplyNeed, plan_refill, project_refill, project_refill_over_occurrences,
    project_supply_needed, reconcile_refills, refill_reminder_name, supply_after_dose,
    supply_after_refill,
};
use taskrx_core::schedule::ScheduledOccurrence;

fn utc() -> TimeZone {
    TimeZone::UTC
}

fn aug13(hour: i8) -> i64 {
    jiff::civil::date(2026, 8, 13)
        .at(hour, 0, 0, 0)
        .to_zoned(utc())
        .unwrap()
        .timestamp()
        .as_millisecond()
}

fn aug17(hour: i8) -> i64 {
    jiff::civil::date(2026, 8, 17)
        .at(hour, 0, 0, 0)
        .to_zoned(utc())
        .unwrap()
        .timestamp()
        .as_millisecond()
}

fn med(
    id: &str,
    name: &str,
    schedule: ScheduleTimes,
    pills_remaining: Option<f64>,
    pills_per_dose: Option<f64>,
    refill_reminder_days: Option<i32>,
    active: bool,
) -> Reminder {
    Reminder {
        id: id.into(),
        user_id: "user-1".into(),
        profile_id: default_profile_id(),
        kind: ReminderKind::Medication,
        name: name.into(),
        dosage: None,
        instructions: None,
        schedule,
        timezone_policy: taskrx_core::domain::TimezonePolicy::FollowLocalClock,
        priority: Priority::Normal,
        tags: Vec::new(),
        pills_remaining,
        pills_per_dose,
        refill_reminder_days,
        caregiver_ids: Vec::new(),
        active,
        created_at: 0,
        updated_at: 0,
        pauses: Vec::new(),
        overrides: Vec::new(),
        notice_rules: Vec::new(),
    }
}

fn standing_refill(id: &str, name: &str) -> Reminder {
    Reminder {
        id: id.into(),
        user_id: "user-1".into(),
        profile_id: default_profile_id(),
        kind: ReminderKind::Task,
        name: name.into(),
        dosage: None,
        instructions: None,
        schedule: ScheduleTimes::None,
        timezone_policy: taskrx_core::domain::TimezonePolicy::FollowLocalClock,
        priority: Priority::High,
        tags: Vec::new(),
        pills_remaining: None,
        pills_per_dose: None,
        refill_reminder_days: None,
        caregiver_ids: Vec::new(),
        active: true,
        created_at: 0,
        updated_at: 0,
        pauses: Vec::new(),
        overrides: Vec::new(),
        notice_rules: Vec::new(),
    }
}

#[test]
fn planner_raises_task_backlog_high_priority_with_caller_identity() {
    let now = aug13(8);
    let zone = utc();
    let daily_nine = ScheduleTimes::Daily {
        times: vec!["09:00".into()],
    };
    let low = med("med-1", "Atorvastatin", daily_nine.clone(), Some(5.0), Some(1.0), Some(7), true);
    let opts = PlanRefillOptions {
        refill_reminder_id: "refill-reminder-1".into(),
        now,
        zone: &zone,
    };
    let RefillDecision::Needed { refill_reminder } = plan_refill(&low, &opts) else {
        panic!("expected Needed");
    };
    assert_eq!(refill_reminder.id, "refill-reminder-1");
    assert_eq!(refill_reminder.name, refill_reminder_name(&low));
    assert_eq!(refill_reminder.name, "Refill Atorvastatin");
    assert_eq!(refill_reminder.kind, ReminderKind::Task);
    assert_eq!(refill_reminder.schedule, ScheduleTimes::None);
    assert_eq!(refill_reminder.priority, Priority::High);
    assert!(refill_reminder.active);
    assert_eq!(refill_reminder.created_at, now);

    let comfortable = med("med-2", "Aspirin", daily_nine.clone(), Some(100.0), Some(1.0), Some(7), true);
    assert_eq!(plan_refill(&comfortable, &opts), RefillDecision::NoRefill);

    let mut as_task = low.clone();
    as_task.kind = ReminderKind::Task;
    assert_eq!(plan_refill(&as_task, &opts), RefillDecision::NoRefill);

    let weekly = med(
        "med-3",
        "Weekly",
        ScheduleTimes::Weekly {
            days_of_week: vec![1],
            times: vec!["09:00".into()],
        },
        Some(0.0),
        Some(1.0),
        Some(0),
        true,
    );
    assert_eq!(plan_refill(&weekly, &opts), RefillDecision::NoRefill);
    let monday = PlanRefillOptions {
        refill_reminder_id: "r".into(),
        now: aug17(8),
        zone: &zone,
    };
    assert!(matches!(plan_refill(&weekly, &monday), RefillDecision::Needed { .. }));
}

#[test]
fn reconcile_raises_deduplicates_and_retires_appropriately() {
    let now = aug13(8);
    let zone = utc();
    let daily_nine = ScheduleTimes::Daily {
        times: vec!["09:00".into()],
    };
    let low_ator = med("med-1", "Atorvastatin", daily_nine.clone(), Some(3.0), Some(1.0), Some(7), true);
    let dup_ator = med("med-2", "Atorvastatin", daily_nine.clone(), Some(2.0), Some(1.0), Some(7), true);
    let mut seq = 0;
    let res = reconcile_refills(ReconcileRefillsInput {
        medications: &[low_ator.clone(), dup_ator],
        standing: &[],
        now,
        mint_id: || {
            seq += 1;
            format!("minted-{seq}")
        },
        zone: &zone,
    });
    assert_eq!(res.raise.len(), 1);
    assert_eq!(res.raise[0].id, "minted-1");
    assert_eq!(res.raise[0].name, "Refill Atorvastatin");

    let already = reconcile_refills(ReconcileRefillsInput {
        medications: std::slice::from_ref(&low_ator),
        standing: &[standing_refill("task-1", "Refill Atorvastatin"), standing_refill("task-2", "Buy milk")],
        now,
        mint_id: || "x".into(),
        zone: &zone,
    });
    assert!(already.raise.is_empty());
    assert!(already.retire.is_empty());

    let topped_up = med("med-1", "Atorvastatin", daily_nine.clone(), Some(30.0), Some(1.0), Some(7), true);
    let retired = reconcile_refills(ReconcileRefillsInput {
        medications: &[topped_up],
        standing: &[standing_refill("task-1", "Refill Atorvastatin")],
        now,
        mint_id: || "x".into(),
        zone: &zone,
    });
    assert_eq!(retired.retire.len(), 1);
    assert_eq!(retired.retire[0].id, "task-1");

    let untracked = med("med-1", "Atorvastatin", daily_nine.clone(), None, Some(1.0), Some(7), true);
    let kept = reconcile_refills(ReconcileRefillsInput {
        medications: &[untracked],
        standing: &[standing_refill("task-1", "Refill Atorvastatin")],
        now,
        mint_id: || "x".into(),
        zone: &zone,
    });
    assert!(kept.retire.is_empty());

    let stopped = med("med-1", "Atorvastatin", daily_nine, Some(3.0), Some(1.0), Some(7), false);
    let retired_stopped = reconcile_refills(ReconcileRefillsInput {
        medications: &[stopped],
        standing: &[standing_refill("task-1", "Refill Atorvastatin")],
        now,
        mint_id: || "x".into(),
        zone: &zone,
    });
    assert_eq!(retired_stopped.retire.len(), 1);
    assert!(retired_stopped.raise.is_empty());

    let empty = reconcile_refills(ReconcileRefillsInput {
        medications: &[],
        standing: &[],
        now,
        mint_id: || "x".into(),
        zone: &zone,
    });
    assert_eq!(
        empty,
        RefillReconciliation {
            raise: vec![],
            retire: vec![],
        }
    );
}

#[test]
fn supply_after_dose_transitions() {
    assert_eq!(
        supply_after_dose(ReminderKind::Medication, Some(InstanceStatus::Pending), InstanceStatus::Completed, Some(30.0), None),
        Some(29.0)
    );
    assert_eq!(
        supply_after_dose(ReminderKind::Medication, None, InstanceStatus::Completed, Some(30.0), Some(0.5)),
        Some(29.5)
    );
    assert_eq!(
        supply_after_dose(ReminderKind::Medication, Some(InstanceStatus::Pending), InstanceStatus::Completed, Some(1.0), Some(2.0)),
        Some(0.0)
    );
    assert_eq!(
        supply_after_dose(ReminderKind::Medication, Some(InstanceStatus::Completed), InstanceStatus::Pending, Some(30.0), Some(-2.0)),
        Some(31.0)
    );
    assert_eq!(
        supply_after_dose(ReminderKind::Task, Some(InstanceStatus::Pending), InstanceStatus::Completed, Some(30.0), Some(1.0)),
        None
    );
    assert_eq!(
        supply_after_dose(ReminderKind::Medication, Some(InstanceStatus::Completed), InstanceStatus::Completed, Some(30.0), Some(1.0)),
        None
    );
    assert_eq!(
        supply_after_dose(ReminderKind::Medication, Some(InstanceStatus::Pending), InstanceStatus::Skipped, Some(30.0), Some(1.0)),
        None
    );
}

#[test]
fn supply_after_refill_calculations() {
    assert_eq!(
        supply_after_refill(ReminderKind::Medication, Some(4.0), 30.0),
        Some(34.0)
    );
    assert_eq!(
        supply_after_refill(ReminderKind::Medication, Some(0.0), 30.0),
        Some(30.0)
    );
    assert_eq!(
        supply_after_refill(ReminderKind::Medication, None, 30.0),
        Some(30.0)
    );
    assert_eq!(
        supply_after_refill(ReminderKind::Medication, Some(-5.0), 30.0),
        Some(30.0)
    );
    assert_eq!(
        supply_after_refill(ReminderKind::Medication, Some(2.5), 30.0),
        Some(32.5)
    );
    assert_eq!(
        supply_after_refill(ReminderKind::Medication, Some(2.4), 10.2),
        Some(12.6)
    );
    assert_eq!(
        supply_after_refill(ReminderKind::Medication, Some(4.0), 0.0),
        None
    );
    assert_eq!(
        supply_after_refill(ReminderKind::Medication, Some(4.0), -10.0),
        None
    );
    assert_eq!(
        supply_after_refill(ReminderKind::Medication, Some(4.0), f64::NAN),
        None
    );
    assert_eq!(
        supply_after_refill(ReminderKind::Medication, Some(4.0), f64::INFINITY),
        None
    );
    assert_eq!(
        supply_after_refill(ReminderKind::Medication, Some(f64::MAX), f64::MAX),
        None
    );
    assert_eq!(
        supply_after_refill(ReminderKind::Task, Some(4.0), 30.0),
        None
    );
}

#[test]
fn walk_based_refill_and_supply_needed_integration() {
    let tz = utc();
    let from = aug13(9);
    let to = aug17(9); // 5 days inclusive (Aug 13..17)
    let daily_nine = ScheduleTimes::Daily {
        times: vec!["09:00".into()],
    };
    let med_var = med("m-var", "Prednisone", daily_nine.clone(), Some(5.0), Some(1.0), Some(7), true);
    let occurrences = vec![
        ScheduledOccurrence {
            occurrence_id: "m-var:1".into(),
            reminder_id: "m-var".into(),
            profile_id: default_profile_id(),
            name: "Prednisone".into(),
            dosage: None,
            fire_at: from,
            dose_units: Some(2.0),
        },
        ScheduledOccurrence {
            occurrence_id: "m-var:2".into(),
            reminder_id: "m-var".into(),
            profile_id: default_profile_id(),
            name: "Prednisone".into(),
            dosage: None,
            fire_at: from + 86_400_000,
            dose_units: Some(2.0),
        },
        ScheduledOccurrence {
            occurrence_id: "m-var:3".into(),
            reminder_id: "m-var".into(),
            profile_id: default_profile_id(),
            name: "Prednisone".into(),
            dosage: None,
            fire_at: from + 2 * 86_400_000,
            dose_units: Some(1.5),
        },
    ];
    assert_eq!(
        project_refill_over_occurrences(&med_var, &occurrences, aug13(8), &tz),
        RefillProjection::Outlook {
            occurrences_remaining: 2,
            runs_out_at: Some(from + 2 * 86_400_000),
            days_remaining: Some(2),
            warning_window_days: 7,
            needs_refill: true,
        }
    );

    // 0.3 / 0.1 float dust in walk
    let dusty = med("m-dust", "Dusty", daily_nine.clone(), Some(0.3), Some(0.1), Some(7), true);
    assert_eq!(
        project_refill(&dusty, aug13(8), &tz),
        RefillProjection::Outlook {
            occurrences_remaining: 3,
            runs_out_at: Some(from + 3 * 86_400_000),
            days_remaining: Some(3),
            warning_window_days: 7,
            needs_refill: true,
        }
    );

    let med_short = med("m-short", "Alpha", daily_nine, Some(3.0), Some(1.5), Some(7), true);
    let task_ignored = standing_refill("t-1", "Task");
    let needs = project_supply_needed(&[med_var, med_short, task_ignored], from, to, &tz);
    assert_eq!(
        needs,
        vec![
            SupplyNeed {
                reminder_id: "m-short".into(),
                profile_id: default_profile_id(),
                name: "Alpha".into(),
                dosage: None,
                occurrence_count: 5,
                units_needed: 7.5,
                pills_remaining: Some(3.0),
                shortfall_units: Some(4.5),
            },
            SupplyNeed {
                reminder_id: "m-var".into(),
                profile_id: default_profile_id(),
                name: "Prednisone".into(),
                dosage: None,
                occurrence_count: 5,
                units_needed: 5.0,
                pills_remaining: Some(5.0),
                shortfall_units: Some(0.0),
            },
        ]
    );
}

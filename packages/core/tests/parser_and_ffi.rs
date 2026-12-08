use std::sync::atomic::{AtomicUsize, Ordering};

use taskrx_core::domain::{
    InstanceStatus, Priority, Reminder, ReminderKind, ScheduleTimes, SourceKind, default_profile_id,
};
use taskrx_core::ffi::{self, FfiIdGenerator, FfiReadDate, TaskRxCoreError};
use taskrx_core::notifications::{PermissionGateInput, PermissionSnapshot, PermissionStatus};
use taskrx_core::parser::{
    ParseReminderOptions, ScheduleParseResult, is_grammar_token, parse_reminder,
    parse_schedule_grammar,
};
use taskrx_core::sync::{ConflictTimestamp, QueuePhase, SyncBadge, SyncWorkerStatus};
use taskrx_core::tasks::{TaskRescheduleOutcome, TaskReschedulePlan};

#[test]
fn schedule_grammar_and_reminder_parser() {
    assert_eq!(
        parse_schedule_grammar(Some("daily at 08:00")),
        ScheduleParseResult::Success {
            days_of_week: None,
            times: vec!["08:00".into()],
        }
    );
    assert_eq!(
        parse_schedule_grammar(Some("fri mon fri at 20:00, 8am, 08:00")),
        ScheduleParseResult::Success {
            days_of_week: Some(vec![1, 5]),
            times: vec!["08:00".into(), "20:00".into()],
        }
    );
    assert_eq!(
        parse_schedule_grammar(Some("daily at 8\u{00A0}am")),
        ScheduleParseResult::Success {
            days_of_week: None,
            times: vec!["08:00".into()],
        }
    );
    assert_eq!(
        parse_schedule_grammar(Some("daily at 13pm, +8")),
        ScheduleParseResult::Success {
            days_of_week: None,
            times: vec!["08:00".into(), "13:00".into()],
        }
    );
    assert_eq!(
        parse_schedule_grammar(Some("\u{FEFF}")),
        ScheduleParseResult::Failure {
            error: "No schedule text provided.".into(),
            unparseable_tokens: vec![],
        }
    );
    assert_eq!(
        parse_schedule_grammar(Some("\u{001F}")),
        ScheduleParseResult::Failure {
            error: "Couldn't parse: \u{001F}. Use a day spec (daily/weekdays/weekends/Mon\u{2026}/MWF) and times like 08:00 or 8am.".into(),
            unparseable_tokens: vec!["\u{001F}".into()],
        }
    );
    assert_eq!(
        parse_schedule_grammar(Some("daily at 99999999999")),
        ScheduleParseResult::Failure {
            error: "Couldn't parse: 99999999999. Use a day spec (daily/weekdays/weekends/Mon\u{2026}/MWF) and times like 08:00 or 8am.".into(),
            unparseable_tokens: vec!["99999999999".into()],
        }
    );
    assert!(is_grammar_token("MWF"));
    assert!(is_grammar_token("TuTh"));
    assert!(!is_grammar_token("lisinopril"));
    assert!(!is_grammar_token("\u{FEFF}"));

    let parsed = parse_reminder(
        "atorvastatin 20mg every morning with food",
        &ParseReminderOptions {
            id: "r1".into(),
            user_id: "u1".into(),
            now: 123_456,
        },
    );
    let r = parsed.reminder.expect("parsed reminder");
    assert_eq!(r.id, "r1");
    assert_eq!(r.kind, ReminderKind::Medication);
    assert_eq!(r.dosage.as_deref(), Some("20mg"));
    assert_eq!(r.instructions.as_deref(), Some("with food"));
    assert_eq!(
        r.schedule,
        ScheduleTimes::Daily {
            times: vec!["08:00".into()]
        }
    );

    let empty = parse_reminder(
        "   ",
        &ParseReminderOptions {
            id: "r1".into(),
            user_id: "u1".into(),
            now: 0,
        },
    );
    assert!(empty.reminder.is_none());
    assert!(!empty.errors.is_empty());
}

struct SeqMinter(AtomicUsize);

impl FfiIdGenerator for SeqMinter {
    fn next_id(&self) -> String {
        let n = self.0.fetch_add(1, Ordering::Relaxed) + 1;
        format!("minted-{n}")
    }
}

#[test]
fn ffi_entrypoints_round_trip_cleanly() {
    assert_eq!(
        ffi::adherence_period(1_700_000_000_000, 7, "invalid/zone".into()),
        Err(TaskRxCoreError::InvalidTimezone {
            zone_id: "invalid/zone".into()
        })
    );
    assert!(matches!(
        ffi::time_text(25, 0),
        Err(TaskRxCoreError::InvalidArgument { .. })
    ));
    assert!(ffi::adherence_period(1_700_000_000_000, 7, "Z".into()).is_ok());
    assert!(ffi::adherence_period(1_700_000_000_000, 7, "UTC+05:30".into()).is_ok());
    assert!(ffi::adherence_period(1_700_000_000_000, 7, "America/New_York".into()).is_ok());

    let reading = ffi::read_notice_date(
        "Move to Dec 4 2026".into(),
        1_700_000_000_000,
        "UTC".into(),
    )
    .unwrap();
    let FfiReadDate::Found { date, time, .. } = reading else {
        panic!("expected Found");
    };
    let moment = ffi::read_date_moment(date, time, None, "UTC".into()).unwrap();
    assert!(moment > 0);

    let draft = ffi::read_phrase("take out trash weekly".into(), 0);
    assert!(draft.understood);
    assert_eq!(ffi::with_kind(draft.draft.clone(), ReminderKind::Task).kind, ReminderKind::Task);

    let med = Reminder {
        id: "med-1".into(),
        user_id: "u".into(),
        profile_id: default_profile_id(),
        kind: ReminderKind::Medication,
        name: "Atorvastatin".into(),
        dosage: None,
        instructions: None,
        schedule: ScheduleTimes::Daily {
            times: vec!["09:00".into()],
        },
        timezone_policy: taskrx_core::domain::TimezonePolicy::FollowLocalClock,
        priority: Priority::Normal,
        tags: vec![],
        pills_remaining: Some(2.0),
        pills_per_dose: Some(1.0),
        refill_reminder_days: Some(7),
        caregiver_ids: vec![],
        active: true,
        created_at: 0,
        updated_at: 0,
        pauses: vec![],
        overrides: vec![],
        notice_rules: vec![],
    };
    let rec = ffi::reconcile_refills(
        vec![med.clone()],
        vec![],
        0,
        Box::new(SeqMinter(AtomicUsize::new(0))),
        "UTC".into(),
    )
    .unwrap();
    assert_eq!(rec.raise.len(), 1);
    assert_eq!(rec.raise[0].id, "minted-1");

    let daily_json = ffi::schedule_to_event_json(ScheduleTimes::Daily {
        times: vec!["08:00".into(), "20:00".into()],
    })
    .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&daily_json).unwrap(),
        serde_json::json!({ "type": "daily", "times": ["08:00", "20:00"] })
    );
    let as_needed_json = ffi::schedule_to_event_json(ScheduleTimes::AsNeeded {
        min_gap_minutes: 240,
        max_per_24h: Some(4),
    })
    .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&as_needed_json).unwrap(),
        serde_json::json!({ "type": "asNeeded", "minGapMinutes": 240, "maxPer24h": 4 })
    );
    let none_json = ffi::schedule_to_event_json(ScheduleTimes::None).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&none_json).unwrap(),
        serde_json::json!({ "type": "none" })
    );

    assert_eq!(
        ffi::sync_badge(true, Some(true), SyncWorkerStatus::Idle, false, false),
        SyncBadge::Synced
    );
    assert_eq!(ffi::queue_phase(true), QueuePhase::DeadLettered);
    assert!(!ffi::should_apply_remote_timestamped(
        Some(ConflictTimestamp { updated_at: 200 }),
        ConflictTimestamp { updated_at: 100 },
        false
    ));
    assert!(ffi::should_request_notification_permission(PermissionGateInput {
        snapshot: PermissionSnapshot {
            status: PermissionStatus::Undetermined,
            notification_granted: false,
            exact_alarm_granted: true,
        },
        asked: false,
    }));
    assert_eq!(ffi::source_kind_wire(SourceKind::Share), "share");

    let task = Reminder {
        id: "t1".into(),
        user_id: "u".into(),
        profile_id: default_profile_id(),
        kind: ReminderKind::Task,
        name: "Task".into(),
        dosage: None,
        instructions: None,
        schedule: ScheduleTimes::Daily {
            times: vec!["09:00".into()],
        },
        timezone_policy: taskrx_core::domain::TimezonePolicy::FollowLocalClock,
        priority: Priority::Normal,
        tags: vec![],
        pills_remaining: None,
        pills_per_dose: None,
        refill_reminder_days: None,
        caregiver_ids: vec![],
        active: true,
        created_at: 0,
        updated_at: 0,
        pauses: vec![],
        overrides: vec![],
        notice_rules: vec![],
    };
    let resched = ffi::plan_task_reschedule(task, 1_000_000, 2_000_000, 500_000, vec![], 7_200_000);
    assert_eq!(
        resched,
        TaskRescheduleOutcome::Allowed {
            plan: TaskReschedulePlan::MoveOverride {
                from: 1_000_000,
                to: 2_000_000
            }
        }
    );

    assert_eq!(
        ffi::supply_after_refill(ReminderKind::Medication, Some(4.0), 30.0),
        Some(34.0)
    );
    assert_eq!(
        ffi::supply_after_refill(ReminderKind::Medication, Some(4.0), 0.0),
        None
    );

    assert_eq!(
        ffi::project_supply_needed(vec![med.clone()], 0, 86_400_000, "bad/zone".into()),
        Err(TaskRxCoreError::InvalidTimezone {
            zone_id: "bad/zone".into()
        })
    );
    let day0 = 1_786_608_000_000_i64; // 2026-08-13T08:00:00Z
    let supply_needs =
        ffi::project_supply_needed(vec![med], day0, day0 + 3 * 86_400_000, "UTC".into()).unwrap();
    assert_eq!(supply_needs.len(), 1);
    assert_eq!(supply_needs[0].occurrence_count, 3);
    assert_eq!(supply_needs[0].units_needed, 3.0);
    assert_eq!(supply_needs[0].shortfall_units, Some(1.0));

    let _ = InstanceStatus::Completed;
}

use jiff::tz::TimeZone;
use serde_json::json;
use taskrx_core::domain::{
    InstanceStatus, MoveRefusal, NotificationType, OccurrenceOverride, PauseWindow, Priority,
    Reminder, ReminderInstance, ReminderKind, ScheduleTimes, SourceKind, default_profile_id,
    instance_transition_problem, normalize_source_value, parse_notice_terms, parse_schedule_times,
    serialize_schedule_times,
};
use taskrx_core::notices::{
    MAX_NOTICE_SENTENCES, ProposalRefusal, SharedMoment, kept_notice_sentence, notice_sentences,
    proposal_for_reading, read_notice_date, read_shared_moment,
};
use taskrx_core::tasks::{
    TaskRescheduleOutcome, TaskReschedulePlan, TaskRescheduleRefusal, plan_task_reschedule,
    plus_days_at_same_time, tomorrow_at_same_time,
};

fn utc() -> TimeZone {
    TimeZone::UTC
}

fn utc_at(year: i16, month: i8, day: i8, hour: i8, minute: i8) -> i64 {
    jiff::civil::date(year, month, day)
        .at(hour, minute, 0, 0)
        .to_zoned(utc())
        .unwrap()
        .timestamp()
        .as_millisecond()
}

fn aug(day: i8, hour: i8, minute: i8) -> i64 {
    utc_at(2026, 8, day, hour, minute)
}

fn task_rem(
    schedule: ScheduleTimes,
    pauses: Vec<PauseWindow>,
    overrides: Vec<OccurrenceOverride>,
    kind: ReminderKind,
) -> Reminder {
    Reminder {
        id: "task-1".into(),
        user_id: "u".into(),
        profile_id: default_profile_id(),
        kind,
        name: "Call pharmacy".into(),
        dosage: None,
        instructions: None,
        schedule,
        timezone_policy: taskrx_core::domain::TimezonePolicy::FollowLocalClock,
        priority: Priority::Normal,
        tags: Vec::new(),
        pills_remaining: None,
        pills_per_dose: None,
        refill_reminder_days: None,
        caregiver_ids: Vec::new(),
        active: true,
        created_at: aug(1, 0, 0),
        updated_at: aug(1, 0, 0),
        pauses,
        overrides,
        notice_rules: Vec::new(),
    }
}

fn inst(scheduled_time: i64, status: InstanceStatus, snoozed_until: Option<i64>) -> ReminderInstance {
    ReminderInstance {
        id: "inst-1".into(),
        reminder_id: "task-1".into(),
        user_id: "u".into(),
        reminder_kind: ReminderKind::Task,
        scheduled_time,
        status,
        completed_at: None,
        snoozed_until,
        snooze_count: 0,
        notes: None,
        units_consumed: None,
        created_at: scheduled_time,
        updated_at: scheduled_time,
    }
}

#[test]
fn task_reschedule_all_outcomes_and_dst() {
    let now = aug(6, 12, 0);
    let daily = ScheduleTimes::Daily {
        times: vec!["09:00".into()],
    };

    assert_eq!(
        plan_task_reschedule(&task_rem(daily.clone(), vec![], vec![], ReminderKind::Medication), aug(6, 15, 0), aug(6, 16, 0), now, &[], 7_200_000),
        TaskRescheduleOutcome::Refused { reason: TaskRescheduleRefusal::NotATask }
    );

    let r = task_rem(daily.clone(), vec![], vec![], ReminderKind::Task);
    assert_eq!(
        plan_task_reschedule(&r, aug(6, 15, 0), aug(6, 16, 0), now, &[inst(aug(6, 15, 0), InstanceStatus::Completed, None)], 7_200_000),
        TaskRescheduleOutcome::Refused { reason: TaskRescheduleRefusal::AlreadyAnswered }
    );
    assert_eq!(
        plan_task_reschedule(&r, aug(6, 15, 0), aug(6, 15, 0), now, &[], 7_200_000),
        TaskRescheduleOutcome::Refused { reason: TaskRescheduleRefusal::Unchanged }
    );
    assert_eq!(
        plan_task_reschedule(&r, aug(6, 9, 0), aug(6, 16, 0), now, &[inst(aug(6, 9, 0), InstanceStatus::Snoozed, Some(aug(6, 16, 0)))], 7_200_000),
        TaskRescheduleOutcome::Refused { reason: TaskRescheduleRefusal::Unchanged }
    );
    assert_eq!(
        plan_task_reschedule(&r, aug(5, 9, 0), now, now, &[], 7_200_000),
        TaskRescheduleOutcome::Refused { reason: TaskRescheduleRefusal::InThePast }
    );

    let paused = task_rem(daily.clone(), vec![PauseWindow { from: aug(6, 14, 0), until: Some(aug(6, 18, 0)) }], vec![], ReminderKind::Task);
    assert_eq!(
        plan_task_reschedule(&paused, aug(6, 15, 0), aug(6, 16, 0), now, &[], 7_200_000),
        TaskRescheduleOutcome::Refused { reason: TaskRescheduleRefusal::InAPause }
    );

    assert_eq!(
        plan_task_reschedule(&r, aug(6, 15, 0), aug(7, 9, 0), now, &[], 7_200_000),
        TaskRescheduleOutcome::Allowed {
            plan: TaskReschedulePlan::MoveOverride { from: aug(6, 15, 0), to: aug(7, 9, 0) }
        }
    );
    assert_eq!(
        plan_task_reschedule(&r, aug(6, 10, 30), aug(7, 9, 0), now, &[], 7_200_000),
        TaskRescheduleOutcome::Allowed {
            plan: TaskReschedulePlan::MoveOverride { from: aug(6, 10, 30), to: aug(7, 9, 0) }
        }
    );

    let orig = aug(6, 13, 0);
    let first = aug(6, 15, 0);
    let second = aug(7, 10, 0);
    let overridden = task_rem(daily.clone(), vec![], vec![OccurrenceOverride { from: orig, to: first, notice_id: None }], ReminderKind::Task);
    assert_eq!(
        plan_task_reschedule(&overridden, first, second, now, &[], 7_200_000),
        TaskRescheduleOutcome::Allowed {
            plan: TaskReschedulePlan::MoveOverride { from: orig, to: second }
        }
    );

    let past_overridden = task_rem(daily, vec![], vec![OccurrenceOverride { from: aug(5, 9, 0), to: first, notice_id: None }], ReminderKind::Task);
    assert_eq!(
        plan_task_reschedule(&past_overridden, first, second, now, &[], 7_200_000),
        TaskRescheduleOutcome::Allowed {
            plan: TaskReschedulePlan::DeferInstance { scheduled_time: first, until: second }
        }
    );

    let once_task = task_rem(ScheduleTimes::Once { at: aug(7, 12, 0) }, vec![], vec![], ReminderKind::Task);
    assert_eq!(
        plan_task_reschedule(&once_task, aug(7, 12, 0), aug(6, 18, 0), now, &[], 7_200_000),
        TaskRescheduleOutcome::Allowed {
            plan: TaskReschedulePlan::RescheduleOnce { to: aug(6, 18, 0) }
        }
    );
    assert_eq!(
        plan_task_reschedule(&once_task, aug(7, 12, 0), aug(6, 18, 0), now, &[inst(aug(7, 12, 0), InstanceStatus::Pending, None)], 7_200_000),
        TaskRescheduleOutcome::Refused { reason: TaskRescheduleRefusal::NotAfter }
    );

    let ny = TimeZone::get("America/New_York").unwrap();
    let sat = jiff::civil::date(2026, 11, 7).at(9, 0, 0, 0).to_zoned(ny.clone()).unwrap().timestamp().as_millisecond();
    let ny_now = jiff::civil::date(2026, 11, 7).at(14, 0, 0, 0).to_zoned(ny.clone()).unwrap().timestamp().as_millisecond();
    let sun = jiff::civil::date(2026, 11, 8).at(9, 0, 0, 0).to_zoned(ny.clone()).unwrap().timestamp().as_millisecond();
    assert_eq!(tomorrow_at_same_time(sat, ny_now, &ny), sun);
    assert_eq!(plus_days_at_same_time(sat, 1, &ny), sun);
}

#[test]
fn notice_intake_shared_moment_and_proposal_with_source() {
    assert_eq!(MAX_NOTICE_SENTENCES, 2);
    let nov14 = utc_at(2026, 11, 14, 12, 0);
    assert_eq!(
        notice_sentences("The bins move. Please put them out. Thanks."),
        vec!["The bins move.", "Please put them out.", "Thanks."]
    );
    assert_eq!(
        kept_notice_sentence(
            "There is a change to your bin day. collection moves to Wednesday 18 November. Thank you.",
            "Bins",
            nov14,
            &utc(),
        ),
        Some("There is a change to your bin day. collection moves to Wednesday 18 November.".into())
    );
    assert_eq!(kept_notice_sentence("   ", "Bins moved", nov14, &utc()), Some("Bins moved".into()));
    assert_eq!(kept_notice_sentence("", "", nov14, &utc()), None);

    let now = utc_at(2026, 11, 26, 10, 30);
    assert_eq!(
        read_shared_moment("Dentist appointment Dec 4 at 2:30pm", now, &utc()),
        Some(SharedMoment {
            at: utc_at(2026, 12, 4, 14, 30),
            matched_text: "Dec 4 at 2:30pm".into(),
        })
    );
    assert_eq!(
        read_shared_moment("Finish form by Nov 26", now, &utc()),
        Some(SharedMoment {
            at: utc_at(2026, 11, 26, 11, 0),
            matched_text: "Nov 26".into(),
        })
    );
    assert_eq!(
        read_shared_moment("Finish form by Nov 26", utc_at(2026, 11, 26, 23, 30), &utc()),
        Some(SharedMoment {
            at: utc_at(2026, 11, 26, 23, 0),
            matched_text: "Nov 26".into(),
        })
    );
    assert_eq!(read_shared_moment("Due on 05/06", now, &utc()), None);
    assert_eq!(read_shared_moment("Either tomorrow or Monday", now, &utc()), None);
    assert_eq!(
        read_shared_moment("Call Mom tonight at 8:30pm", now, &utc()),
        Some(SharedMoment {
            at: utc_at(2026, 11, 26, 20, 30),
            matched_text: "tonight at 8:30pm".into(),
        })
    );
    assert_eq!(
        read_shared_moment("Meeting Thursday at 2pm", now, &utc()),
        Some(SharedMoment {
            at: utc_at(2026, 11, 26, 14, 0),
            matched_text: "Thursday at 2pm".into(),
        })
    );
    assert_eq!(
        read_shared_moment("Meeting next Thursday at 2pm", now, &utc()),
        Some(SharedMoment {
            at: utc_at(2026, 12, 3, 14, 0),
            matched_text: "next Thursday at 2pm".into(),
        })
    );
    assert_eq!(
        read_shared_moment("Call the pharmacy at 9:30am", now, &utc()),
        Some(SharedMoment {
            at: utc_at(2026, 11, 27, 9, 30),
            matched_text: "9:30am".into(),
        })
    );
    assert_eq!(read_shared_moment("Good morning! Pick up coffee beans", now, &utc()), None);

    let rd = read_notice_date("Collection moves to 18 November.", nov14, &utc());
    assert_eq!(rd.moment(&utc(), None), Some(utc_at(2026, 11, 18, 9, 0)));
    let task = task_rem(
        ScheduleTimes::Weekly {
            days_of_week: vec![1],
            times: vec!["07:00".into()],
        },
        vec![],
        vec![],
        ReminderKind::Task,
    );
    let forced_source = utc_at(2026, 11, 15, 7, 0);
    let p = proposal_for_reading(&task, &[], nov14, &utc(), &rd, Some(forced_source)).unwrap();
    assert_eq!(p.from, Some(forced_source));
    assert_eq!(p.to, utc_at(2026, 11, 18, 7, 0));
    assert_eq!(p.refusal, None);

    let past_rd = read_notice_date("10 November 2026", nov14, &utc());
    let past_p = proposal_for_reading(&task, &[], nov14, &utc(), &past_rd, Some(forced_source)).unwrap();
    assert_eq!(past_p.refusal, Some(ProposalRefusal::Move(MoveRefusal::InThePast)));
}

#[test]
fn domain_additions_and_proleptic_schedule_times() {
    assert_eq!(
        NotificationType::ALL.iter().map(|n| n.wire()).collect::<Vec<_>>(),
        vec!["fired", "taken", "snoozed", "skipped", "missed", "caregiver_pinged"]
    );
    assert_eq!(NotificationType::from_wire("taken"), Some(NotificationType::Taken));
    assert_eq!(NotificationType::from_wire("completed"), None);

    assert!(instance_transition_problem(InstanceStatus::Completed, InstanceStatus::Missed).is_some());
    assert_eq!(instance_transition_problem(InstanceStatus::Completed, InstanceStatus::Pending), None);

    assert_eq!(parse_notice_terms(" collection , , bins "), vec!["collection", "bins"]);
    assert_eq!(normalize_source_value(SourceKind::Email, "  Waste@City.Example  "), Some("waste@city.example".into()));

    let max_once = ScheduleTimes::Once { at: 8_640_000_000_000_000 };
    assert_eq!(serialize_schedule_times(&max_once).unwrap()["AtUtc"], json!("+275760-09-13T00:00:00.000Z"));
    let min_once = ScheduleTimes::Once { at: -8_640_000_000_000_000 };
    assert_eq!(serialize_schedule_times(&min_once).unwrap()["AtUtc"], json!("-271821-04-20T00:00:00.000Z"));
    let bce_once = ScheduleTimes::Once { at: -62_198_755_200_000 };
    assert_eq!(serialize_schedule_times(&bce_once).unwrap()["AtUtc"], json!("-000001-01-01T00:00:00.000Z"));

    for s in [max_once, min_once, bce_once] {
        let v = serialize_schedule_times(&s).unwrap();
        assert_eq!(parse_schedule_times(Some(&v)), Some(s));
    }
}

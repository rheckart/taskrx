use jiff::tz::TimeZone;
use serde_json::json;
use taskrx_core::domain::{
    InstanceStatus, OccurrenceOverride, PauseWindow, PhaseRule, Priority, Reminder, ReminderAction,
    ReminderInstance, ReminderKind, ReminderPhase, ScheduleTimes, default_profile_id,
    is_course_completed, parse_civil_date, parse_schedule_times, reminder_actions, reminder_phase,
    reminder_phase_in_zone, serialize_schedule_times,
};
use taskrx_core::ffi::{self, FfiReminderPhase, TaskRxCoreError};
use taskrx_core::parser::{is_savable_draft, is_well_formed_schedule, read_phrase};
use taskrx_core::refill::{
    RefillProjection, UnprojectableReason, project_refill, project_supply_needed,
};
use taskrx_core::schedule::{
    latest_occurrence_before, next_occurrences, scheduled_dose_units_at,
};
use taskrx_core::sweep::{GRACE_PERIOD_MS, PlanMissedSweepInput, SWEEP_LOOKBACK_MS, plan_missed_sweep};
use taskrx_core::timeline::{
    DEFAULT_MAX_OCCURRENCES_PER_REMINDER, ProjectTimelineInput, TimelineWindow, project_timeline,
};

fn utc() -> TimeZone {
    TimeZone::UTC
}

fn ny() -> TimeZone {
    TimeZone::get("America/New_York").unwrap()
}

fn ms(year: i16, month: i8, day: i8, hour: i8, minute: i8, tz: &TimeZone) -> i64 {
    jiff::civil::date(year, month, day)
        .at(hour, minute, 0, 0)
        .to_zoned(tz.clone())
        .unwrap()
        .timestamp()
        .as_millisecond()
}

fn med(
    id: &str,
    schedule: ScheduleTimes,
    pills_remaining: Option<f64>,
    pills_per_dose: Option<f64>,
) -> Reminder {
    Reminder {
        id: id.into(),
        user_id: "u1".into(),
        profile_id: default_profile_id(),
        kind: ReminderKind::Medication,
        name: format!("Med-{id}"),
        dosage: Some("10mg".into()),
        instructions: None,
        schedule,
        timezone_policy: taskrx_core::domain::TimezonePolicy::FollowLocalClock,
        priority: Priority::Normal,
        tags: Vec::new(),
        pills_remaining,
        pills_per_dose,
        refill_reminder_days: Some(7),
        caregiver_ids: Vec::new(),
        active: true,
        created_at: 0,
        updated_at: 0,
        pauses: Vec::new(),
        overrides: Vec::new(),
        notice_rules: Vec::new(),
    }
}

fn task(id: &str, schedule: ScheduleTimes) -> Reminder {
    Reminder {
        id: id.into(),
        user_id: "u1".into(),
        profile_id: default_profile_id(),
        kind: ReminderKind::Task,
        name: format!("Task-{id}"),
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
        created_at: 0,
        updated_at: 0,
        pauses: Vec::new(),
        overrides: Vec::new(),
        notice_rules: Vec::new(),
    }
}

fn prednisone_taper(anchor: &str) -> ScheduleTimes {
    ScheduleTimes::Phased {
        anchor_date: anchor.into(),
        phases: vec![
            PhaseRule {
                duration_days: 5,
                times: vec!["09:00".into()],
                dose_units: Some(3.0),
            },
            PhaseRule {
                duration_days: 5,
                times: vec!["09:00".into()],
                dose_units: Some(2.0),
            },
            PhaseRule {
                duration_days: 5,
                times: vec!["09:00".into()],
                dose_units: Some(1.0),
            },
        ],
    }
}

#[test]
fn civil_date_validation_well_formed_and_wire_roundtrips() {
    assert_eq!(
        parse_civil_date("2026-08-01"),
        Some(jiff::civil::date(2026, 8, 1))
    );
    assert_eq!(
        parse_civil_date("2024-02-29"),
        Some(jiff::civil::date(2024, 2, 29))
    );
    for bad in [
        "2026-02-29",
        "2026-13-01",
        "2026-00-01",
        "2026-01-32",
        "2026-8-1",
        " 2026-08-01",
        "2026-08-01 ",
        "2026-08-01T00:00:00Z",
        "2026/08/01",
        "",
        "abcd-ef-gh",
    ] {
        assert_eq!(parse_civil_date(bad), None, "expected None for {bad}");
    }

    let valid_cycle = ScheduleTimes::Cycle {
        anchor_date: "2026-08-01".into(),
        active_days: 21,
        off_days: 7,
        times: vec!["09:00".into()],
        dose_units: Some(1.5),
    };
    assert!(is_well_formed_schedule(&valid_cycle));
    let wire_cycle = serialize_schedule_times(&valid_cycle).unwrap();
    assert_eq!(
        wire_cycle,
        json!({
            "$type": "CycleTimes",
            "AnchorDate": "2026-08-01",
            "ActiveDays": 21,
            "OffDays": 7,
            "Times": ["09:00:00"],
            "DoseUnits": 1.5
        })
    );
    assert_eq!(parse_schedule_times(Some(&wire_cycle)), Some(valid_cycle.clone()));

    let valid_cycle_no_units = ScheduleTimes::Cycle {
        anchor_date: "2026-08-01".into(),
        active_days: 1,
        off_days: 1,
        times: vec!["08:30".into()],
        dose_units: None,
    };
    let wire_no_units = serialize_schedule_times(&valid_cycle_no_units).unwrap();
    assert!(wire_no_units.get("DoseUnits").is_none());
    assert_eq!(
        parse_schedule_times(Some(&wire_no_units)),
        Some(valid_cycle_no_units)
    );
    // Explicit null DoseUnits in Room JSON parses cleanly as None
    let mut with_null_dose = wire_no_units.clone();
    with_null_dose
        .as_object_mut()
        .unwrap()
        .insert("DoseUnits".into(), json!(null));
    assert!(parse_schedule_times(Some(&with_null_dose)).is_some());

    // Invalid Cycle schedules
    for bad_cycle in [
        ScheduleTimes::Cycle {
            anchor_date: "2026-02-29".into(),
            active_days: 21,
            off_days: 7,
            times: vec!["09:00".into()],
            dose_units: None,
        },
        ScheduleTimes::Cycle {
            anchor_date: "2026-08-01".into(),
            active_days: 0,
            off_days: 7,
            times: vec!["09:00".into()],
            dose_units: None,
        },
        ScheduleTimes::Cycle {
            anchor_date: "2026-08-01".into(),
            active_days: 21,
            off_days: 0,
            times: vec!["09:00".into()],
            dose_units: None,
        },
        ScheduleTimes::Cycle {
            anchor_date: "2026-08-01".into(),
            active_days: i32::MAX,
            off_days: 1,
            times: vec!["09:00".into()],
            dose_units: None,
        },
        ScheduleTimes::Cycle {
            anchor_date: "2026-08-01".into(),
            active_days: 1,
            off_days: 1,
            times: vec![],
            dose_units: None,
        },
        ScheduleTimes::Cycle {
            anchor_date: "2026-08-01".into(),
            active_days: 1,
            off_days: 1,
            times: vec!["09:00".into(), "25:00".into()],
            dose_units: None,
        },
        ScheduleTimes::Cycle {
            anchor_date: "2026-08-01".into(),
            active_days: 1,
            off_days: 1,
            times: vec!["09:00".into()],
            dose_units: Some(0.0),
        },
        ScheduleTimes::Cycle {
            anchor_date: "2026-08-01".into(),
            active_days: 1,
            off_days: 1,
            times: vec!["09:00".into()],
            dose_units: Some(f64::NAN),
        },
        ScheduleTimes::Cycle {
            anchor_date: "2026-08-01".into(),
            active_days: 1,
            off_days: 1,
            times: vec!["09:00".into()],
            dose_units: Some(f64::INFINITY),
        },
    ] {
        assert!(!is_well_formed_schedule(&bad_cycle), "expected invalid: {bad_cycle:?}");
    }

    // Valid Phased with rest phase
    let valid_phased = ScheduleTimes::Phased {
        anchor_date: "2026-08-01".into(),
        phases: vec![
            PhaseRule {
                duration_days: 5,
                times: vec!["09:00".into()],
                dose_units: Some(3.0),
            },
            PhaseRule {
                duration_days: 3,
                times: vec![],
                dose_units: None,
            },
            PhaseRule {
                duration_days: 5,
                times: vec!["09:00".into()],
                dose_units: Some(1.0),
            },
        ],
    };
    assert!(is_well_formed_schedule(&valid_phased));
    let wire_phased = serialize_schedule_times(&valid_phased).unwrap();
    assert_eq!(
        wire_phased,
        json!({
            "$type": "PhasedTimes",
            "AnchorDate": "2026-08-01",
            "Phases": [
                { "DurationDays": 5, "Times": ["09:00:00"], "DoseUnits": 3.0 },
                { "DurationDays": 3, "Times": [] },
                { "DurationDays": 5, "Times": ["09:00:00"], "DoseUnits": 1.0 }
            ]
        })
    );
    assert_eq!(parse_schedule_times(Some(&wire_phased)), Some(valid_phased.clone()));

    // Event JSON round-trip via FFI
    let event_json = ffi::schedule_to_event_json(valid_phased.clone()).unwrap();
    assert_eq!(
        serde_json::from_str::<ScheduleTimes>(&event_json).unwrap(),
        valid_phased
    );

    // Invalid Phased schedules
    for bad_phased in [
        ScheduleTimes::Phased {
            anchor_date: "2026-8-1".into(),
            phases: vec![PhaseRule {
                duration_days: 5,
                times: vec!["09:00".into()],
                dose_units: None,
            }],
        },
        ScheduleTimes::Phased {
            anchor_date: "2026-08-01".into(),
            phases: vec![],
        },
        ScheduleTimes::Phased {
            anchor_date: "2026-08-01".into(),
            phases: vec![PhaseRule {
                duration_days: 0,
                times: vec!["09:00".into()],
                dose_units: None,
            }],
        },
        ScheduleTimes::Phased {
            anchor_date: "2026-08-01".into(),
            phases: vec![
                PhaseRule {
                    duration_days: i32::MAX,
                    times: vec!["09:00".into()],
                    dose_units: None,
                },
                PhaseRule {
                    duration_days: 1,
                    times: vec!["09:00".into()],
                    dose_units: None,
                },
            ],
        },
        ScheduleTimes::Phased {
            anchor_date: "2026-08-01".into(),
            phases: vec![PhaseRule {
                duration_days: 5,
                times: vec![],
                dose_units: None,
            }],
        },
        ScheduleTimes::Phased {
            anchor_date: "2026-08-01".into(),
            phases: vec![PhaseRule {
                duration_days: 5,
                times: vec!["09:00".into(), "bad".into()],
                dose_units: None,
            }],
        },
        ScheduleTimes::Phased {
            anchor_date: "2026-08-01".into(),
            phases: vec![PhaseRule {
                duration_days: 5,
                times: vec!["09:00".into()],
                dose_units: Some(-2.0),
            }],
        },
    ] {
        assert!(!is_well_formed_schedule(&bad_phased), "expected invalid: {bad_phased:?}");
    }
}

#[test]
fn cycle_21_7_and_1_1_dst_pauses_long_jumps_and_latest_before() {
    let tz_utc = utc();
    let tz_ny = ny();

    // 21-on / 7-off starting 2026-08-01
    let c21 = med(
        "c21",
        ScheduleTimes::Cycle {
            anchor_date: "2026-08-01".into(),
            active_days: 21,
            off_days: 7,
            times: vec!["09:00".into()],
            dose_units: Some(1.0),
        },
        Some(100.0),
        None,
    );

    // Start-jump from before anchor: first 25 doses -> days Aug 1..=21 (21 doses), skip Aug 22..=28, then Aug 29..=Sep 1 (4 doses)
    let occs = next_occurrences(&c21, ms(2026, 7, 15, 0, 0, &tz_utc), 25, &tz_utc).unwrap();
    assert_eq!(occs.len(), 25);
    assert_eq!(occs[0].fire_at, ms(2026, 8, 1, 9, 0, &tz_utc));
    assert_eq!(occs[20].fire_at, ms(2026, 8, 21, 9, 0, &tz_utc));
    assert_eq!(occs[21].fire_at, ms(2026, 8, 29, 9, 0, &tz_utc));
    assert_eq!(occs[24].fire_at, ms(2026, 9, 1, 9, 0, &tz_utc));

    // Jump from inside the 7-day off-block (Aug 24) straight to Aug 29
    let from_off = next_occurrences(&c21, ms(2026, 8, 24, 12, 0, &tz_utc), 2, &tz_utc).unwrap();
    assert_eq!(
        from_off.iter().map(|o| o.fire_at).collect::<Vec<_>>(),
        vec![
            ms(2026, 8, 29, 9, 0, &tz_utc),
            ms(2026, 8, 30, 9, 0, &tz_utc),
        ]
    );

    // Pauses on Cycle: pause spanning Aug 20..22 removes Aug 20 & 21; next is Aug 29
    let mut paused_c21 = c21.clone();
    paused_c21.pauses = vec![PauseWindow {
        from: ms(2026, 8, 20, 0, 0, &tz_utc),
        until: Some(ms(2026, 8, 23, 0, 0, &tz_utc)),
    }];
    let after_pause = next_occurrences(&paused_c21, ms(2026, 8, 19, 8, 0, &tz_utc), 2, &tz_utc).unwrap();
    assert_eq!(
        after_pause.iter().map(|o| o.fire_at).collect::<Vec<_>>(),
        vec![
            ms(2026, 8, 19, 9, 0, &tz_utc),
            ms(2026, 8, 29, 9, 0, &tz_utc),
        ]
    );
    // latest_occurrence_before respects pause and skips off-block
    assert_eq!(
        latest_occurrence_before(&paused_c21, ms(2026, 8, 28, 12, 0, &tz_utc), &tz_utc)
            .unwrap()
            .fire_at,
        ms(2026, 8, 19, 9, 0, &tz_utc)
    );

    // 1-on / 1-off (every other day) spans >60 days for refill (513 cap)
    let qod = med(
        "qod",
        ScheduleTimes::Cycle {
            anchor_date: "2026-08-01".into(),
            active_days: 1,
            off_days: 1,
            times: vec!["09:00".into()],
            dose_units: Some(2.0),
        },
        Some(180.0), // 90 doses = 180 days!
        None,
    );
    let qod_occs = next_occurrences(&qod, ms(2026, 8, 1, 0, 0, &tz_utc), 513, &tz_utc).unwrap();
    assert_eq!(qod_occs.len(), 365); // 730-day ceiling -> 365 every-other-day doses
    assert_eq!(qod_occs[0].fire_at, ms(2026, 8, 1, 9, 0, &tz_utc));
    assert_eq!(qod_occs[1].fire_at, ms(2026, 8, 3, 9, 0, &tz_utc));

    // Long off-block jump (1-on / 200-off): spans 200d off-block without truncation
    let long_off = med(
        "long-off",
        ScheduleTimes::Cycle {
            anchor_date: "2026-01-01".into(),
            active_days: 1,
            off_days: 200,
            times: vec!["09:00".into()],
            dose_units: Some(5.0),
        },
        Some(15.0),
        None,
    );
    let next_long = next_occurrences(&long_off, ms(2026, 1, 2, 0, 0, &tz_utc), 2, &tz_utc).unwrap();
    // Day 0 is 2026-01-01; +201 days = 2026-07-21; +402 days = 2027-02-07
    assert_eq!(
        next_long.iter().map(|o| o.fire_at).collect::<Vec<_>>(),
        vec![
            ms(2026, 7, 21, 9, 0, &tz_utc),
            ms(2027, 2, 7, 9, 0, &tz_utc),
        ]
    );
    // latest_occurrence_before on 2026-07-20 (day 200 of 200-day off-block) still finds 2026-01-01!
    let latest_long = latest_occurrence_before(&long_off, ms(2026, 7, 20, 12, 0, &tz_utc), &tz_utc).unwrap();
    assert_eq!(latest_long.fire_at, ms(2026, 1, 1, 9, 0, &tz_utc));
    assert_eq!(latest_long.dose_units, Some(5.0));

    // Safety ceiling (1-on / 1000-off): from day after anchor returns empty quickly
    let huge_off = med(
        "huge-off",
        ScheduleTimes::Cycle {
            anchor_date: "2026-01-01".into(),
            active_days: 1,
            off_days: 1000,
            times: vec!["09:00".into()],
            dose_units: Some(1.0),
        },
        None,
        None,
    );
    assert!(
        next_occurrences(&huge_off, ms(2026, 1, 2, 0, 0, &tz_utc), 1, &tz_utc)
            .unwrap()
            .is_empty()
    );

    // DST spring-forward non-monotonic times on Cycle (2027-03-14 in America/New_York: 02:30 -> 03:30, 03:00 -> 03:00)
    let dst_cycle = med(
        "dst-cyc",
        ScheduleTimes::Cycle {
            anchor_date: "2027-03-14".into(),
            active_days: 1,
            off_days: 1,
            times: vec!["02:30".into(), "03:00".into()],
            dose_units: Some(2.0),
        },
        None,
        None,
    );
    let first_only = next_occurrences(&dst_cycle, ms(2027, 3, 14, 1, 0, &tz_ny), 1, &tz_ny).unwrap();
    assert_eq!(first_only[0].fire_at, ms(2027, 3, 14, 3, 0, &tz_ny));
    let both_spring = next_occurrences(&dst_cycle, ms(2027, 3, 14, 1, 0, &tz_ny), 2, &tz_ny).unwrap();
    assert_eq!(
        both_spring.iter().map(|o| o.fire_at).collect::<Vec<_>>(),
        vec![
            ms(2027, 3, 14, 3, 0, &tz_ny),
            ms(2027, 3, 14, 3, 30, &tz_ny),
        ]
    );
    // Supply needed through 03:15 only includes 03:00 (continue instead of break!)
    let ny_needs = project_supply_needed(
        std::slice::from_ref(&dst_cycle),
        ms(2027, 3, 14, 1, 0, &tz_ny),
        ms(2027, 3, 14, 3, 15, &tz_ny),
        &tz_ny,
    );
    assert_eq!(ny_needs[0].occurrence_count, 1);
    assert_eq!(ny_needs[0].units_needed, 2.0);

    // Override handling in latest_occurrence_before on Cycle:
    // Moving 2026-08-01 09:00 -> 2026-08-02 12:00 excludes Aug 1 09:00 before Aug 2 12:00, and returns Aug 2 12:00 after!
    let mut ov_qod = qod.clone();
    ov_qod.overrides = vec![OccurrenceOverride {
        from: ms(2026, 8, 1, 9, 0, &tz_utc),
        to: ms(2026, 8, 2, 12, 0, &tz_utc),
        notice_id: None,
    }];
    assert!(
        latest_occurrence_before(&ov_qod, ms(2026, 8, 2, 10, 0, &tz_utc), &tz_utc).is_none()
    );
    let latest_ov =
        latest_occurrence_before(&ov_qod, ms(2026, 8, 2, 15, 0, &tz_utc), &tz_utc).unwrap();
    assert_eq!(latest_ov.fire_at, ms(2026, 8, 2, 12, 0, &tz_utc));
    assert_eq!(latest_ov.dose_units, Some(2.0));

    // DST fall-back (2026-11-01 in America/New_York, 25-hour day): wall-clock 09:00 and cycle boundary stay exact
    let fall_cycle = med(
        "fall-cyc",
        ScheduleTimes::Cycle {
            anchor_date: "2026-10-31".into(),
            active_days: 2,
            off_days: 1,
            times: vec!["09:00".into()],
            dose_units: Some(1.0),
        },
        None,
        None,
    );
    let fall_occs = next_occurrences(&fall_cycle, ms(2026, 10, 31, 0, 0, &tz_ny), 3, &tz_ny).unwrap();
    assert_eq!(
        fall_occs.iter().map(|o| o.fire_at).collect::<Vec<_>>(),
        vec![
            ms(2026, 10, 31, 9, 0, &tz_ny),
            ms(2026, 11, 1, 9, 0, &tz_ny),
            // Nov 2 is off-day; Nov 3 resumes
            ms(2026, 11, 3, 9, 0, &tz_ny),
        ]
    );
    // Notice Nov 1 09:00 EST minus Oct 31 09:00 EDT is 25 hours (90_000_000 ms), not 24!
    assert_eq!(fall_occs[1].fire_at - fall_occs[0].fire_at, 25 * 3_600_000);
}

#[test]
fn phased_taper_rest_stage_course_completed_sweep_and_overrides() {
    let tz = utc();

    // 3-stage taper with rest stage: 5d @ 3.0, 3d rest ([]), 2d @ 1.0 (Aug 1..5 active, Aug 6..8 rest, Aug 9..10 active)
    let taper_sched = ScheduleTimes::Phased {
        anchor_date: "2026-08-01".into(),
        phases: vec![
            PhaseRule {
                duration_days: 5,
                times: vec!["09:00".into()],
                dose_units: Some(3.0),
            },
            PhaseRule {
                duration_days: 3,
                times: vec![],
                dose_units: None,
            },
            PhaseRule {
                duration_days: 2,
                times: vec!["09:00".into()],
                dose_units: Some(1.0),
            },
        ],
    };
    let taper = med("taper", taper_sched.clone(), Some(17.0), None);

    // Start-jump from mid-rest (Aug 7) skips Phase 1 & rest Phase 2, yields Phase 3 (Aug 9, Aug 10) and stops!
    let from_rest = next_occurrences(&taper, ms(2026, 8, 7, 12, 0, &tz), 10, &tz).unwrap();
    assert_eq!(from_rest.len(), 2);
    assert_eq!(from_rest[0].fire_at, ms(2026, 8, 9, 9, 0, &tz));
    assert_eq!(from_rest[0].dose_units, Some(1.0));
    assert_eq!(from_rest[1].fire_at, ms(2026, 8, 10, 9, 0, &tz));
    assert_eq!(from_rest[1].dose_units, Some(1.0));

    // latest_occurrence_before during rest stage (Aug 8) walks back into Phase 1 (Aug 5)!
    let latest_during_rest =
        latest_occurrence_before(&taper, ms(2026, 8, 8, 12, 0, &tz), &tz).unwrap();
    assert_eq!(latest_during_rest.fire_at, ms(2026, 8, 5, 9, 0, &tz));
    assert_eq!(latest_during_rest.dose_units, Some(3.0));

    // latest_occurrence_before well after course ends (Aug 25) still finds Aug 10!
    let latest_post = latest_occurrence_before(&taper, ms(2026, 8, 25, 12, 0, &tz), &tz).unwrap();
    assert_eq!(latest_post.fire_at, ms(2026, 8, 10, 9, 0, &tz));
    assert_eq!(latest_post.dose_units, Some(1.0));

    // CourseCompleted boundary checks:
    // 1ms before final scheduled moment (Aug 10 09:00): NOT completed
    let just_before = ms(2026, 8, 10, 9, 0, &tz) - 1;
    assert!(!is_course_completed(&taper, just_before, &tz));
    assert_eq!(
        reminder_phase_in_zone(&taper, just_before, &tz),
        ReminderPhase::Active
    );
    assert_eq!(
        reminder_actions(&taper, ReminderPhase::Active),
        vec![ReminderAction::Pause, ReminderAction::Stop]
    );

    // Exactly at final scheduled moment (Aug 10 09:00): CourseCompleted!
    let at_final = ms(2026, 8, 10, 9, 0, &tz);
    assert!(is_course_completed(&taper, at_final, &tz));
    assert_eq!(
        reminder_phase_in_zone(&taper, at_final, &tz),
        ReminderPhase::CourseCompleted
    );
    // CourseCompleted offers ONLY Stop (no Pause)
    assert_eq!(
        reminder_actions(&taper, ReminderPhase::CourseCompleted),
        vec![ReminderAction::Stop]
    );
    // Backward-compat reminder_phase(rem, now) stays Active (no TZ)
    assert_eq!(reminder_phase(&taper, at_final), ReminderPhase::Active);

    // Inactive Phased reminder is Stopped, NOT CourseCompleted
    let mut stopped = taper.clone();
    stopped.active = false;
    assert!(!is_course_completed(&stopped, at_final, &tz));
    assert_eq!(
        reminder_phase_in_zone(&stopped, at_final, &tz),
        ReminderPhase::Stopped
    );

    // Non-Phased schedules are never CourseCompleted
    let daily = med(
        "d",
        ScheduleTimes::Daily {
            times: vec!["09:00".into()],
        },
        None,
        Some(1.0),
    );
    assert!(!is_course_completed(&daily, at_final, &tz));

    // Trailing rest phase: course completes right after final active moment, not at end of rest
    let trailing_rest = med(
        "trail-rest",
        ScheduleTimes::Phased {
            anchor_date: "2026-08-01".into(),
            phases: vec![
                PhaseRule {
                    duration_days: 3,
                    times: vec!["09:00".into()],
                    dose_units: Some(1.0),
                },
                PhaseRule {
                    duration_days: 10,
                    times: vec![],
                    dose_units: None,
                },
            ],
        },
        None,
        None,
    );
    assert!(!is_course_completed(
        &trailing_rest,
        ms(2026, 8, 3, 8, 59, &tz),
        &tz
    ));
    assert!(is_course_completed(
        &trailing_rest,
        ms(2026, 8, 3, 9, 0, &tz),
        &tz
    ));

    // Course >730d ([800d rest, 5d active]) is NOT falsely CourseCompleted at anchor
    let far_phased = med(
        "far",
        ScheduleTimes::Phased {
            anchor_date: "2026-08-01".into(),
            phases: vec![
                PhaseRule {
                    duration_days: 800,
                    times: vec![],
                    dose_units: None,
                },
                PhaseRule {
                    duration_days: 5,
                    times: vec!["09:00".into()],
                    dose_units: Some(1.0),
                },
            ],
        },
        None,
        None,
    );
    assert!(!is_course_completed(&far_phased, ms(2026, 8, 2, 9, 0, &tz), &tz));

    // Phased Task with live OccurrenceOverride keeps CourseCompleted false while o.to > now
    let mut phased_task = task("pt1", taper_sched);
    phased_task.overrides = vec![
        OccurrenceOverride {
            from: ms(2026, 8, 10, 9, 0, &tz),
            to: ms(2026, 8, 12, 15, 0, &tz),
            notice_id: None,
        },
        // Inert override whose `from` is not a scheduled moment must NOT hold it Active
        OccurrenceOverride {
            from: ms(2026, 8, 7, 9, 0, &tz),
            to: ms(2026, 8, 20, 9, 0, &tz),
            notice_id: None,
        },
    ];
    assert!(!is_course_completed(
        &phased_task,
        ms(2026, 8, 11, 9, 0, &tz),
        &tz
    ));
    assert_eq!(
        reminder_phase_in_zone(&phased_task, ms(2026, 8, 11, 9, 0, &tz), &tz),
        ReminderPhase::Active
    );
    assert!(is_course_completed(
        &phased_task,
        ms(2026, 8, 12, 15, 0, &tz),
        &tz
    ));
    assert_eq!(
        reminder_phase_in_zone(&phased_task, ms(2026, 8, 12, 15, 0, &tz), &tz),
        ReminderPhase::CourseCompleted
    );

    // plan_missed_sweep MUST NOT skip CourseCompleted reminders:
    // Taper ran Aug 1..=5, rest Aug 6..=8, final doses Aug 9 & Aug 10 09:00.
    // Suppose Aug 1..=9 were completed, and Aug 10 09:00 was NEVER answered.
    let mut completed_instances = Vec::new();
    for d in [1, 2, 3, 4, 5, 9] {
        let sched = ms(2026, 8, d, 9, 0, &tz);
        completed_instances.push(ReminderInstance {
            id: format!("i-{d}"),
            reminder_id: "taper".into(),
            user_id: "u1".into(),
            reminder_kind: ReminderKind::Medication,
            scheduled_time: sched,
            status: InstanceStatus::Completed,
            completed_at: Some(sched + 60_000),
            snoozed_until: None,
            snooze_count: 0,
            notes: None,
            units_consumed: Some(if d <= 5 { 3.0 } else { 1.0 }),
            created_at: sched,
            updated_at: sched + 60_000,
        });
    }

    // 1) At Aug 10 10:00 (CourseCompleted = true, inside 2h grace period of Aug 10 09:00): zero missed yet
    let now_inside_grace = ms(2026, 8, 10, 10, 0, &tz);
    assert!(is_course_completed(&taper, now_inside_grace, &tz));
    let verdicts_inside = plan_missed_sweep(&PlanMissedSweepInput {
        reminders: std::slice::from_ref(&taper),
        instances: &completed_instances,
        now: now_inside_grace,
        grace_period_ms: GRACE_PERIOD_MS,
        lookback_ms: SWEEP_LOOKBACK_MS,
        zone: &tz,
    });
    assert!(verdicts_inside.is_empty());

    // 2) At Aug 12 12:00 (CourseCompleted = true, past grace, inside 7-day lookback):
    //    Aug 10 09:00 MUST be swept as Missed; Aug 11 & Aug 12 emit zero misses!
    let now_post_grace = ms(2026, 8, 12, 12, 0, &tz);
    assert!(is_course_completed(&taper, now_post_grace, &tz));
    let verdicts_post = plan_missed_sweep(&PlanMissedSweepInput {
        reminders: std::slice::from_ref(&taper),
        instances: &completed_instances,
        now: now_post_grace,
        grace_period_ms: GRACE_PERIOD_MS,
        lookback_ms: SWEEP_LOOKBACK_MS,
        zone: &tz,
    });
    assert_eq!(verdicts_post.len(), 1);
    assert_eq!(verdicts_post[0].scheduled_time, ms(2026, 8, 10, 9, 0, &tz));
    assert_eq!(verdicts_post[0].instance_id, None);

    // 3) At Aug 20 12:00 (lookback floor = Aug 13 > Aug 10): zero occurrences / zero misses
    let verdicts_far = plan_missed_sweep(&PlanMissedSweepInput {
        reminders: std::slice::from_ref(&taper),
        instances: &completed_instances,
        now: ms(2026, 8, 20, 12, 0, &tz),
        grace_period_ms: GRACE_PERIOD_MS,
        lookback_ms: SWEEP_LOOKBACK_MS,
        zone: &tz,
    });
    assert!(verdicts_far.is_empty());
}

#[test]
fn refill_projection_and_supply_needed_for_tapers_and_cycles() {
    let tz = utc();
    let now = ms(2026, 8, 1, 8, 0, &tz);

    // 3-stage prednisone taper: 5d @ 3.0 (15), 5d @ 2.0 (10), 5d @ 1.0 (5) = 30 units total, base pills_per_dose = None
    let taper_25 = med("t25", prednisone_taper("2026-08-01"), Some(25.0), None);
    // 15 + 10 = 25 -> runs out at Day 11 (Aug 11 09:00)!
    assert_eq!(
        project_refill(&taper_25, now, &tz),
        RefillProjection::Outlook {
            occurrences_remaining: 10,
            runs_out_at: Some(ms(2026, 8, 11, 9, 0, &tz)),
            days_remaining: Some(10),
            warning_window_days: 7,
            needs_refill: false,
        }
    );

    // Supply outlasts finite course (50 units > 30 needed): tail uses first active step's dose_units (3.0)
    // 15 occurrences covered, 20.0 left -> floor(20 / 3) = 6 -> 15 + 6 = 21
    let taper_50 = med("t50", prednisone_taper("2026-08-01"), Some(50.0), None);
    assert_eq!(
        project_refill(&taper_50, now, &tz),
        RefillProjection::Outlook {
            occurrences_remaining: 21,
            runs_out_at: None,
            days_remaining: None,
            warning_window_days: 7,
            needs_refill: false,
        }
    );

    // Taper with rest phase and base pills_per_dose = None still projects
    let taper_rest = med(
        "tr",
        ScheduleTimes::Phased {
            anchor_date: "2026-08-01".into(),
            phases: vec![
                PhaseRule {
                    duration_days: 2,
                    times: vec!["09:00".into()],
                    dose_units: Some(4.0),
                },
                PhaseRule {
                    duration_days: 3,
                    times: vec![],
                    dose_units: None,
                },
                PhaseRule {
                    duration_days: 2,
                    times: vec!["09:00".into()],
                    dose_units: Some(1.0),
                },
            ],
        },
        Some(9.0), // 4 + 4 + 1 covered; 4th occurrence (Aug 7, cost 1.0) leaves 0? Wait: 9 - 4 - 4 - 1 = 0 -> runs out? No, 9.0 covers 4 + 4 + 1 = 9.0 (3 occurrences), 4th runs out at Aug 7!
        None,
    );
    assert_eq!(
        project_refill(&taper_rest, now, &tz),
        RefillProjection::Outlook {
            occurrences_remaining: 3,
            runs_out_at: Some(ms(2026, 8, 7, 9, 0, &tz)),
            days_remaining: Some(6),
            warning_window_days: 7,
            needs_refill: true,
        }
    );

    // Active phase missing dose_units when pills_per_dose is None -> Unprojectable(NoDoseSize)
    let taper_missing_dose = med(
        "t-miss",
        ScheduleTimes::Phased {
            anchor_date: "2026-08-01".into(),
            phases: vec![
                PhaseRule {
                    duration_days: 5,
                    times: vec!["09:00".into()],
                    dose_units: Some(3.0),
                },
                PhaseRule {
                    duration_days: 5,
                    times: vec!["09:00".into()],
                    dose_units: None,
                },
            ],
        },
        Some(20.0),
        None,
    );
    assert_eq!(
        project_refill(&taper_missing_dose, now, &tz),
        RefillProjection::Unprojectable(UnprojectableReason::NoDoseSize)
    );

    // Phased with base pills_per_dose = Some(1.0) uses phase.dose_units where present and base fallback otherwise
    let mut taper_mixed_fallback = taper_missing_dose;
    taper_mixed_fallback.pills_per_dose = Some(1.0);
    // 5 * 3.0 (15) + 5 * 1.0 (5) = 20.0; with 18.0 remaining: 5*3.0 + 3*1.0 = 18.0 (8 occurrences), runs out on 9th (Aug 9)
    taper_mixed_fallback.pills_remaining = Some(18.0);
    assert_eq!(
        project_refill(&taper_mixed_fallback, now, &tz),
        RefillProjection::Outlook {
            occurrences_remaining: 8,
            runs_out_at: Some(ms(2026, 8, 9, 9, 0, &tz)),
            days_remaining: Some(8),
            warning_window_days: 7,
            needs_refill: false,
        }
    );

    // Cycle with pills_per_dose = None and dose_units = Some(2.0) projects across off-days & >60d
    let qod = med(
        "qod",
        ScheduleTimes::Cycle {
            anchor_date: "2026-08-01".into(),
            active_days: 1,
            off_days: 1,
            times: vec!["09:00".into()],
            dose_units: Some(2.0),
        },
        Some(70.0), // 35 doses -> runs out on 36th occurrence = anchor + 70 days (2026-10-10)
        None,
    );
    assert_eq!(
        project_refill(&qod, now, &tz),
        RefillProjection::Outlook {
            occurrences_remaining: 35,
            runs_out_at: Some(ms(2026, 10, 10, 9, 0, &tz)),
            days_remaining: Some(70),
            warning_window_days: 7,
            needs_refill: false,
        }
    );

    // Cycle without dose_units and pills_per_dose = None -> NoDoseSize; Daily with pills_per_dose = None -> NoDoseSize
    let cyc_no_dose = med(
        "c-none",
        ScheduleTimes::Cycle {
            anchor_date: "2026-08-01".into(),
            active_days: 21,
            off_days: 7,
            times: vec!["09:00".into()],
            dose_units: None,
        },
        Some(30.0),
        None,
    );
    assert_eq!(
        project_refill(&cyc_no_dose, now, &tz),
        RefillProjection::Unprojectable(UnprojectableReason::NoDoseSize)
    );
    let daily_no_dose = med(
        "d-none",
        ScheduleTimes::Daily {
            times: vec!["09:00".into()],
        },
        Some(30.0),
        None,
    );
    assert_eq!(
        project_refill(&daily_no_dose, now, &tz),
        RefillProjection::Unprojectable(UnprojectableReason::NoDoseSize)
    );

    // project_supply_needed across 15-day prednisone taper and 21/7 cycle
    let c21 = med(
        "c21",
        ScheduleTimes::Cycle {
            anchor_date: "2026-08-01".into(),
            active_days: 21,
            off_days: 7,
            times: vec!["09:00".into()],
            dose_units: Some(1.5),
        },
        Some(10.0),
        None,
    );
    let needs = project_supply_needed(
        &[taper_25, c21],
        ms(2026, 8, 1, 9, 0, &tz),
        ms(2026, 8, 15, 9, 0, &tz),
        &tz,
    );
    assert_eq!(needs.len(), 2);
    // Med-c21 sorts before Med-t25
    assert_eq!(needs[0].reminder_id, "c21");
    assert_eq!(needs[0].occurrence_count, 15);
    assert_eq!(needs[0].units_needed, 22.5);
    assert_eq!(needs[0].shortfall_units, Some(12.5));

    assert_eq!(needs[1].reminder_id, "t25");
    assert_eq!(needs[1].occurrence_count, 15);
    assert_eq!(needs[1].units_needed, 30.0);
    assert_eq!(needs[1].shortfall_units, Some(5.0));
}

#[test]
fn timeline_row_dose_units_scheduled_dose_units_ffi_and_parser() {
    let tz = utc();
    let ny_tz = ny();
    let taper_med = med("t1", prednisone_taper("2026-08-01"), Some(30.0), None);
    let mut taper_stopped = taper_med.clone();
    taper_stopped.id = "t-stopped".into();
    taper_stopped.active = false;

    let cyc_med = med(
        "c1",
        ScheduleTimes::Cycle {
            anchor_date: "2026-08-01".into(),
            active_days: 21,
            off_days: 7,
            times: vec!["09:00".into()],
            dose_units: Some(2.5),
        },
        Some(20.0),
        None,
    );
    let prn_med = med(
        "prn",
        ScheduleTimes::AsNeeded {
            min_gap_minutes: 240,
            max_per_24h: None,
        },
        Some(10.0),
        Some(1.5),
    );
    let phased_task = task("pt", prednisone_taper("2026-08-01"));

    // scheduled_dose_units_at across phases, stopped reminder, PRN fallback, task, DST spring-forward, overrides
    assert_eq!(
        scheduled_dose_units_at(&taper_med, ms(2026, 8, 2, 9, 0, &tz), &tz),
        Some(3.0)
    );
    assert_eq!(
        scheduled_dose_units_at(&taper_stopped, ms(2026, 8, 7, 9, 0, &tz), &tz),
        Some(2.0)
    );
    assert_eq!(
        scheduled_dose_units_at(&taper_med, ms(2026, 8, 12, 9, 0, &tz), &tz),
        Some(1.0)
    );
    assert_eq!(
        scheduled_dose_units_at(&cyc_med, ms(2026, 8, 3, 9, 0, &tz), &tz),
        Some(2.5)
    );
    assert_eq!(
        scheduled_dose_units_at(&prn_med, ms(2026, 8, 3, 10, 0, &tz), &tz),
        Some(1.5)
    );
    assert_eq!(
        scheduled_dose_units_at(&phased_task, ms(2026, 8, 2, 9, 0, &tz), &tz),
        None
    );

    // Override on a phased med preserves source step's dose_units at target moment
    let mut moved_med = taper_med.clone();
    moved_med.overrides = vec![OccurrenceOverride {
        from: ms(2026, 8, 2, 9, 0, &tz),
        to: ms(2026, 8, 20, 12, 0, &tz),
        notice_id: None,
    }];
    assert_eq!(
        scheduled_dose_units_at(&moved_med, ms(2026, 8, 20, 12, 0, &tz), &tz),
        Some(3.0)
    );

    // DST spring-forward 03:00 vs 03:30 on Phased
    let dst_phased = med(
        "dst-p",
        ScheduleTimes::Phased {
            anchor_date: "2027-03-14".into(),
            phases: vec![PhaseRule {
                duration_days: 2,
                times: vec!["02:30".into(), "03:00".into()],
                dose_units: Some(4.0),
            }],
        },
        None,
        None,
    );
    assert_eq!(
        scheduled_dose_units_at(&dst_phased, ms(2027, 3, 14, 3, 0, &ny_tz), &ny_tz),
        Some(4.0)
    );
    assert_eq!(
        scheduled_dose_units_at(&dst_phased, ms(2027, 3, 14, 3, 30, &ny_tz), &ny_tz),
        Some(4.0)
    );

    // TimelineRow.dose_units: stored explicit units_consumed wins; stored legacy None resolves from schedule; predicted gets occurrence.dose_units; task gets None
    let day7 = ms(2026, 8, 7, 9, 0, &tz);
    let instances = vec![
        ReminderInstance {
            id: "inst-override".into(),
            reminder_id: "t1".into(),
            user_id: "u1".into(),
            reminder_kind: ReminderKind::Medication,
            scheduled_time: day7,
            status: InstanceStatus::Completed,
            completed_at: Some(day7 + 1000),
            snoozed_until: None,
            snooze_count: 0,
            notes: None,
            units_consumed: Some(4.5), // explicit override wins over phase's 2.0
            created_at: day7,
            updated_at: day7 + 1000,
        },
        ReminderInstance {
            id: "inst-legacy-stopped".into(),
            reminder_id: "t-stopped".into(),
            user_id: "u1".into(),
            reminder_kind: ReminderKind::Medication,
            scheduled_time: day7,
            status: InstanceStatus::Completed,
            completed_at: Some(day7 + 1000),
            snoozed_until: None,
            snooze_count: 0,
            notes: None,
            units_consumed: None, // resolved via scheduled_dose_units_at -> 2.0!
            created_at: day7,
            updated_at: day7 + 1000,
        },
    ];
    let rows = project_timeline(&ProjectTimelineInput {
        reminders: &[taper_med.clone(), taper_stopped, cyc_med.clone(), phased_task],
        instances: &instances,
        window: TimelineWindow {
            start: ms(2026, 8, 7, 0, 0, &tz),
            end: ms(2026, 8, 7, 23, 59, &tz),
        },
        now: ms(2026, 8, 7, 8, 0, &tz),
        zone: &tz,
        max_occurrences_per_reminder: DEFAULT_MAX_OCCURRENCES_PER_REMINDER,
    });
    assert_eq!(rows.len(), 4);
    let by_rem = |rid: &str| rows.iter().find(|r| r.reminder_id == rid).unwrap();
    assert_eq!(by_rem("t1").dose_units, Some(4.5));
    assert_eq!(by_rem("t-stopped").dose_units, Some(2.0));
    assert_eq!(by_rem("c1").dose_units, Some(2.5));
    assert_eq!(by_rem("pt").dose_units, None);

    // FFI exports & resolve_tz validation
    assert_eq!(
        ffi::reminder_phase_in_zone(taper_med.clone(), ms(2026, 8, 20, 9, 0, &tz), "bad/zone".into()),
        Err(TaskRxCoreError::InvalidTimezone {
            zone_id: "bad/zone".into()
        })
    );
    assert_eq!(
        ffi::is_course_completed(taper_med.clone(), ms(2026, 8, 20, 9, 0, &tz), "bad/zone".into()),
        Err(TaskRxCoreError::InvalidTimezone {
            zone_id: "bad/zone".into()
        })
    );
    assert_eq!(
        ffi::scheduled_dose_units_at(taper_med.clone(), day7, "bad/zone".into()),
        Err(TaskRxCoreError::InvalidTimezone {
            zone_id: "bad/zone".into()
        })
    );

    assert_eq!(
        ffi::is_course_completed(taper_med.clone(), ms(2026, 8, 20, 9, 0, &tz), "UTC".into()),
        Ok(true)
    );
    assert_eq!(
        ffi::reminder_phase_in_zone(taper_med.clone(), ms(2026, 8, 20, 9, 0, &tz), "UTC".into()),
        Ok(FfiReminderPhase::CourseCompleted)
    );
    assert_eq!(
        ffi::reminder_actions(taper_med.clone(), FfiReminderPhase::CourseCompleted),
        vec![ReminderAction::Stop]
    );
    assert_eq!(
        ffi::scheduled_dose_units_at(taper_med, day7, "UTC".into()),
        Ok(Some(2.0))
    );

    // Safe phrase parser additions
    let now_utc = ms(2026, 8, 1, 10, 0, &tz);
    let qod_reading = read_phrase("atorvastatin 20mg every other day at 09:00", now_utc);
    assert!(qod_reading.understood);
    assert!(is_savable_draft(&qod_reading.draft));
    assert_eq!(qod_reading.draft.name, "atorvastatin");
    assert_eq!(
        qod_reading.draft.schedule,
        ScheduleTimes::Cycle {
            anchor_date: "2026-08-01".into(),
            active_days: 1,
            off_days: 1,
            times: vec!["09:00".into()],
            dose_units: None,
        }
    );

    let phased_reading = read_phrase("prednisone 10mg daily at 09:00 for 10 days", now_utc);
    assert!(phased_reading.understood);
    assert!(is_savable_draft(&phased_reading.draft));
    assert_eq!(phased_reading.draft.name, "prednisone");
    assert_eq!(
        phased_reading.draft.schedule,
        ScheduleTimes::Phased {
            anchor_date: "2026-08-01".into(),
            phases: vec![PhaseRule {
                duration_days: 10,
                times: vec!["09:00".into()],
                dose_units: None,
            }],
        }
    );
}

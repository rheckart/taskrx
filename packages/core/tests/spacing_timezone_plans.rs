use std::collections::{HashMap, HashSet};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, Nonce};
use jiff::tz::TimeZone;
use taskrx_core::batch::{
    batch_notification_id_for_group, batch_slots, batch_slots_with_spacing,
};
use taskrx_core::domain::{
    InstanceStatus, MoveRefusal, Notice, NoticeResolution, NoticeRule, OccurrenceOverride,
    PauseWindow, PhaseRule, Plan, PlanStep, PlanStepAction, PlanStepOffset, Priority, Profile,
    Reminder, ReminderInstance, ReminderKind, ScheduleTimes, SourceKind, SpacingRule,
    TimezonePolicy, default_profile_id, instance_id_for, is_course_completed, move_refusal,
    reminder_phase_in_zone, ReminderPhase,
};
use taskrx_core::events::crypto::event_aad;
use taskrx_core::events::{
    DomainEvent, EVENT_KIND_E2EE_V1, EventError, EventStore, Hlc, MasterKey, WireEvent,
    open_envelope, seal_notice_envelope,
};
use taskrx_core::ffi::{self, FfiEventStore, FfiOccurrenceKey, TaskRxCoreError};
use taskrx_core::notices::proposals_for;
use taskrx_core::notifications::{
    desired_notifications_with_spacing, due_while_away_with_spacing, snooze_spec_with_spacing,
};
use taskrx_core::plan::{
    PlanProposal, PlanProposalRefusal, PlanProposedChange, plan_proposals,
};
use taskrx_core::refill::{RefillProjection, project_refill, project_supply_needed};
use taskrx_core::schedule::{effective_zone, latest_occurrence_before, next_occurrences};
use taskrx_core::spacing::{
    batch_group_for_reminder, spacing_status, spacing_statuses_for_profile,
};
use taskrx_core::timeline::{
    DEFAULT_MAX_OCCURRENCES_PER_REMINDER, ProjectTimelineInput, TimelineRow, TimelineWindow,
    project_timeline,
};

fn tz(name: &str) -> TimeZone {
    TimeZone::get(name).unwrap()
}

fn at_tz(year: i16, month: i8, day: i8, hour: i8, minute: i8, zone: &TimeZone) -> i64 {
    jiff::civil::date(year, month, day)
        .at(hour, minute, 0, 0)
        .to_zoned(zone.clone())
        .unwrap()
        .timestamp()
        .as_millisecond()
}

fn make_reminder(
    id: &str,
    profile_id: &str,
    kind: ReminderKind,
    name: &str,
    schedule: ScheduleTimes,
    timezone_policy: TimezonePolicy,
) -> Reminder {
    Reminder {
        id: id.into(),
        user_id: "u1".into(),
        profile_id: profile_id.into(),
        kind,
        name: name.into(),
        dosage: (kind == ReminderKind::Medication).then(|| "10mg".into()),
        instructions: None,
        schedule,
        timezone_policy,
        priority: Priority::Normal,
        tags: vec![],
        pills_remaining: (kind == ReminderKind::Medication).then_some(10.0),
        pills_per_dose: (kind == ReminderKind::Medication).then_some(1.0),
        refill_reminder_days: (kind == ReminderKind::Medication).then_some(7),
        caregiver_ids: vec![],
        active: true,
        created_at: 0,
        updated_at: 0,
        pauses: vec![],
        overrides: vec![],
        notice_rules: vec![],
    }
}

fn spacing_rule(
    id: &str,
    profile_id: &str,
    a: &str,
    b: &str,
    min_gap_minutes: i32,
    active: bool,
) -> SpacingRule {
    SpacingRule {
        id: id.into(),
        user_id: "u1".into(),
        profile_id: profile_id.into(),
        reminder_a_id: a.into(),
        reminder_b_id: b.into(),
        min_gap_minutes,
        label: Some("Take apart".into()),
        active,
        created_at: 1_000,
        updated_at: 1_000,
    }
}

fn completed_inst(reminder_id: &str, scheduled_time: i64, completed_at: i64) -> ReminderInstance {
    ReminderInstance {
        id: instance_id_for(reminder_id, scheduled_time),
        reminder_id: reminder_id.into(),
        user_id: "u1".into(),
        reminder_kind: ReminderKind::Medication,
        scheduled_time,
        status: InstanceStatus::Completed,
        completed_at: Some(completed_at),
        snoozed_until: None,
        snooze_count: 0,
        notes: None,
        units_consumed: Some(1.0),
        created_at: scheduled_time,
        updated_at: completed_at,
    }
}

// ============================================================================================
// 1. TimezonePolicy (ADR 0024 §2)
// ============================================================================================

#[test]
fn timezone_policy_serde_zero_migration_and_unknown_zone_fallback() {
    // Legacy Reminder JSON without timezonePolicy deserializes to FollowLocalClock
    let legacy_json = r#"{
        "id": "r1",
        "userId": "u1",
        "kind": "medication",
        "name": "Levothyroxine",
        "schedule": { "type": "daily", "times": ["08:00"] },
        "priority": "normal",
        "active": true,
        "createdAt": 1000,
        "updatedAt": 1000
    }"#;
    let rem: Reminder = serde_json::from_str(legacy_json).unwrap();
    assert_eq!(rem.timezone_policy, TimezonePolicy::FollowLocalClock);

    // FixedZone round-trips cleanly
    let fixed_rem = make_reminder(
        "r2",
        "self",
        ReminderKind::Medication,
        "Pinned",
        ScheduleTimes::Daily {
            times: vec!["09:00".into()],
        },
        TimezonePolicy::FixedZone {
            zone_id: "America/New_York".into(),
        },
    );
    let json = serde_json::to_string(&fixed_rem).unwrap();
    assert!(json.contains("\"fixedZone\""));
    assert!(json.contains("\"America/New_York\""));
    let parsed: Reminder = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed.timezone_policy, fixed_rem.timezone_policy);

    // Unknown or blank zone_id falls back cleanly to device_tz (crash-free, deterministic)
    let tokyo = tz("Asia/Tokyo");
    for bad in ["Mars/Olympus_Mons", "", "   ", "Invalid/Zone"] {
        let mut r = fixed_rem.clone();
        r.timezone_policy = TimezonePolicy::FixedZone {
            zone_id: bad.into(),
        };
        assert_eq!(effective_zone(&r, &tokyo), tokyo);
        assert_eq!(
            ffi::effective_zone_id(r.clone(), "Asia/Tokyo".into()).unwrap(),
            "Asia/Tokyo"
        );
        // next_occurrences succeeds deterministically using device_tz
        let from = at_tz(2027, 3, 13, 0, 0, &tokyo);
        let occs = next_occurrences(&r, from, 1, &tokyo).unwrap();
        assert_eq!(occs[0].fire_at, at_tz(2027, 3, 13, 9, 0, &tokyo));
    }
    assert!(ffi::is_valid_timezone("America/New_York".into()));
    assert!(ffi::is_valid_timezone("+05:30".into()));
    assert!(!ffi::is_valid_timezone("Mars/Olympus_Mons".into()));
    assert_eq!(
        ffi::effective_zone_id(fixed_rem, "Asia/Tokyo".into()).unwrap(),
        "America/New_York"
    );
}

#[test]
fn fixed_zone_observes_home_dst_across_travel_and_all_core_projections() {
    let ny = tz("America/New_York");
    let tokyo = tz("Asia/Tokyo"); // No DST (always UTC+9)
    let utc = TimeZone::UTC;

    // Daily 09:00 pinned to America/New_York, while traveler's device is in Asia/Tokyo!
    let pinned_med = make_reminder(
        "med-ny",
        "self",
        ReminderKind::Medication,
        "Clinic Dose",
        ScheduleTimes::Daily {
            times: vec!["09:00".into()],
        },
        TimezonePolicy::FixedZone {
            zone_id: "America/New_York".into(),
        },
    );
    let follow_med = make_reminder(
        "med-local",
        "self",
        ReminderKind::Medication,
        "Breakfast Dose",
        ScheduleTimes::Daily {
            times: vec!["09:00".into()],
        },
        TimezonePolicy::FollowLocalClock,
    );

    // US Spring-Forward DST weekend: 2027-03-13 (EST = UTC-5) -> 2027-03-14 (EDT = UTC-4)
    let from = at_tz(2027, 3, 13, 0, 0, &utc);
    let occs = next_occurrences(&pinned_med, from, 3, &tokyo).unwrap();
    assert_eq!(
        occs.iter().map(|o| o.fire_at).collect::<Vec<_>>(),
        vec![
            at_tz(2027, 3, 13, 9, 0, &ny), // 14:00Z (EST)
            at_tz(2027, 3, 14, 9, 0, &ny), // 13:00Z (EDT — 23h gap!)
            at_tz(2027, 3, 15, 9, 0, &ny), // 13:00Z (EDT)
        ]
    );
    assert_eq!(occs[1].fire_at - occs[0].fire_at, 23 * 3_600_000);
    assert_eq!(occs[2].fire_at - occs[1].fire_at, 24 * 3_600_000);

    // US Fall-Back DST weekend: 2027-11-06 (EDT = UTC-4) -> 2027-11-07 (EST = UTC-5)
    let fall_from = at_tz(2027, 11, 6, 0, 0, &utc);
    let fall_occs = next_occurrences(&pinned_med, fall_from, 2, &tokyo).unwrap();
    assert_eq!(fall_occs[0].fire_at, at_tz(2027, 11, 6, 9, 0, &ny));
    assert_eq!(fall_occs[1].fire_at, at_tz(2027, 11, 7, 9, 0, &ny));
    assert_eq!(fall_occs[1].fire_at - fall_occs[0].fire_at, 25 * 3_600_000);

    // Interval schedule remains elapsed-time invariant regardless of TimezonePolicy
    let interval_anchor = at_tz(2027, 3, 13, 12, 0, &utc);
    let interval_med = make_reminder(
        "med-int",
        "self",
        ReminderKind::Medication,
        "Antibiotic",
        ScheduleTimes::Interval {
            hours: 8,
            start_at: interval_anchor,
        },
        TimezonePolicy::FixedZone {
            zone_id: "America/New_York".into(),
        },
    );
    let int_occs = next_occurrences(&interval_med, interval_anchor - 1, 3, &tokyo).unwrap();
    assert_eq!(
        int_occs.iter().map(|o| o.fire_at).collect::<Vec<_>>(),
        vec![
            interval_anchor,
            interval_anchor + 8 * 3_600_000,
            interval_anchor + 16 * 3_600_000,
        ]
    );

    // latest_occurrence_before respects FixedZone (both Daily and Phased/Cycle backward walk)
    let check_now = at_tz(2027, 3, 14, 10, 0, &ny); // 2027-03-14 23:00 Tokyo
    assert_eq!(
        latest_occurrence_before(&pinned_med, check_now, &tokyo)
            .unwrap()
            .fire_at,
        at_tz(2027, 3, 14, 9, 0, &ny)
    );
    let phased_ny = make_reminder(
        "phased-ny",
        "self",
        ReminderKind::Medication,
        "Taper",
        ScheduleTimes::Phased {
            anchor_date: "2027-03-13".into(),
            phases: vec![PhaseRule {
                duration_days: 2,
                times: vec!["09:00".into()],
                dose_units: Some(2.0),
            }],
        },
        TimezonePolicy::FixedZone {
            zone_id: "America/New_York".into(),
        },
    );
    assert_eq!(
        latest_occurrence_before(&phased_ny, check_now, &tokyo)
            .unwrap()
            .fire_at,
        at_tz(2027, 3, 14, 9, 0, &ny)
    );
    // At 2027-03-14 12:00 Tokyo (= 2027-03-13 22:00 NY), NY's March 14 09:00 has NOT passed yet!
    let before_ny_final = at_tz(2027, 3, 14, 12, 0, &tokyo);
    assert!(!is_course_completed(&phased_ny, before_ny_final, &tokyo));
    assert_eq!(
        reminder_phase_in_zone(&phased_ny, before_ny_final, &tokyo),
        ReminderPhase::Active
    );
    // At 2027-03-14 09:01 NY, course is completed even if device is in Tokyo!
    assert!(is_course_completed(
        &phased_ny,
        at_tz(2027, 3, 14, 9, 1, &ny),
        &tokyo
    ));

    // project_timeline on Tokyo's 2027-03-13 local day shows:
    // - follow_med at 2027-03-13 09:00 Tokyo
    // - pinned_med at 2027-03-13 09:00 NY (= 2027-03-13 23:00 Tokyo!)
    let tokyo_day_start = at_tz(2027, 3, 13, 0, 0, &tokyo);
    let tokyo_day_end = at_tz(2027, 3, 13, 23, 59, &tokyo);
    let timeline = project_timeline(&ProjectTimelineInput {
        reminders: &[pinned_med.clone(), follow_med.clone()],
        instances: &[],
        window: TimelineWindow {
            start: tokyo_day_start,
            end: tokyo_day_end,
        },
        now: tokyo_day_start,
        zone: &tokyo,
        max_occurrences_per_reminder: DEFAULT_MAX_OCCURRENCES_PER_REMINDER,
    });
    assert_eq!(
        timeline
            .iter()
            .map(|r| (r.reminder_id.as_str(), r.scheduled_time))
            .collect::<Vec<_>>(),
        vec![
            ("med-local", at_tz(2027, 3, 13, 9, 0, &tokyo)),
            ("med-ny", at_tz(2027, 3, 13, 9, 0, &ny)),
        ]
    );

    // project_refill uses FixedZone for runs_out_at
    let mut refill_ny = pinned_med.clone();
    refill_ny.pills_remaining = Some(2.0);
    let RefillProjection::Outlook {
        occurrences_remaining,
        runs_out_at,
        ..
    } = project_refill(&refill_ny, at_tz(2027, 3, 13, 0, 0, &utc), &tokyo)
    else {
        panic!("expected Outlook");
    };
    assert_eq!(occurrences_remaining, 2);
    assert_eq!(runs_out_at, Some(at_tz(2027, 3, 15, 9, 0, &ny)));

    // project_supply_needed uses FixedZone over the exact window
    let needs = project_supply_needed(
        std::slice::from_ref(&pinned_med),
        at_tz(2027, 3, 13, 9, 0, &ny),
        at_tz(2027, 3, 15, 9, 0, &ny),
        &tokyo,
    );
    assert_eq!(needs.len(), 1);
    assert_eq!(needs[0].occurrence_count, 3);
    assert_eq!(needs[0].units_needed, 3.0);

    // FFI next_occurrences agrees byte-for-byte
    let ffi_occs =
        ffi::next_occurrences(pinned_med, from, 2, "Asia/Tokyo".into()).unwrap();
    assert_eq!(ffi_occs[0].fire_at, at_tz(2027, 3, 13, 9, 0, &ny));
    assert_eq!(ffi_occs[1].fire_at, at_tz(2027, 3, 14, 9, 0, &ny));
}

// ============================================================================================
// 2. SpacingRule + batch_slots split + Android shade safety + spacing_status (ADR 0024 §1)
// ============================================================================================

#[test]
fn spacing_rules_split_batches_deterministically_and_protect_android_shade() {
    let utc = TimeZone::UTC;
    let t8 = at_tz(2026, 10, 12, 8, 0, &utc);

    let row = |id: &str, profile: &str, name: &str| TimelineRow {
        reminder_id: id.into(),
        instance_id: None,
        profile_id: profile.into(),
        name: name.into(),
        dosage: Some("10mg".into()),
        kind: ReminderKind::Medication,
        scheduled_time: t8,
        status: InstanceStatus::Pending,
        snoozed_until: None,
        is_next: false,
        completed_at: None,
        dose_units: Some(1.0),
    };

    // Case 1: Levothyroxine + Calcium alone at 08:00 with SpacingRule -> NEVER batched!
    let levo_calc = vec![
        row("r-levo", "self", "Levothyroxine"),
        row("r-calc", "self", "Calcium"),
    ];
    let rule_lc = spacing_rule("sr-1", "self", "r-levo", "r-calc", 240, true);
    assert_eq!(batch_slots(&levo_calc).len(), 1); // without rule, they would batch
    assert!(batch_slots_with_spacing(&levo_calc, std::slice::from_ref(&rule_lc)).is_empty());

    // Inactive rule does NOT split
    let inactive_rule = spacing_rule("sr-off", "self", "r-levo", "r-calc", 240, false);
    assert_eq!(batch_slots_with_spacing(&levo_calc, &[inactive_rule]).len(), 1);

    // Rule in another profile ("mom") does NOT split "self"
    let mom_rule = spacing_rule("sr-mom", "mom", "r-levo", "r-calc", 240, true);
    assert_eq!(batch_slots_with_spacing(&levo_calc, &[mom_rule]).len(), 1);

    // Case 2: Transitive chain A—B—C: A and C can batch (group None), B isolated (group "g1")
    let chain_rows = vec![
        row("a", "self", "A"),
        row("b", "self", "B"),
        row("c", "self", "C"),
    ];
    let chain_rules = vec![
        spacing_rule("r1", "self", "a", "b", 120, true),
        spacing_rule("r2", "self", "b", "c", 120, true),
    ];
    let chain_slots = batch_slots_with_spacing(&chain_rows, &chain_rules);
    assert_eq!(chain_slots.len(), 1);
    assert_eq!(chain_slots[0].batch_group, None);
    assert_eq!(
        chain_slots[0]
            .rows
            .iter()
            .map(|r| r.reminder_id.as_str())
            .collect::<Vec<_>>(),
        vec!["a", "c"]
    );
    assert_eq!(batch_group_for_reminder("self", "a", &chain_rules), None);
    assert_eq!(
        batch_group_for_reminder("self", "b", &chain_rules),
        Some("g1".into())
    );
    assert_eq!(batch_group_for_reminder("self", "c", &chain_rules), None);

    // Case 3: Triangle clique A—B—C—A: all three receive distinct groups -> 0 batches
    let tri_rules = vec![
        spacing_rule("r1", "self", "a", "b", 120, true),
        spacing_rule("r2", "self", "b", "c", 120, true),
        spacing_rule("r3", "self", "c", "a", 120, true),
    ];
    assert!(batch_slots_with_spacing(&chain_rows, &tri_rules).is_empty());
    let g_a = batch_group_for_reminder("self", "a", &tri_rules);
    let g_b = batch_group_for_reminder("self", "b", &tri_rules);
    let g_c = batch_group_for_reminder("self", "c", &tri_rules);
    assert_ne!(g_a, g_b);
    assert_ne!(g_b, g_c);
    assert_ne!(g_a, g_c);

    // Case 4: Multi-pair A—B and C—D plus unspaced E -> two clean batches, zero spaced pair merged
    let multi_rows = vec![
        row("a", "self", "A"),
        row("b", "self", "B"),
        row("c", "self", "C"),
        row("d", "self", "D"),
        row("e", "self", "E"),
    ];
    let multi_rules = vec![
        spacing_rule("p1", "self", "a", "b", 240, true),
        spacing_rule("p2", "self", "c", "d", 180, true),
    ];
    // Permutation invariance: reversing rule order & swapping a/b gives identical groups
    let swapped_rules = vec![
        spacing_rule("p2", "self", "d", "c", 180, true),
        spacing_rule("p1", "self", "b", "a", 240, true),
    ];
    let slots1 = batch_slots_with_spacing(&multi_rows, &multi_rules);
    let slots2 = batch_slots_with_spacing(&multi_rows, &swapped_rules);
    assert_eq!(slots1, slots2);
    assert_eq!(slots1.len(), 2);
    for slot in &slots1 {
        let ids: HashSet<&str> = slot.rows.iter().map(|r| r.reminder_id.as_str()).collect();
        assert!(!(ids.contains("a") && ids.contains("b")));
        assert!(!(ids.contains("c") && ids.contains("d")));
    }

    // Batch notification IDs preserve backwards compat for default group & disambiguate split groups
    assert_eq!(
        batch_notification_id_for_group("self", t8, None),
        format!("batch-{t8}")
    );
    assert_eq!(
        batch_notification_id_for_group("self", t8, Some("g1")),
        format!("batch-{t8}-g1")
    );
    assert_eq!(
        batch_notification_id_for_group("mom", t8, None),
        format!("batch-mom-{t8}")
    );
    assert_eq!(
        batch_notification_id_for_group("mom", t8, Some("g2")),
        format!("batch-mom-{t8}-g2")
    );

    // NotificationSpec shade safety across desired_notifications_with_spacing, snooze, due_while_away
    let med_levo = make_reminder(
        "r-levo",
        "self",
        ReminderKind::Medication,
        "Levothyroxine",
        ScheduleTimes::Daily {
            times: vec!["08:00".into()],
        },
        TimezonePolicy::FollowLocalClock,
    );
    let med_calc = make_reminder(
        "r-calc",
        "self",
        ReminderKind::Medication,
        "Calcium",
        ScheduleTimes::Daily {
            times: vec!["08:00".into()],
        },
        TimezonePolicy::FollowLocalClock,
    );
    let task = make_reminder(
        "t-1",
        "self",
        ReminderKind::Task,
        "Call clinic",
        ScheduleTimes::Daily {
            times: vec!["08:00".into()],
        },
        TimezonePolicy::FollowLocalClock,
    );
    let profiles = vec![Profile {
        id: "self".into(),
        user_id: "u1".into(),
        name: "Me".into(),
        active: true,
        created_at: 0,
        updated_at: 0,
    }];
    let desired = desired_notifications_with_spacing(
        &[med_levo.clone(), med_calc.clone(), task.clone()],
        &profiles,
        std::slice::from_ref(&rule_lc),
        t8 - 3_600_000,
        &utc,
        &HashSet::new(),
        &HashMap::new(),
    );
    let levo_spec = desired.iter().find(|s| s.reminder_id == "r-levo").unwrap();
    let calc_spec = desired.iter().find(|s| s.reminder_id == "r-calc").unwrap();
    let task_spec = desired.iter().find(|s| s.reminder_id == "t-1").unwrap();
    assert_ne!(levo_spec.batch_group, calc_spec.batch_group);
    assert_eq!(calc_spec.batch_group, None); // "r-calc" < "r-levo"
    assert_eq!(levo_spec.batch_group, Some("g1".into()));
    assert_eq!(task_spec.batch_group, None);

    // Snooze spec carries the exact same batch_group as desired_notifications_with_spacing
    let snooze_levo = snooze_spec_with_spacing(
        &med_levo,
        &profiles,
        std::slice::from_ref(&rule_lc),
        t8,
        t8 + 600_000,
        t8,
    );
    let snooze_calc = snooze_spec_with_spacing(
        &med_calc,
        &profiles,
        std::slice::from_ref(&rule_lc),
        t8,
        t8 + 600_000,
        t8,
    );
    assert_eq!(snooze_levo.batch_group, levo_spec.batch_group);
    assert_eq!(snooze_calc.batch_group, calc_spec.batch_group);
    assert_ne!(snooze_levo.batch_group, snooze_calc.batch_group);

    // due_while_away_with_spacing carries the exact same batch_group
    let away = due_while_away_with_spacing(
        &[med_levo, med_calc],
        &[rule_lc],
        t8 + 30 * 60_000,
        &HashSet::new(),
        &utc,
    );
    assert_eq!(away.len(), 2);
    assert_ne!(away[0].batch_group, away[1].batch_group);
}

#[test]
fn spacing_status_window_boundaries_symmetry_and_profile_scoping() {
    let t0 = 1_700_000_000_000_i64;
    let min = 60_000_i64;

    let r_self_ab = spacing_rule("sr-ab", "self", "med-a", "med-b", 240, true); // 4h
    let r_self_ac = spacing_rule("sr-ac", "self", "med-a", "med-c", 120, true); // 2h
    let r_mom = spacing_rule("sr-mom", "mom", "med-a", "med-b", 300, true);
    let r_inactive = spacing_rule("sr-off", "self", "med-a", "med-d", 600, false);
    let rules = vec![r_self_ab, r_self_ac, r_mom, r_inactive];

    // Completed instances: med-b at t0, med-c at t0 + 180m, med-d at t0, med-b also skipped later
    let instances = vec![
        completed_inst("med-b", t0, t0),
        completed_inst("med-c", t0 + 180 * min, t0 + 180 * min),
        completed_inst("med-d", t0, t0),
        ReminderInstance {
            id: "skip-1".into(),
            reminder_id: "med-b".into(),
            user_id: "u1".into(),
            reminder_kind: ReminderKind::Medication,
            scheduled_time: t0 + 60 * min,
            status: InstanceStatus::Skipped,
            completed_at: None,
            snoozed_until: None,
            snooze_count: 0,
            notes: None,
            units_consumed: None,
            created_at: t0 + 60 * min,
            updated_at: t0 + 60 * min,
        },
    ];

    // At t0 + 239m:
    // - med-b completed at t0 -> ready_at = t0 + 240m (waiting: 1m left!)
    // - med-c completed at t0 + 180m -> ready_at = t0 + 300m (waiting: 61m left!)
    // - med-d rule is inactive -> ignored
    let st = spacing_status("med-a", "self", &rules, &instances, t0 + 239 * min);
    assert!(st.is_waiting(t0 + 239 * min));
    assert_eq!(st.ready_at, Some(t0 + 300 * min));
    assert_eq!(st.active_waits.len(), 2);
    assert_eq!(st.active_waits[0].rule_id, "sr-ac");
    assert_eq!(st.active_waits[0].partner_reminder_id, "med-c");
    assert_eq!(st.active_waits[0].ready_at, t0 + 300 * min);
    assert_eq!(st.active_waits[1].rule_id, "sr-ab");
    assert_eq!(st.active_waits[1].partner_reminder_id, "med-b");
    assert_eq!(st.active_waits[1].ready_at, t0 + 240 * min);

    // Exact boundary for med-b: at t0 + 240m, med-b wait is OVER, only med-c remains
    let st_b_done = spacing_status("med-a", "self", &rules, &instances, t0 + 240 * min);
    assert_eq!(st_b_done.active_waits.len(), 1);
    assert_eq!(st_b_done.active_waits[0].rule_id, "sr-ac");

    // Exact boundary for med-c: at t0 + 300m, ALL waits are over
    let st_all_done = spacing_status("med-a", "self", &rules, &instances, t0 + 300 * min);
    assert!(!st_all_done.is_waiting(t0 + 300 * min));
    assert_eq!(st_all_done.ready_at, None);
    assert!(st_all_done.active_waits.is_empty());

    // Symmetry: completing med-a at t0 puts med-b into wait for 240m
    let inst_a = vec![completed_inst("med-a", t0, t0)];
    let st_b = spacing_status("med-b", "self", &rules, &inst_a, t0 + 100 * min);
    assert!(st_b.is_waiting(t0 + 100 * min));
    assert_eq!(st_b.ready_at, Some(t0 + 240 * min));
    assert_eq!(st_b.active_waits[0].partner_reminder_id, "med-a");

    // Profile isolation: checking "mom" uses sr-mom (300m), not sr-ab (240m)
    let st_mom = spacing_status("med-b", "mom", &rules, &inst_a, t0 + 250 * min);
    assert!(st_mom.is_waiting(t0 + 250 * min));
    assert_eq!(st_mom.ready_at, Some(t0 + 300 * min));
    assert_eq!(st_mom.active_waits[0].rule_id, "sr-mom");

    // Future completed_at (> now) is ignored
    let st_early = spacing_status("med-a", "self", &rules, &instances, t0 + 10 * min);
    assert_eq!(st_early.active_waits.len(), 1); // only med-b (t0), NOT med-c (t0 + 180m)
    assert_eq!(st_early.active_waits[0].partner_reminder_id, "med-b");

    // spacing_statuses_for_profile returns only waiting active reminders in that profile
    let rem_a = make_reminder(
        "med-a",
        "self",
        ReminderKind::Medication,
        "A",
        ScheduleTimes::Daily {
            times: vec!["08:00".into()],
        },
        TimezonePolicy::FollowLocalClock,
    );
    let rem_b = make_reminder(
        "med-b",
        "self",
        ReminderKind::Medication,
        "B",
        ScheduleTimes::Daily {
            times: vec!["08:00".into()],
        },
        TimezonePolicy::FollowLocalClock,
    );
    let waiting = spacing_statuses_for_profile(
        &[rem_a, rem_b],
        "self",
        &rules,
        &instances,
        t0 + 200 * min,
    );
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].reminder_id, "med-a");
}

// ============================================================================================
// 3. Anchored Plan + Human-Approved Proposals + ADR 0014 Guard (ADR 0024 §3)
// ============================================================================================

#[test]
fn anchored_plan_proposals_approval_rejection_and_strict_invariants() {
    let ny = tz("America/New_York");
    let tokyo = tz("Asia/Tokyo");
    let now = at_tz(2026, 11, 1, 8, 0, &ny);
    let t0 = at_tz(2026, 11, 10, 9, 0, &ny); // Procedure on 2026-11-10 at 09:00 NY

    // Coordinated reminders:
    // 1. Prep pill (Once medication, pinned to NY clinic timezone!)
    let prep_med = make_reminder(
        "med-prep",
        "self",
        ReminderKind::Medication,
        "Bowel Prep",
        ScheduleTimes::Once {
            at: at_tz(2026, 11, 5, 18, 0, &ny),
        },
        TimezonePolicy::FixedZone {
            zone_id: "America/New_York".into(),
        },
    );
    // 2. Arrival task (Backlog/None -> Once at T0 - 120m)
    let arrive_task = make_reminder(
        "task-arrive",
        "self",
        ReminderKind::Task,
        "Arrive at clinic",
        ScheduleTimes::None,
        TimezonePolicy::FixedZone {
            zone_id: "America/New_York".into(),
        },
    );
    // 3. Recovery taper (Phased medication -> updates anchor_date to T0 + 1d)
    let recovery_med = make_reminder(
        "med-recover",
        "self",
        ReminderKind::Medication,
        "Steroid Taper",
        ScheduleTimes::Phased {
            anchor_date: "2026-11-02".into(),
            phases: vec![PhaseRule {
                duration_days: 3,
                times: vec!["09:00".into()],
                dose_units: Some(2.0),
            }],
        },
        TimezonePolicy::FollowLocalClock,
    );
    // 4. Recurring weekly task (Tuesday 09:00 -> moved via OccurrenceOverride to Tuesday 14:00)
    // 2026-11-10 is Tuesday (weekday 2)
    let weekly_task = make_reminder(
        "task-weekly",
        "self",
        ReminderKind::Task,
        "Weekly walk",
        ScheduleTimes::Weekly {
            days_of_week: vec![2],
            times: vec!["09:00".into()],
        },
        TimezonePolicy::FixedZone {
            zone_id: "America/New_York".into(),
        },
    );
    // 5. As-needed medication (unsupported by Plan)
    let prn_med = make_reminder(
        "med-prn",
        "self",
        ReminderKind::Medication,
        "Ibuprofen",
        ScheduleTimes::AsNeeded {
            min_gap_minutes: 240,
            max_per_24h: Some(4),
        },
        TimezonePolicy::FollowLocalClock,
    );
    // 6. Another profile's reminder (must be refused with ProfileMismatch)
    let mom_med = make_reminder(
        "med-mom",
        "mom",
        ReminderKind::Medication,
        "Mom Med",
        ScheduleTimes::Once { at: t0 },
        TimezonePolicy::FollowLocalClock,
    );
    // 7. Stopped reminder (must be refused with ReminderStopped)
    let mut stopped_task = make_reminder(
        "task-stopped",
        "self",
        ReminderKind::Task,
        "Old task",
        ScheduleTimes::None,
        TimezonePolicy::FollowLocalClock,
    );
    stopped_task.active = false;

    let plan = Plan {
        id: "plan-proc".into(),
        user_id: "u1".into(),
        profile_id: "self".into(),
        name: "Procedure Prep".into(),
        anchor_at: t0,
        anchor_date: Some("2026-11-10".into()),
        steps: vec![
            PlanStep {
                id: "s-prep".into(),
                reminder_id: "med-prep".into(),
                offset: PlanStepOffset::CivilDayTime {
                    offset_days: -1,
                    time: "18:00".into(),
                },
                action: PlanStepAction::UpdateSchedule,
                label: Some("Evening before".into()),
            },
            PlanStep {
                id: "s-arrive".into(),
                reminder_id: "task-arrive".into(),
                offset: PlanStepOffset::MinutesFromAnchor {
                    offset_minutes: -120,
                },
                action: PlanStepAction::UpdateSchedule,
                label: Some("2h before".into()),
            },
            PlanStep {
                id: "s-recover".into(),
                reminder_id: "med-recover".into(),
                offset: PlanStepOffset::CivilDayTime {
                    offset_days: 1,
                    time: "09:00".into(),
                },
                action: PlanStepAction::UpdateSchedule,
                label: Some("Day after".into()),
            },
            PlanStep {
                id: "s-override".into(),
                reminder_id: "task-weekly".into(),
                offset: PlanStepOffset::CivilDayTime {
                    offset_days: 0,
                    time: "14:00".into(),
                },
                action: PlanStepAction::OverrideOccurrence,
                label: Some("Push walk to afternoon".into()),
            },
            // Medication with OverrideOccurrence MUST be refused (ADR 0013)!
            PlanStep {
                id: "s-med-ov".into(),
                reminder_id: "med-prep".into(),
                offset: PlanStepOffset::CivilDayTime {
                    offset_days: 0,
                    time: "12:00".into(),
                },
                action: PlanStepAction::OverrideOccurrence,
                label: None,
            },
            PlanStep {
                id: "s-prn".into(),
                reminder_id: "med-prn".into(),
                offset: PlanStepOffset::CivilDayTime {
                    offset_days: 0,
                    time: "10:00".into(),
                },
                action: PlanStepAction::UpdateSchedule,
                label: None,
            },
            PlanStep {
                id: "s-mom".into(),
                reminder_id: "med-mom".into(),
                offset: PlanStepOffset::CivilDayTime {
                    offset_days: 0,
                    time: "10:00".into(),
                },
                action: PlanStepAction::UpdateSchedule,
                label: None,
            },
            PlanStep {
                id: "s-stopped".into(),
                reminder_id: "task-stopped".into(),
                offset: PlanStepOffset::CivilDayTime {
                    offset_days: 0,
                    time: "10:00".into(),
                },
                action: PlanStepAction::UpdateSchedule,
                label: None,
            },
            PlanStep {
                id: "s-missing".into(),
                reminder_id: "does-not-exist".into(),
                offset: PlanStepOffset::CivilDayTime {
                    offset_days: 0,
                    time: "10:00".into(),
                },
                action: PlanStepAction::UpdateSchedule,
                label: None,
            },
        ],
        active: true,
        created_at: now,
        updated_at: now,
    };

    let reminders = vec![
        prep_med.clone(),
        arrive_task.clone(),
        recovery_med.clone(),
        weekly_task.clone(),
        prn_med,
        mom_med,
        stopped_task,
    ];

    // Evaluate while device is in Tokyo — NY-pinned reminders still compute in America/New_York!
    let proposals = plan_proposals(&plan, &reminders, &[], now, &tokyo);
    assert_eq!(proposals.len(), 9);

    // 1. med-prep -> Once at 2026-11-09 18:00 NY
    assert!(proposals[0].applies());
    assert_eq!(
        proposals[0].change,
        Some(PlanProposedChange::UpdateSchedule {
            schedule: ScheduleTimes::Once {
                at: at_tz(2026, 11, 9, 18, 0, &ny),
            },
        })
    );
    // 2. task-arrive -> Once at T0 - 120m (= 2026-11-10 07:00 NY)
    assert!(proposals[1].applies());
    assert_eq!(
        proposals[1].change,
        Some(PlanProposedChange::UpdateSchedule {
            schedule: ScheduleTimes::Once {
                at: t0 - 120 * 60_000,
            },
        })
    );
    // 3. med-recover -> Phased with anchor_date shifted to 2026-11-11
    assert!(proposals[2].applies());
    assert_eq!(
        proposals[2].change,
        Some(PlanProposedChange::UpdateSchedule {
            schedule: ScheduleTimes::Phased {
                anchor_date: "2026-11-11".into(),
                phases: vec![PhaseRule {
                    duration_days: 3,
                    times: vec!["09:00".into()],
                    dose_units: Some(2.0),
                }],
            },
        })
    );
    // 4. task-weekly -> OccurrenceOverride from Tue 09:00 NY to Tue 14:00 NY with notice_id = None!
    assert!(proposals[3].applies());
    assert_eq!(
        proposals[3].change,
        Some(PlanProposedChange::AddOverride {
            occurrence_override: OccurrenceOverride {
                from: at_tz(2026, 11, 10, 9, 0, &ny),
                to: at_tz(2026, 11, 10, 14, 0, &ny),
                notice_id: None,
            },
        })
    );
    // 5..9: all refusals
    assert_eq!(
        proposals[4].refusal,
        Some(PlanProposalRefusal::Move {
            reason: MoveRefusal::NotATask
        })
    );
    assert_eq!(
        proposals[5].refusal,
        Some(PlanProposalRefusal::UnsupportedSchedule)
    );
    assert_eq!(
        proposals[6].refusal,
        Some(PlanProposalRefusal::ProfileMismatch)
    );
    assert_eq!(
        proposals[7].refusal,
        Some(PlanProposalRefusal::ReminderStopped)
    );
    assert_eq!(
        proposals[8].refusal,
        Some(PlanProposalRefusal::ReminderNotFound)
    );

    // Inactive plan emits zero proposals
    let mut inactive_plan = plan.clone();
    inactive_plan.active = false;
    assert!(plan_proposals(&inactive_plan, &reminders, &[], now, &ny).is_empty());

    // STRICT ADR 0014 INVARIANT: External Notices STILL NEVER move medications!
    let mut med_with_rule = prep_med.clone();
    med_with_rule.notice_rules = vec![NoticeRule {
        source_kind: SourceKind::Email,
        source_value: "clinic@example.com".into(),
        terms: vec!["prep".into()],
    }];
    let external_notice = Notice {
        id: "n-ext".into(),
        user_id: "u1".into(),
        source_kind: SourceKind::Email,
        source_value: "clinic@example.com".into(),
        title: "Prep moved".into(),
        sentence: Some("Your prep is moved to 2026-11-12 at 18:00.".into()),
        received_at: now,
        external_id: Some("ext-1".into()),
        resolution: NoticeResolution::None,
        resolved_at: None,
        created_at: now,
        updated_at: now,
    };
    assert!(proposals_for(&external_notice, &[med_with_rule.clone()], &[], now, &ny).is_empty());
    assert_eq!(
        move_refusal(
            &med_with_rule,
            at_tz(2026, 11, 5, 18, 0, &ny),
            at_tz(2026, 11, 12, 18, 0, &ny),
            now,
            &[],
        ),
        Some(MoveRefusal::NotATask)
    );

    // Pause wins over OverrideOccurrence in Plan too
    let mut paused_weekly = weekly_task;
    paused_weekly.pauses = vec![PauseWindow {
        from: at_tz(2026, 11, 10, 0, 0, &ny),
        until: Some(at_tz(2026, 11, 11, 0, 0, &ny)),
    }];
    let paused_plan = Plan {
        steps: vec![plan.steps[3].clone()],
        ..plan
    };
    let paused_props = plan_proposals(&paused_plan, &[paused_weekly], &[], now, &ny);
    assert_eq!(
        paused_props[0].refusal,
        Some(PlanProposalRefusal::Move {
            reason: MoveRefusal::InAPause
        })
    );
}

// ============================================================================================
// 4. EventStore CRUD, SQLite persistence, CRDT sync, Unknown-compat, and UniFFI bridge
// ============================================================================================

#[test]
fn event_store_roundtrip_crdt_convergence_plan_approval_and_ffi_bridge() {
    let key = MasterKey::generate();
    let rec_key = key.to_recovery_key();
    let ny = tz("America/New_York");
    let now = at_tz(2026, 11, 1, 8, 0, &ny);
    let t0 = at_tz(2026, 11, 10, 9, 0, &ny);

    let tmp_db = std::env::temp_dir().join(format!(
        "taskrx_phase4_store_{}.sqlite3",
        uuid::Uuid::new_v4()
    ));

    // Create reminders, spacing rules, and plan via FfiEventStore, persist to SQLite, and reopen
    {
        let store = FfiEventStore::open(
            tmp_db.to_string_lossy().into_owned(),
            rec_key.clone(),
            "dev-a".into(),
        )
        .unwrap();

        let med_a = make_reminder(
            "med-levo",
            "self",
            ReminderKind::Medication,
            "Levothyroxine",
            ScheduleTimes::Once {
                at: at_tz(2026, 11, 5, 8, 0, &ny),
            },
            TimezonePolicy::FixedZone {
                zone_id: "America/New_York".into(),
            },
        );
        let med_b = make_reminder(
            "med-calc",
            "self",
            ReminderKind::Medication,
            "Calcium",
            ScheduleTimes::Daily {
                times: vec!["08:00".into()],
            },
            TimezonePolicy::FollowLocalClock,
        );
        let task_w = make_reminder(
            "task-w",
            "self",
            ReminderKind::Task,
            "Prep bag",
            ScheduleTimes::Weekly {
                days_of_week: vec![2],
                times: vec!["09:00".into()],
            },
            TimezonePolicy::FixedZone {
                zone_id: "America/New_York".into(),
            },
        );
        store.create_reminder(med_a, None, now).unwrap();
        store.create_reminder(med_b, None, now + 1).unwrap();
        store.create_reminder(task_w, None, now + 2).unwrap();

        // Update timezone_policy via ReminderEventPatch JSON
        store
            .update_reminder_patch_json(
                "med-calc".into(),
                r#"{"timezonePolicy":{"type":"fixedZone","zoneId":"America/Chicago"}}"#.into(),
                now + 3,
                now + 3,
            )
            .unwrap();
        assert_eq!(
            store.get_reminder("med-calc".into()).unwrap().unwrap().timezone_policy,
            TimezonePolicy::FixedZone {
                zone_id: "America/Chicago".into()
            }
        );

        // SpacingRule validation & CRUD
        let bad_self_loop = spacing_rule("sr-bad", "self", "med-levo", "med-levo", 60, true);
        assert!(matches!(
            store.upsert_spacing_rule(bad_self_loop, now + 4),
            Err(TaskRxCoreError::InvalidArgument { .. })
        ));
        let bad_gap = spacing_rule("sr-bad2", "self", "med-levo", "med-calc", 0, true);
        assert!(matches!(
            store.upsert_spacing_rule(bad_gap, now + 4),
            Err(TaskRxCoreError::InvalidArgument { .. })
        ));
        let bad_profile = spacing_rule("sr-bad3", "mom", "med-levo", "med-calc", 120, true);
        assert!(matches!(
            store.upsert_spacing_rule(bad_profile, now + 4),
            Err(TaskRxCoreError::InvalidArgument { .. })
        ));

        let good_rule = spacing_rule("sr-1", "self", "med-levo", "med-calc", 240, true);
        store.upsert_spacing_rule(good_rule, now + 5).unwrap();
        assert_eq!(
            store
                .list_spacing_rules("u1".into(), Some("self".into()), false)
                .unwrap()
                .len(),
            1
        );

        // Plan CRUD: upserting a Plan MUST NOT mutate any Reminder!
        let plan = Plan {
            id: "plan-1".into(),
            user_id: "u1".into(),
            profile_id: "self".into(),
            name: "Clinic Prep".into(),
            anchor_at: t0,
            anchor_date: Some("2026-11-10".into()),
            steps: vec![
                PlanStep {
                    id: "st-1".into(),
                    reminder_id: "med-levo".into(),
                    offset: PlanStepOffset::CivilDayTime {
                        offset_days: -1,
                        time: "18:00".into(),
                    },
                    action: PlanStepAction::UpdateSchedule,
                    label: Some("Prep dose".into()),
                },
                PlanStep {
                    id: "st-2".into(),
                    reminder_id: "task-w".into(),
                    offset: PlanStepOffset::CivilDayTime {
                        offset_days: 0,
                        time: "15:00".into(),
                    },
                    action: PlanStepAction::OverrideOccurrence,
                    label: Some("Move bag prep".into()),
                },
            ],
            active: true,
            created_at: now + 6,
            updated_at: now + 6,
        };
        store.upsert_plan(plan.clone(), now + 6).unwrap();

        // Confirm reminders are UNTOUCHED before approval!
        let untouched_med = store.get_reminder("med-levo".into()).unwrap().unwrap();
        assert_eq!(
            untouched_med.schedule,
            ScheduleTimes::Once {
                at: at_tz(2026, 11, 5, 8, 0, &ny)
            }
        );
        let untouched_task = store.get_reminder("task-w".into()).unwrap().unwrap();
        assert!(untouched_task.overrides.is_empty());

        // Generate proposals via FFI
        let rems = store.list_reminders("u1".into(), None, true).unwrap();
        let props = ffi::plan_proposals(plan, rems, vec![], now + 7, "Asia/Tokyo".into()).unwrap();
        assert_eq!(props.len(), 2);
        assert!(props.iter().all(|p| ffi::plan_proposal_applies(p.clone())));

        // Attempting to forge an AddOverride on a Medication MUST fail atomically (nothing written!)
        let forged_med_override = PlanProposal {
            plan_id: "plan-1".into(),
            profile_id: "self".into(),
            step_id: "forged".into(),
            reminder_id: "med-levo".into(),
            reminder_name: Some("Levothyroxine".into()),
            reminder_kind: Some(ReminderKind::Medication),
            label: None,
            proposed_at: Some(t0),
            proposed_date: Some("2026-11-10".into()),
            change: Some(PlanProposedChange::AddOverride {
                occurrence_override: OccurrenceOverride {
                    from: at_tz(2026, 11, 5, 8, 0, &ny),
                    to: t0,
                    notice_id: None,
                },
            }),
            refusal: None,
        };
        assert!(matches!(
            store.apply_plan_proposals(
                vec![props[0].clone(), forged_med_override],
                now + 8,
                now + 8,
            ),
            Err(TaskRxCoreError::Rejected { .. })
        ));
        // Atomic rollback: props[0] was NOT applied either!
        assert_eq!(
            store.get_reminder("med-levo".into()).unwrap().unwrap().schedule,
            ScheduleTimes::Once {
                at: at_tz(2026, 11, 5, 8, 0, &ny)
            }
        );

        // Now explicitly approve both valid proposals!
        let applied_ids = store
            .apply_plan_proposals(props.clone(), now + 9, now + 9)
            .unwrap();
        assert_eq!(applied_ids.len(), 2);

        // Re-proposing immediately reports NoChange for both steps!
        let updated_rems = store.list_reminders("u1".into(), None, true).unwrap();
        let updated_plan = store.get_plan("plan-1".into()).unwrap().unwrap();
        let re_props = ffi::plan_proposals(
            updated_plan.clone(),
            updated_rems.clone(),
            vec![],
            now + 10,
            "America/New_York".into(),
        )
        .unwrap();
        assert!(re_props.iter().all(|p| p.refusal == Some(PlanProposalRefusal::NoChange)));

        // Shifting an already-overridden task-w step from 15:00 -> 16:00 unwraps the base `from`
        // (09:00) so the replacement override stays live in `next_occurrences`!
        let mut shifted_ov_plan = updated_plan;
        shifted_ov_plan.steps[1].offset = PlanStepOffset::CivilDayTime {
            offset_days: 0,
            time: "16:00".into(),
        };
        let shifted_ov_props = ffi::plan_proposals(
            shifted_ov_plan,
            updated_rems,
            vec![],
            now + 11,
            "America/New_York".into(),
        )
        .unwrap();
        assert_eq!(shifted_ov_props[0].refusal, Some(PlanProposalRefusal::NoChange));
        assert!(shifted_ov_props[1].applies());
        assert_eq!(
            shifted_ov_props[1].change,
            Some(PlanProposedChange::AddOverride {
                occurrence_override: OccurrenceOverride {
                    from: at_tz(2026, 11, 10, 9, 0, &ny),
                    to: at_tz(2026, 11, 10, 16, 0, &ny),
                    notice_id: None,
                },
            })
        );
    }

    // Reopen SQLite WAL store from disk and verify everything survived + syncs cleanly to a 2nd device!
    {
        let reopened = EventStore::open(&tmp_db, key.clone(), "dev-a").unwrap();
        let med_levo = reopened.get_reminder("med-levo").unwrap().unwrap();
        assert_eq!(
            med_levo.timezone_policy,
            TimezonePolicy::FixedZone {
                zone_id: "America/New_York".into()
            }
        );
        assert_eq!(
            med_levo.schedule,
            ScheduleTimes::Once {
                at: at_tz(2026, 11, 9, 18, 0, &ny)
            }
        );
        let task_w = reopened.get_reminder("task-w").unwrap().unwrap();
        assert_eq!(task_w.overrides.len(), 1);
        assert_eq!(task_w.overrides[0].notice_id, None);
        assert_eq!(task_w.overrides[0].to, at_tz(2026, 11, 10, 15, 0, &ny));

        assert_eq!(
            reopened.get_spacing_rule("sr-1").unwrap().unwrap().min_gap_minutes,
            240
        );
        assert_eq!(reopened.get_plan("plan-1").unwrap().unwrap().name, "Clinic Prep");

        // Deleting the Plan leaves the approved Reminder schedules/overrides 100% intact!
        reopened.delete_plan("plan-1", now + 20, now + 20).unwrap();
        assert!(reopened.get_plan("plan-1").unwrap().is_none());
        assert_eq!(
            reopened.get_reminder("med-levo").unwrap().unwrap().schedule,
            ScheduleTimes::Once {
                at: at_tz(2026, 11, 9, 18, 0, &ny)
            }
        );

        // Two-device CRDT sync in reversed event order converges identically
        let mut wires = reopened.pending_events().unwrap();
        wires.reverse();
        let peer = EventStore::open_in_memory(key.clone(), "dev-b").unwrap();
        let report = peer.ingest_remote(&wires).unwrap();
        assert_eq!(report.rejected, 0);
        assert_eq!(
            peer.list_reminders("u1", None, true).unwrap(),
            reopened.list_reminders("u1", None, true).unwrap()
        );
        assert_eq!(
            peer.list_spacing_rules("u1", None, true).unwrap(),
            reopened.list_spacing_rules("u1", None, true).unwrap()
        );
        assert_eq!(
            peer.list_plans("u1", None, true).unwrap(),
            reopened.list_plans("u1", None, true).unwrap()
        );

        // LocalUserAdopted remaps SpacingRule and Plan user_id cleanly
        let adopt_w = peer
            .append_local(
                DomainEvent::LocalUserAdopted {
                    from_user_id: "u1".into(),
                    to_user_id: "cloud-u1".into(),
                },
                now + 30,
            )
            .unwrap();
        reopened.ingest_remote(&[adopt_w]).unwrap();
        assert_eq!(
            reopened
                .list_spacing_rules("cloud-u1", Some("self"), false)
                .unwrap()
                .len(),
            1
        );

        // Reopening a completed dose immediately clears spacing_status wait
        let inst_id = instance_id_for("med-calc", now);
        reopened
            .answer_occurrence(
                taskrx_core::events::store::AnswerOccurrenceInput {
                    instance_id: inst_id.clone(),
                    reminder_id: "med-calc".into(),
                    user_id: "cloud-u1".into(),
                    reminder_kind: ReminderKind::Medication,
                    scheduled_time: now,
                    status: InstanceStatus::Completed,
                    completed_at: Some(now),
                    snoozed_until: None,
                    snooze_count_delta: 0,
                    notes: None,
                    units_consumed: Some(1.0),
                    created_at: now,
                    updated_at: now,
                },
                now + 31,
            )
            .unwrap();
        let rules = reopened
            .list_spacing_rules("cloud-u1", Some("self"), false)
            .unwrap();
        let insts = reopened
            .list_instances("cloud-u1", None, None, None, None, None)
            .unwrap();
        assert!(spacing_status("med-levo", "self", &rules, &insts, now + 60_000).is_waiting(now + 60_000));
        reopened.reopen_occurrence(&inst_id, now + 32, now + 32).unwrap();
        let insts_after = reopened
            .list_instances("cloud-u1", None, None, None, None, None)
            .unwrap();
        assert!(
            !spacing_status("med-levo", "self", &rules, &insts_after, now + 60_000)
                .is_waiting(now + 60_000)
        );

        // Deleting a spacing rule removes it; re-upserting with newer HLC revives it
        reopened
            .delete_spacing_rule("sr-1", now + 40, now + 40)
            .unwrap();
        assert!(reopened.get_spacing_rule("sr-1").unwrap().is_none());
        let revived = spacing_rule("sr-1", "self", "med-levo", "med-calc", 180, true);
        reopened.upsert_spacing_rule(&revived, now + 50).unwrap();
        assert_eq!(
            reopened.get_spacing_rule("sr-1").unwrap().unwrap().min_gap_minutes,
            180
        );

        // sealed_notice_v1 strictly rejects PlanUpserted and SpacingRuleUpserted (ADR 0014 guard)
        let pub_b64 = key.mailbox_pubkey_base64();
        let hlc = Hlc {
            wall_ms: now + 60,
            counter: 0,
            device_id: "relay".into(),
        };
        let sealed_plan = seal_notice_envelope(
            &pub_b64,
            "evt-sealed-plan",
            &hlc,
            &DomainEvent::PlanUpserted {
                plan_id: "evil-plan".into(),
                user_id: "cloud-u1".into(),
                profile_id: default_profile_id(),
                name: "Injected".into(),
                anchor_at: t0,
                anchor_date: None,
                steps: vec![],
                active: true,
                created_at: now,
                updated_at: now,
            },
        )
        .unwrap();
        let sealed_rep = reopened.ingest_remote(&[sealed_plan]).unwrap();
        assert_eq!(sealed_rep.rejected, 1);
        assert!(reopened.get_plan("evil-plan").unwrap().is_none());

        // Phase 1 forward-compat: unknown future e2ee_v1 event still decodes to DomainEvent::Unknown
        let future_hlc = Hlc {
            wall_ms: now + 70,
            counter: 0,
            device_id: "future-dev".into(),
        };
        let aad = event_aad(
            "evt-future-v99",
            future_hlc.wall_ms,
            future_hlc.counter,
            &future_hlc.device_id,
        );
        let nonce_bytes = [7u8; 12];
        let ct = ChaCha20Poly1305::new((&key.event_aead_key()).into())
            .encrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: br#"{"type":"futurePhase99Event","payload":42}"#,
                    aad: &aad,
                },
            )
            .unwrap();
        let future_wire = WireEvent {
            event_id: "evt-future-v99".into(),
            hlc_wall_ms: future_hlc.wall_ms,
            hlc_counter: future_hlc.counter,
            device_id: future_hlc.device_id,
            server_seq: Some(999),
            kind: EVENT_KIND_E2EE_V1.into(),
            nonce: BASE64.encode(nonce_bytes),
            ciphertext: BASE64.encode(ct),
        };
        assert_eq!(open_envelope(&key, &future_wire).unwrap(), DomainEvent::Unknown);
        let unk_rep = reopened.ingest_remote(&[future_wire]).unwrap();
        assert_eq!(unk_rep.accepted, 1);
        assert_eq!(unk_rep.highest_server_seq, Some(999));

        // Direct EventStore::apply_plan_proposals error check on NotFound
        let missing_prop = PlanProposal {
            plan_id: "p".into(),
            profile_id: "self".into(),
            step_id: "s".into(),
            reminder_id: "no-such-rem".into(),
            reminder_name: None,
            reminder_kind: None,
            label: None,
            proposed_at: Some(t0),
            proposed_date: None,
            change: Some(PlanProposedChange::UpdateSchedule {
                schedule: ScheduleTimes::Once { at: t0 },
            }),
            refusal: None,
        };
        assert!(matches!(
            reopened.apply_plan_proposals(&[missing_prop], now + 80, now + 80),
            Err(EventError::NotFound(_))
        ));
    }

    // Reopen once more to confirm unknown event in SQLite never breaks EventStore::open
    let reopened2 = EventStore::open(&tmp_db, key, "dev-a").unwrap();
    assert!(reopened2.get_reminder("med-levo").unwrap().is_some());
    let _ = std::fs::remove_file(&tmp_db);
}

#[test]
fn ffi_exports_cover_spacing_batch_notifications_and_plans() {
    let utc = TimeZone::UTC;
    let t8 = at_tz(2026, 10, 12, 8, 0, &utc);
    let r1 = make_reminder(
        "m1",
        "self",
        ReminderKind::Medication,
        "Thyroid",
        ScheduleTimes::Daily {
            times: vec!["08:00".into()],
        },
        TimezonePolicy::FollowLocalClock,
    );
    let r2 = make_reminder(
        "m2",
        "self",
        ReminderKind::Medication,
        "Calcium",
        ScheduleTimes::Daily {
            times: vec!["08:00".into()],
        },
        TimezonePolicy::FollowLocalClock,
    );
    let rule = spacing_rule("sr-ffi", "self", "m1", "m2", 240, true);
    let rows = vec![
        TimelineRow {
            reminder_id: "m1".into(),
            instance_id: None,
            profile_id: "self".into(),
            name: "Thyroid".into(),
            dosage: Some("10mg".into()),
            kind: ReminderKind::Medication,
            scheduled_time: t8,
            status: InstanceStatus::Pending,
            snoozed_until: None,
            is_next: false,
            completed_at: None,
            dose_units: Some(1.0),
        },
        TimelineRow {
            reminder_id: "m2".into(),
            instance_id: None,
            profile_id: "self".into(),
            name: "Calcium".into(),
            dosage: Some("10mg".into()),
            kind: ReminderKind::Medication,
            scheduled_time: t8,
            status: InstanceStatus::Pending,
            snoozed_until: None,
            is_next: false,
            completed_at: None,
            dose_units: Some(1.0),
        },
    ];

    assert!(ffi::batch_slots_with_spacing(rows, vec![rule.clone()]).is_empty());
    assert_eq!(
        ffi::batch_group_for_reminder("self".into(), "m2".into(), vec![rule.clone()]),
        Some("g1".into())
    );
    assert_eq!(
        ffi::batch_notification_id_for_group("self".into(), t8, Some("g1".into())),
        format!("batch-{t8}-g1")
    );

    let insts = vec![completed_inst("m1", t8, t8)];
    let st = ffi::spacing_status(
        "m2".into(),
        "self".into(),
        vec![rule.clone()],
        insts.clone(),
        t8 + 60_000,
    );
    assert!(ffi::spacing_is_waiting(st, t8 + 60_000));
    assert_eq!(
        ffi::spacing_statuses_for_profile(
            vec![r1.clone(), r2.clone()],
            "self".into(),
            vec![rule.clone()],
            insts,
            t8 + 60_000,
        )
        .len(),
        1
    );

    let specs = ffi::desired_notifications_with_spacing(
        vec![r1.clone(), r2.clone()],
        vec![],
        vec![rule.clone()],
        t8 - 3_600_000,
        "UTC".into(),
        Vec::<FfiOccurrenceKey>::new(),
        HashMap::new(),
    )
    .unwrap();
    let m1_bg = specs.iter().find(|s| s.reminder_id == "m1").unwrap().batch_group.clone();
    let m2_bg = specs.iter().find(|s| s.reminder_id == "m2").unwrap().batch_group.clone();
    assert_ne!(m1_bg, m2_bg);

    let snooze = ffi::snooze_spec_with_spacing(
        r2.clone(),
        vec![],
        vec![rule.clone()],
        t8,
        t8 + 600_000,
        t8,
    );
    assert_eq!(snooze.batch_group, m2_bg);

    let away = ffi::due_while_away_with_spacing(
        vec![r1, r2],
        vec![rule],
        t8 + 60_000,
        vec![],
        "UTC".into(),
    )
    .unwrap();
    assert_eq!(away.len(), 2);
    assert_ne!(away[0].batch_group, away[1].batch_group);

    assert_eq!(
        ffi::plan_proposal_refusal_wire(PlanProposalRefusal::ProfileMismatch),
        "profileMismatch"
    );
    assert_eq!(
        ffi::plan_proposal_refusal_wire(PlanProposalRefusal::Move {
            reason: MoveRefusal::NotATask
        }),
        "notATask"
    );
}

#[test]
fn plan_shift_t0_rejection_schedule_variants_and_refusal_edge_cases() {
    let utc = TimeZone::UTC;
    let now = at_tz(2026, 11, 1, 8, 0, &utc);
    let t0 = at_tz(2026, 11, 10, 9, 0, &utc);
    let shifted_t0 = at_tz(2026, 11, 17, 10, 0, &utc);

    let key = MasterKey::generate();
    let store = EventStore::open_in_memory(key, "dev-shift").unwrap();

    let cycle_med = make_reminder(
        "med-cycle",
        "self",
        ReminderKind::Medication,
        "CyclePill",
        ScheduleTimes::Cycle {
            anchor_date: "2026-11-01".into(),
            active_days: 21,
            off_days: 7,
            times: vec!["08:00".into()],
            dose_units: Some(1.0),
        },
        TimezonePolicy::FollowLocalClock,
    );
    let interval_med = make_reminder(
        "med-int",
        "self",
        ReminderKind::Medication,
        "IntervalPill",
        ScheduleTimes::Interval {
            hours: 6,
            start_at: now,
        },
        TimezonePolicy::FollowLocalClock,
    );
    let daily_task = make_reminder(
        "task-daily",
        "self",
        ReminderKind::Task,
        "Daily check",
        ScheduleTimes::Daily {
            times: vec!["07:00".into()],
        },
        TimezonePolicy::FollowLocalClock,
    );
    let once_past_med = make_reminder(
        "med-past",
        "self",
        ReminderKind::Medication,
        "PastPrep",
        ScheduleTimes::Once { at: t0 },
        TimezonePolicy::FollowLocalClock,
    );
    let answered_task = make_reminder(
        "task-answered",
        "self",
        ReminderKind::Task,
        "Answered task",
        ScheduleTimes::Daily {
            times: vec!["09:00".into()],
        },
        TimezonePolicy::FollowLocalClock,
    );

    for (idx, rem) in [
        &cycle_med,
        &interval_med,
        &daily_task,
        &once_past_med,
        &answered_task,
    ]
    .iter()
    .enumerate()
    {
        store
            .append_local(
                DomainEvent::ReminderCreated {
                    reminder_id: rem.id.clone(),
                    user_id: rem.user_id.clone(),
                    profile_id: rem.profile_id.clone(),
                    kind: rem.kind,
                    name: rem.name.clone(),
                    rxcui: None,
                    dosage: rem.dosage.clone(),
                    instructions: rem.instructions.clone(),
                    schedule: rem.schedule.clone(),
                    timezone_policy: rem.timezone_policy.clone(),
                    priority: rem.priority,
                    tags: vec![],
                    pills_remaining: rem.pills_remaining,
                    pills_per_dose: rem.pills_per_dose,
                    refill_reminder_days: rem.refill_reminder_days,
                    caregiver_ids: vec![],
                    active: true,
                    pauses: vec![],
                    overrides: vec![],
                    notice_rules: vec![],
                    created_at: now,
                    updated_at: now,
                },
                now + idx as i64,
            )
            .unwrap();
    }

    let plan = Plan {
        id: "plan-shift".into(),
        user_id: "u1".into(),
        profile_id: "self".into(),
        name: "Recovery".into(),
        anchor_at: t0,
        anchor_date: Some("2026-11-10".into()),
        steps: vec![
            PlanStep {
                id: "st-cycle".into(),
                reminder_id: "med-cycle".into(),
                offset: PlanStepOffset::CivilDayTime {
                    offset_days: 0,
                    time: "08:00".into(),
                },
                action: PlanStepAction::UpdateSchedule,
                label: None,
            },
            PlanStep {
                id: "st-int".into(),
                reminder_id: "med-int".into(),
                offset: PlanStepOffset::MinutesFromAnchor { offset_minutes: 60 },
                action: PlanStepAction::UpdateSchedule,
                label: None,
            },
            PlanStep {
                id: "st-daily".into(),
                reminder_id: "task-daily".into(),
                offset: PlanStepOffset::CivilDayTime {
                    offset_days: 0,
                    time: "11:30".into(),
                },
                action: PlanStepAction::UpdateSchedule,
                label: None,
            },
            PlanStep {
                id: "st-past".into(),
                reminder_id: "med-past".into(),
                offset: PlanStepOffset::CivilDayTime {
                    offset_days: -20,
                    time: "08:00".into(),
                },
                action: PlanStepAction::UpdateSchedule,
                label: None,
            },
            PlanStep {
                id: "st-answered".into(),
                reminder_id: "task-answered".into(),
                offset: PlanStepOffset::CivilDayTime {
                    offset_days: 0,
                    time: "16:00".into(),
                },
                action: PlanStepAction::OverrideOccurrence,
                label: None,
            },
        ],
        active: true,
        created_at: now + 10,
        updated_at: now + 10,
    };
    store.upsert_plan(&plan, now + 10).unwrap();

    // Mark task-answered's 2026-11-10 09:00 occurrence as Completed
    let answered_inst = ReminderInstance {
        id: instance_id_for("task-answered", t0),
        reminder_id: "task-answered".into(),
        user_id: "u1".into(),
        reminder_kind: ReminderKind::Task,
        scheduled_time: t0,
        status: InstanceStatus::Completed,
        completed_at: Some(now),
        snoozed_until: None,
        snooze_count: 0,
        notes: None,
        units_consumed: None,
        created_at: t0,
        updated_at: now,
    };

    let rems = store.list_reminders("u1", None, true).unwrap();
    let props = plan_proposals(&plan, &rems, std::slice::from_ref(&answered_inst), now + 11, &utc);
    assert_eq!(props.len(), 5);
    assert!(props[0].applies());
    assert!(props[1].applies());
    assert!(props[2].applies());
    assert_eq!(props[3].refusal, Some(PlanProposalRefusal::InThePast));
    assert_eq!(
        props[4].refusal,
        Some(PlanProposalRefusal::Move {
            reason: MoveRefusal::AlreadyAnswered
        })
    );

    // Rejecting proposals (simply not calling apply_plan_proposals) leaves all Reminders unchanged!
    assert_eq!(
        store.get_reminder("med-cycle").unwrap().unwrap().schedule,
        cycle_med.schedule
    );

    // Shift T0 to 2026-11-17 10:00 and persist updated Plan -> Reminders STILL untouched!
    let shifted_plan = Plan {
        anchor_at: shifted_t0,
        anchor_date: Some("2026-11-17".into()),
        updated_at: now + 20,
        steps: plan.steps[..3].to_vec(),
        ..plan
    };
    store.upsert_plan(&shifted_plan, now + 20).unwrap();
    assert_eq!(
        store.get_reminder("med-cycle").unwrap().unwrap().schedule,
        cycle_med.schedule
    );

    // Re-propose against shifted T0 and explicitly approve!
    let shifted_props = plan_proposals(&shifted_plan, &rems, &[], now + 21, &utc);
    assert!(shifted_props.iter().all(PlanProposal::applies));
    store
        .apply_plan_proposals(&shifted_props, now + 22, now + 22)
        .unwrap();

    assert_eq!(
        store.get_reminder("med-cycle").unwrap().unwrap().schedule,
        ScheduleTimes::Cycle {
            anchor_date: "2026-11-17".into(),
            active_days: 21,
            off_days: 7,
            times: vec!["08:00".into()],
            dose_units: Some(1.0),
        }
    );
    assert_eq!(
        store.get_reminder("med-int").unwrap().unwrap().schedule,
        ScheduleTimes::Interval {
            hours: 6,
            start_at: shifted_t0 + 60 * 60_000,
        }
    );
    assert_eq!(
        store.get_reminder("task-daily").unwrap().unwrap().schedule,
        ScheduleTimes::Daily {
            times: vec!["11:30".into()],
        }
    );

    // InvalidOffset refusal for bad CivilDayTime time string in pure plan_proposals
    let bad_offset_plan = Plan {
        id: "plan-bad-off".into(),
        user_id: "u1".into(),
        profile_id: "self".into(),
        name: "Bad".into(),
        anchor_at: shifted_t0,
        anchor_date: Some("2026-11-17".into()),
        steps: vec![PlanStep {
            id: "s-bad".into(),
            reminder_id: "task-daily".into(),
            offset: PlanStepOffset::CivilDayTime {
                offset_days: 0,
                time: "25:99".into(),
            },
            action: PlanStepAction::UpdateSchedule,
            label: None,
        }],
        active: true,
        created_at: now,
        updated_at: now,
    };
    let bad_props = plan_proposals(&bad_offset_plan, &rems, &[], now + 23, &utc);
    assert_eq!(bad_props[0].refusal, Some(PlanProposalRefusal::InvalidOffset));
    assert!(matches!(
        store.upsert_plan(&bad_offset_plan, now + 24),
        Err(EventError::InvalidArgument(_))
    ));
}

#[test]
fn plan_regression_extreme_offsets_orphaned_overrides_trimming_and_malformed_schedules() {
    let ny = tz("America/New_York");
    let tokyo = tz("Asia/Tokyo");
    let now = at_tz(2026, 11, 1, 8, 0, &ny);
    let t0 = at_tz(2026, 11, 10, 9, 0, &ny);

    // 1. Extreme offset_days (|offset_days| > 7_304_484) & Date::MAX/MIN with non-zero TZ must NOT panic
    let simple_task = make_reminder(
        "t-ext",
        "self",
        ReminderKind::Task,
        "Extreme test",
        ScheduleTimes::Once { at: t0 },
        TimezonePolicy::FixedZone {
            zone_id: "America/New_York".into(),
        },
    );
    let extreme_plan = Plan {
        id: "p-ext".into(),
        user_id: "u1".into(),
        profile_id: "self".into(),
        name: "Extreme".into(),
        anchor_at: t0,
        anchor_date: Some("9999-12-31".into()),
        steps: vec![
            PlanStep {
                id: "s-huge-pos".into(),
                reminder_id: "t-ext".into(),
                offset: PlanStepOffset::CivilDayTime {
                    offset_days: i32::MAX,
                    time: "09:00".into(),
                },
                action: PlanStepAction::UpdateSchedule,
                label: None,
            },
            PlanStep {
                id: "s-huge-neg".into(),
                reminder_id: "t-ext".into(),
                offset: PlanStepOffset::CivilDayTime {
                    offset_days: i32::MIN,
                    time: "09:00".into(),
                },
                action: PlanStepAction::UpdateSchedule,
                label: None,
            },
            PlanStep {
                id: "s-max-date-ny".into(),
                reminder_id: "t-ext".into(),
                offset: PlanStepOffset::CivilDayTime {
                    offset_days: 0,
                    time: "23:59".into(),
                },
                action: PlanStepAction::UpdateSchedule,
                label: None,
            },
        ],
        active: true,
        created_at: now,
        updated_at: now,
    };
    let ext_props = plan_proposals(&extreme_plan, std::slice::from_ref(&simple_task), &[], now, &tokyo);
    assert_eq!(ext_props.len(), 3);
    assert!(ext_props.iter().all(|p| p.refusal == Some(PlanProposalRefusal::InvalidOffset)));

    // 2. Orphaned overrides (whose `from` is NOT produced by the schedule) are inert (ADR 0013)
    // Task is Weekly Tuesday 09:00 NY; 2026-11-10 is Tuesday.
    // Orphan A: from = 2026-11-09 07:00 (Monday, NOT a scheduled moment!), to = 2026-11-10 15:00 (proposed_at)
    // Orphan B: from = 2026-11-09 06:00 (Monday, NOT a scheduled moment!), to = 2026-11-10 09:00 (chosen_moment)
    let mut task_with_orphans = make_reminder(
        "t-orphan",
        "self",
        ReminderKind::Task,
        "Weekly task",
        ScheduleTimes::Weekly {
            days_of_week: vec![2],
            times: vec!["09:00".into()],
        },
        TimezonePolicy::FixedZone {
            zone_id: "America/New_York".into(),
        },
    );
    task_with_orphans.overrides = vec![
        OccurrenceOverride {
            from: at_tz(2026, 11, 9, 7, 0, &ny),
            to: at_tz(2026, 11, 10, 15, 0, &ny),
            notice_id: None,
        },
        OccurrenceOverride {
            from: at_tz(2026, 11, 9, 6, 0, &ny),
            to: at_tz(2026, 11, 10, 9, 0, &ny),
            notice_id: None,
        },
    ];
    let orphan_plan = Plan {
        id: "p-orphan".into(),
        user_id: "u1".into(),
        profile_id: "self".into(),
        name: "Orphan check".into(),
        anchor_at: t0,
        anchor_date: Some("2026-11-10".into()),
        steps: vec![PlanStep {
            id: "s-ov".into(),
            reminder_id: "t-orphan".into(),
            offset: PlanStepOffset::CivilDayTime {
                offset_days: 0,
                time: "15:00".into(),
            },
            action: PlanStepAction::OverrideOccurrence,
            label: None,
        }],
        active: true,
        created_at: now,
        updated_at: now,
    };
    let orphan_props =
        plan_proposals(&orphan_plan, std::slice::from_ref(&task_with_orphans), &[], now, &ny);
    assert!(orphan_props[0].applies());
    // Must propose from the genuine Tue 09:00 moment (neither NoChange nor dead Mon 06:00!)
    assert_eq!(
        orphan_props[0].change,
        Some(PlanProposedChange::AddOverride {
            occurrence_override: OccurrenceOverride {
                from: at_tz(2026, 11, 10, 9, 0, &ny),
                to: at_tz(2026, 11, 10, 15, 0, &ny),
                notice_id: None,
            },
        })
    );

    // 3a. Trimmed step ids / reminder_ids / labels across plan_proposals, upsert_plan, apply_plan_proposals
    let key = MasterKey::generate();
    let store = EventStore::open_in_memory(key, "dev-trim").unwrap();
    let target_med = make_reminder(
        "med-trim",
        "self",
        ReminderKind::Medication,
        "Trimmed Med",
        ScheduleTimes::Once {
            at: at_tz(2026, 11, 5, 8, 0, &ny),
        },
        TimezonePolicy::FixedZone {
            zone_id: "America/New_York".into(),
        },
    );
    store
        .append_local(
            DomainEvent::ReminderCreated {
                reminder_id: target_med.id.clone(),
                user_id: target_med.user_id.clone(),
                profile_id: target_med.profile_id.clone(),
                kind: target_med.kind,
                name: target_med.name.clone(),
                rxcui: None,
                dosage: target_med.dosage.clone(),
                instructions: None,
                schedule: target_med.schedule.clone(),
                timezone_policy: target_med.timezone_policy.clone(),
                priority: target_med.priority,
                tags: vec![],
                pills_remaining: target_med.pills_remaining,
                pills_per_dose: target_med.pills_per_dose,
                refill_reminder_days: target_med.refill_reminder_days,
                caregiver_ids: vec![],
                active: true,
                pauses: vec![],
                overrides: vec![],
                notice_rules: vec![],
                created_at: now,
                updated_at: now,
            },
            now,
        )
        .unwrap();

    let untrimmed_plan = Plan {
        id: "  p-trim  ".into(),
        user_id: "u1".into(),
        profile_id: " self ".into(),
        name: "  Trim Plan  ".into(),
        anchor_at: t0,
        anchor_date: Some(" 2026-11-10 ".into()),
        steps: vec![PlanStep {
            id: "  st-1  ".into(),
            reminder_id: "  med-trim  ".into(),
            offset: PlanStepOffset::CivilDayTime {
                offset_days: -1,
                time: " 18:00 ".into(),
            },
            action: PlanStepAction::UpdateSchedule,
            label: Some("  Prep  ".into()),
        }],
        active: true,
        created_at: now + 1,
        updated_at: now + 1,
    };
    // Pure plan_proposals directly on untrimmed Plan emits trimmed reminder_id and applies cleanly!
    let rems = store.list_reminders("u1", None, true).unwrap();
    let trim_props = plan_proposals(&untrimmed_plan, &rems, &[], now + 2, &ny);
    assert!(trim_props[0].applies());
    assert_eq!(trim_props[0].reminder_id, "med-trim");
    assert_eq!(trim_props[0].step_id, "st-1");
    assert_eq!(trim_props[0].label, Some("Prep".into()));
    store
        .apply_plan_proposals(&trim_props, now + 3, now + 3)
        .unwrap();
    assert_eq!(
        store.get_reminder("med-trim").unwrap().unwrap().schedule,
        ScheduleTimes::Once {
            at: at_tz(2026, 11, 9, 18, 0, &ny),
        }
    );

    // upsert_plan persists normalized/trimmed PlanStep fields
    store.upsert_plan(&untrimmed_plan, now + 4).unwrap();
    let stored_plan = store.get_plan("p-trim").unwrap().unwrap();
    assert_eq!(stored_plan.steps[0].id, "st-1");
    assert_eq!(stored_plan.steps[0].reminder_id, "med-trim");
    assert_eq!(stored_plan.steps[0].label, Some("Prep".into()));
    assert_eq!(
        stored_plan.steps[0].offset,
        PlanStepOffset::CivilDayTime {
            offset_days: -1,
            time: "18:00".into(),
        }
    );

    // 3b. Malformed Cycle / Phased schedules are rejected in plan_proposals with UnsupportedSchedule
    let bad_cycle = make_reminder(
        "med-bad-cycle",
        "self",
        ReminderKind::Medication,
        "BadCycle",
        ScheduleTimes::Cycle {
            anchor_date: "2026-11-01".into(),
            active_days: 0,
            off_days: 7,
            times: vec!["08:00".into()],
            dose_units: None,
        },
        TimezonePolicy::FollowLocalClock,
    );
    let bad_phased = make_reminder(
        "med-bad-phased",
        "self",
        ReminderKind::Medication,
        "BadPhased",
        ScheduleTimes::Phased {
            anchor_date: "2026-11-01".into(),
            phases: vec![],
        },
        TimezonePolicy::FollowLocalClock,
    );
    let malformed_plan = Plan {
        id: "p-mal".into(),
        user_id: "u1".into(),
        profile_id: "self".into(),
        name: "Malformed".into(),
        anchor_at: t0,
        anchor_date: Some("2026-11-10".into()),
        steps: vec![
            PlanStep {
                id: "s-bc".into(),
                reminder_id: "med-bad-cycle".into(),
                offset: PlanStepOffset::CivilDayTime {
                    offset_days: 0,
                    time: "08:00".into(),
                },
                action: PlanStepAction::UpdateSchedule,
                label: None,
            },
            PlanStep {
                id: "s-bp".into(),
                reminder_id: "med-bad-phased".into(),
                offset: PlanStepOffset::CivilDayTime {
                    offset_days: 0,
                    time: "08:00".into(),
                },
                action: PlanStepAction::UpdateSchedule,
                label: None,
            },
        ],
        active: true,
        created_at: now,
        updated_at: now,
    };
    let mal_props = plan_proposals(&malformed_plan, &[bad_cycle, bad_phased], &[], now, &ny);
    assert_eq!(
        mal_props[0].refusal,
        Some(PlanProposalRefusal::UnsupportedSchedule)
    );
    assert!(!mal_props[0].applies());
    assert_eq!(
        mal_props[1].refusal,
        Some(PlanProposalRefusal::UnsupportedSchedule)
    );
    assert!(!mal_props[1].applies());
}

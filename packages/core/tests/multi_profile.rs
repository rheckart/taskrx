use std::collections::{HashMap, HashSet};

use jiff::tz::TimeZone;
use taskrx_core::adherence::{compute_adherence, compute_adherence_for_profile};
use taskrx_core::batch::{
    BatchSlot, BatchText, batch_notification_id, batch_notification_id_for_profile, batch_slots,
    batch_text_for_profile,
};
use taskrx_core::domain::{
    DEFAULT_PROFILE_ID, DEFAULT_PROFILE_NAME, InstanceStatus, Priority, Profile, Reminder,
    ReminderInstance, ReminderKind, ScheduleTimes, default_profile_id, instance_id_for,
    normalize_profile_id,
};
use taskrx_core::ffi::{self, FfiBatchSlot, FfiIdGenerator, FfiOccurrenceKey};
use taskrx_core::notifications::{
    desired_notifications, desired_notifications_for_profiles, format_profile_title, snooze_spec,
    snooze_spec_for_profiles,
};
use taskrx_core::refill::{
    PlanRefillOptions, ReconcileRefillsInput, RefillDecision, plan_refill, project_supply_needed,
    reconcile_refills,
};
use taskrx_core::schedule::{next_occurrences, select_medication_horizon, select_task_horizon};
use taskrx_core::timeline::{
    DEFAULT_MAX_OCCURRENCES_PER_REMINDER, ProjectTimelineInput, TimelineRow, TimelineWindow,
    project_timeline,
};

fn utc() -> TimeZone {
    TimeZone::UTC
}

fn at_utc(day: i8, hour: i8, minute: i8) -> i64 {
    jiff::civil::date(2026, 9, day)
        .at(hour, minute, 0, 0)
        .to_zoned(utc())
        .unwrap()
        .timestamp()
        .as_millisecond()
}

fn profile(id: &str, name: &str, active: bool) -> Profile {
    Profile {
        id: id.into(),
        user_id: "u1".into(),
        name: name.into(),
        active,
        created_at: 1_000,
        updated_at: 1_000,
    }
}

fn med_for(
    id: &str,
    profile_id: &str,
    name: &str,
    times: &[&str],
    pills_remaining: Option<f64>,
) -> Reminder {
    Reminder {
        id: id.into(),
        user_id: "u1".into(),
        profile_id: profile_id.into(),
        kind: ReminderKind::Medication,
        name: name.into(),
        dosage: Some("10mg".into()),
        instructions: None,
        schedule: ScheduleTimes::Daily {
            times: times.iter().map(|s| (*s).into()).collect(),
        },
        timezone_policy: taskrx_core::domain::TimezonePolicy::FollowLocalClock,
        priority: Priority::Normal,
        tags: vec![],
        pills_remaining,
        pills_per_dose: Some(1.0),
        refill_reminder_days: Some(7),
        caregiver_ids: vec![],
        active: true,
        created_at: 0,
        updated_at: 0,
        pauses: vec![],
        overrides: vec![],
        notice_rules: vec![],
    }
}

fn task_for(id: &str, profile_id: &str, name: &str, time: &str) -> Reminder {
    Reminder {
        id: id.into(),
        user_id: "u1".into(),
        profile_id: profile_id.into(),
        kind: ReminderKind::Task,
        name: name.into(),
        dosage: None,
        instructions: None,
        schedule: ScheduleTimes::Daily {
            times: vec![time.into()],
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
    }
}

struct SeqMinter(std::sync::atomic::AtomicUsize);
impl FfiIdGenerator for SeqMinter {
    fn next_id(&self) -> String {
        let n = self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        format!("ffi-minted-{n}")
    }
}

#[test]
fn profile_defaults_and_zero_migration_serde() {
    assert_eq!(DEFAULT_PROFILE_ID, "self");
    assert_eq!(DEFAULT_PROFILE_NAME, "Me");
    assert_eq!(default_profile_id(), "self");
    assert_eq!(ffi::default_profile_id(), "self");
    assert_eq!(normalize_profile_id(None), "self");
    assert_eq!(normalize_profile_id(Some("")), "self");
    assert_eq!(normalize_profile_id(Some("   \n\t ")), "self");
    assert_eq!(normalize_profile_id(Some("  mom  ")), "mom");

    // Reminder JSON without `profileId` deserializes cleanly to `"self"`
    let legacy_rem_json = r#"{
        "id": "r1",
        "userId": "u1",
        "kind": "medication",
        "name": "Metformin",
        "schedule": { "type": "daily", "times": ["08:00"] },
        "priority": "normal",
        "active": true,
        "createdAt": 1000,
        "updatedAt": 1000
    }"#;
    let r: Reminder = serde_json::from_str(legacy_rem_json).unwrap();
    assert_eq!(r.profile_id, "self");
}

#[test]
fn batch_slots_isolate_by_profile_id_and_scheduled_time() {
    let tz = utc();
    let t8 = at_utc(10, 8, 0);
    let t9 = at_utc(10, 9, 0);

    // Self has 2 doses at 08:00; Mom has 2 doses at 08:00; Leo has 1 dose at 08:00; Mom has 2 at 09:00
    let reminders = vec![
        med_for("s1", "self", "SelfA", &["08:00"], None),
        med_for("m1", "mom", "MomA", &["08:00", "09:00"], None),
        med_for("k1", "kid", "KidSingle", &["08:00"], None),
        med_for("s2", "self", "SelfB", &["08:00"], None),
        med_for("m2", "mom", "MomB", &["08:00", "09:00"], None),
    ];

    let rows: Vec<TimelineRow> = project_timeline(&ProjectTimelineInput {
        reminders: &reminders,
        instances: &[],
        window: TimelineWindow {
            start: at_utc(10, 0, 0),
            end: at_utc(10, 23, 59),
        },
        now: at_utc(10, 7, 0),
        zone: &tz,
        max_occurrences_per_reminder: DEFAULT_MAX_OCCURRENCES_PER_REMINDER,
    });
    assert!(rows.iter().all(|r| !r.profile_id.is_empty()));

    // First-seen order across rows (sorted by scheduled_time, reminder_id):
    // at 08:00: k1("kid"), m1("mom"), m2("mom"), s1("self"), s2("self")
    // "kid" has 1 dose -> excluded; "mom"@08:00 has 2; "self"@08:00 has 2; "mom"@09:00 has 2.
    let slots = batch_slots(&rows);
    assert_eq!(
        slots
            .iter()
            .map(|s| (s.profile_id.as_str(), s.scheduled_time, s.rows.len()))
            .collect::<Vec<_>>(),
        vec![("mom", t8, 2), ("self", t8, 2), ("mom", t9, 2)]
    );
    assert_eq!(
        slots[0]
            .rows
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>(),
        vec!["MomA", "MomB"]
    );
    assert_eq!(
        slots[1]
            .rows
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>(),
        vec!["SelfA", "SelfB"]
    );

    // Even when two profiles share the exact timestamp in custom row order, they never merge
    let custom_rows = vec![
        TimelineRow {
            reminder_id: "a".into(),
            instance_id: None,
            profile_id: "self".into(),
            name: "A".into(),
            dosage: None,
            kind: ReminderKind::Medication,
            scheduled_time: t8,
            status: InstanceStatus::Pending,
            snoozed_until: None,
            is_next: false,
            completed_at: None,
            dose_units: Some(1.0),
        },
        TimelineRow {
            reminder_id: "b".into(),
            instance_id: None,
            profile_id: "mom".into(),
            name: "B".into(),
            dosage: None,
            kind: ReminderKind::Medication,
            scheduled_time: t8,
            status: InstanceStatus::Pending,
            snoozed_until: None,
            is_next: false,
            completed_at: None,
            dose_units: Some(1.0),
        },
    ];
    assert!(batch_slots(&custom_rows).is_empty());

    // Batch notification IDs & text
    assert_eq!(batch_notification_id(t8), format!("batch-{t8}"));
    assert_eq!(batch_notification_id_for_profile("", t8), format!("batch-{t8}"));
    assert_eq!(
        batch_notification_id_for_profile("self", t8),
        format!("batch-{t8}")
    );
    assert_eq!(
        batch_notification_id_for_profile("mom", t8),
        format!("batch-mom-{t8}")
    );
    assert_eq!(
        batch_text_for_profile(&["Zinc".into(), "Aspirin".into()], None),
        BatchText {
            title: "2 doses due".into(),
            body: "Aspirin, Zinc".into(),
        }
    );
    assert_eq!(
        batch_text_for_profile(&["Zinc".into(), "Aspirin".into()], Some("Mom")),
        BatchText {
            title: "[Mom] 2 doses due".into(),
            body: "Aspirin, Zinc".into(),
        }
    );
    assert_eq!(
        batch_text_for_profile(&["Zinc".into(), "Aspirin".into()], Some("   ")),
        BatchText {
            title: "2 doses due".into(),
            body: "Aspirin, Zinc".into(),
        }
    );

    // FFI batch exports
    let ffi_slots: Vec<FfiBatchSlot> = ffi::batch_slots(rows);
    assert_eq!(
        ffi_slots,
        slots
            .into_iter()
            .map(|BatchSlot {
                     profile_id,
                     scheduled_time,
                     batch_group,
                     rows,
                 }| FfiBatchSlot {
                profile_id,
                scheduled_time,
                batch_group,
                rows,
            })
            .collect::<Vec<_>>()
    );
    assert_eq!(
        ffi::batch_notification_id_for_profile("mom".into(), t8),
        format!("batch-mom-{t8}")
    );
    assert_eq!(
        ffi::batch_text_for_profile(vec!["A".into(), "B".into()], Some("Leo".into())).title,
        "[Leo] 2 doses due"
    );
}

#[test]
fn refill_planner_reconcile_and_supply_need_isolate_same_medication_across_profiles() {
    let tz = utc();
    let now = at_utc(10, 8, 0);

    let self_ator = med_for("self-ator", "self", "Atorvastatin", &["09:00"], Some(3.0));
    let mom_ator = med_for("mom-ator", "mom", "Atorvastatin", &["09:00"], Some(2.0));
    let mom_ator_dup = med_for("mom-ator-2", "mom", "Atorvastatin", &["21:00"], Some(1.0));

    // plan_refill propagates profile_id onto raised refill task
    let RefillDecision::Needed { refill_reminder } = plan_refill(
        &mom_ator,
        &PlanRefillOptions {
            refill_reminder_id: "ref-mom".into(),
            now,
            zone: &tz,
        },
    ) else {
        panic!("expected Needed");
    };
    assert_eq!(refill_reminder.profile_id, "mom");
    assert_eq!(refill_reminder.name, "Refill Atorvastatin");

    // reconcile_refills raises independent "Refill Atorvastatin" for "self" and "mom",
    // while deduplicating mom's second "Atorvastatin" within "mom"
    let mut seq = 0;
    let first = reconcile_refills(ReconcileRefillsInput {
        medications: &[self_ator.clone(), mom_ator.clone(), mom_ator_dup],
        standing: &[],
        now,
        mint_id: || {
            seq += 1;
            format!("task-{seq}")
        },
        zone: &tz,
    });
    assert_eq!(
        first
            .raise
            .iter()
            .map(|r| (r.profile_id.as_str(), r.name.as_str()))
            .collect::<Vec<_>>(),
        vec![
            ("self", "Refill Atorvastatin"),
            ("mom", "Refill Atorvastatin"),
        ]
    );
    assert!(first.retire.is_empty());

    // Refill only "self"'s Atorvastatin -> retires ONLY "self"'s standing refill task!
    let self_topped = med_for("self-ator", "self", "Atorvastatin", &["09:00"], Some(30.0));
    let second = reconcile_refills(ReconcileRefillsInput {
        medications: &[self_topped, mom_ator.clone()],
        standing: &first.raise,
        now,
        mint_id: || {
            seq += 1;
            format!("task-{seq}")
        },
        zone: &tz,
    });
    assert!(second.raise.is_empty());
    assert_eq!(second.retire.len(), 1);
    assert_eq!(second.retire[0].profile_id, "self");
    assert_eq!(second.retire[0].id, first.raise[0].id);

    // project_supply_needed populates profile_id
    let needs = project_supply_needed(&[self_ator, mom_ator], at_utc(10, 9, 0), at_utc(12, 9, 0), &tz);
    assert_eq!(needs.len(), 2);
    assert_eq!(
        needs
            .iter()
            .map(|n| (n.reminder_id.as_str(), n.profile_id.as_str()))
            .collect::<Vec<_>>(),
        vec![("mom-ator", "mom"), ("self-ator", "self")]
    );

    // FFI reconcile_refills still works with multi-profile medications
    let ffi_rec = ffi::reconcile_refills(
        vec![
            med_for("s-a", "self", "Atorvastatin", &["09:00"], Some(2.0)),
            med_for("m-a", "mom", "Atorvastatin", &["09:00"], Some(2.0)),
        ],
        vec![],
        now,
        Box::new(SeqMinter(std::sync::atomic::AtomicUsize::new(0))),
        "UTC".into(),
    )
    .unwrap();
    assert_eq!(ffi_rec.raise.len(), 2);
}

#[test]
fn adherence_isolated_per_profile_via_parent_reminder() {
    let tz = utc();
    let from = at_utc(10, 0, 0);
    let to = at_utc(10, 23, 59);
    let t8 = at_utc(10, 8, 0);
    let t9 = at_utc(10, 9, 0);

    let self_med = med_for("m-self", "self", "SelfMed", &["08:00"], None);
    let mom_med = med_for("m-mom", "mom", "MomMed", &["09:00"], None);
    let self_task = task_for("t-self", "self", "SelfTask", "10:00");
    let reminders = vec![self_med, mom_med, self_task];

    let instances = vec![
        ReminderInstance {
            id: instance_id_for("m-self", t8),
            reminder_id: "m-self".into(),
            user_id: "u1".into(),
            reminder_kind: ReminderKind::Medication,
            scheduled_time: t8,
            status: InstanceStatus::Completed,
            completed_at: Some(t8 + 1_000),
            snoozed_until: None,
            snooze_count: 0,
            notes: None,
            units_consumed: None,
            created_at: t8,
            updated_at: t8 + 1_000,
        },
        ReminderInstance {
            id: instance_id_for("m-mom", t9),
            reminder_id: "m-mom".into(),
            user_id: "u1".into(),
            reminder_kind: ReminderKind::Medication,
            scheduled_time: t9,
            status: InstanceStatus::Missed,
            completed_at: None,
            snoozed_until: None,
            snooze_count: 0,
            notes: None,
            units_consumed: None,
            created_at: t9,
            updated_at: t9,
        },
        // Task on self should not affect medication adherence
        ReminderInstance {
            id: instance_id_for("t-self", at_utc(10, 10, 0)),
            reminder_id: "t-self".into(),
            user_id: "u1".into(),
            reminder_kind: ReminderKind::Task,
            scheduled_time: at_utc(10, 10, 0),
            status: InstanceStatus::Missed,
            completed_at: None,
            snoozed_until: None,
            snooze_count: 0,
            notes: None,
            units_consumed: None,
            created_at: t9,
            updated_at: t9,
        },
    ];

    // Global compute_adherence remains unchanged (50% across both profiles)
    let global = compute_adherence(&instances, from, to, &tz);
    assert_eq!(global.percent, 50.0);
    assert_eq!(global.total, 2);

    // Self adherence is 100% (1/1), completely unaffected by Mom's missed dose
    let self_stats = compute_adherence_for_profile(&reminders, &instances, "self", from, to, &tz);
    assert_eq!(self_stats.percent, 100.0);
    assert_eq!(self_stats.completed, 1);
    assert_eq!(self_stats.missed, 0);
    assert_eq!(self_stats.total, 1);

    // Mom adherence is 0% (0/1)
    let mom_stats =
        ffi::compute_adherence_for_profile(reminders, instances, "mom".into(), from, to, "UTC".into())
            .unwrap();
    assert_eq!(mom_stats.percent, 0.0);
    assert_eq!(mom_stats.completed, 0);
    assert_eq!(mom_stats.missed, 1);
    assert_eq!(mom_stats.total, 1);
}

#[test]
fn horizon_is_device_global_and_notifications_prefix_only_when_multiple_active_profiles() {
    let tz = utc();
    let now = at_utc(10, 7, 0);

    // Tie-break at 09:00 by (fire_at, profile_id, reminder_id):
    // reminder "z-kid" (profile "kid") comes BEFORE "a-self" (profile "self") because "kid" < "self"!
    let mut med_self = med_for("a-self", "self", "Atorvastatin", &["09:00"], None);
    med_self.dosage = Some("20mg".into());
    let med_kid = med_for("z-kid", "kid", "Amoxicillin", &["09:00"], None);
    let task_mom = task_for("t-mom", "mom", "Pick up Rx", "10:00");
    let mut prn_mom = Reminder {
        id: "prn-mom".into(),
        user_id: "u1".into(),
        profile_id: "mom".into(),
        kind: ReminderKind::Medication,
        name: "Ibuprofen".into(),
        dosage: Some("200mg".into()),
        instructions: None,
        schedule: ScheduleTimes::AsNeeded {
            min_gap_minutes: 240,
            max_per_24h: None,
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
    prn_mom.active = true;

    let reminders = vec![med_self.clone(), med_kid.clone(), task_mom.clone(), prn_mom];
    let takings = HashMap::from([("prn-mom".to_string(), vec![now - 60 * 60_000])]);

    // ScheduledOccurrence.profile_id and device-global Horizon tie-breaking
    let occs = next_occurrences(&med_kid, now, 1, &tz).unwrap();
    assert_eq!(occs[0].profile_id, "kid");

    let med_horizon = select_medication_horizon(&reminders, now, 2, &tz);
    assert_eq!(
        med_horizon
            .iter()
            .map(|o| (o.profile_id.as_str(), o.reminder_id.as_str()))
            .collect::<Vec<_>>(),
        vec![("kid", "z-kid"), ("self", "a-self")]
    );
    let task_horizon = select_task_horizon(&reminders, now, 1, &tz);
    assert_eq!(task_horizon[0].profile_id, "mom");

    // 1 active profile + 1 archived profile => NO prefix (active count == 1)
    let one_active = vec![profile("self", "Me", true), profile("kid", "Leo", false)];
    let specs_one = desired_notifications_for_profiles(
        &reminders,
        &one_active,
        now,
        &tz,
        &HashSet::new(),
        &takings,
    );
    assert_eq!(specs_one[0].title, "Amoxicillin");
    assert_eq!(specs_one[0].profile_id, "kid");
    assert_eq!(specs_one[1].title, "Atorvastatin");
    assert_eq!(specs_one[1].profile_id, "self");
    assert_eq!(
        snooze_spec_for_profiles(&med_self, &one_active, at_utc(10, 9, 0), now + 600_000, now).title,
        "Atorvastatin (20mg) (snoozed)"
    );

    // >1 active profiles => prefix titles with "[<ProfileName>] " across med, task, as-needed, snooze
    let multi_active = vec![
        profile("self", "Me", true),
        profile("kid", "Leo", true),
        profile("mom", "Mom", true),
    ];
    let specs_multi = ffi::desired_notifications_for_profiles(
        reminders.clone(),
        multi_active.clone(),
        now,
        "UTC".into(),
        Vec::<FfiOccurrenceKey>::new(),
        takings.clone(),
    )
    .unwrap();
    let by_id: HashMap<&str, &str> = specs_multi
        .iter()
        .map(|s| (s.reminder_id.as_str(), s.title.as_str()))
        .collect();
    assert_eq!(by_id["z-kid"], "[Leo] Amoxicillin");
    assert_eq!(by_id["a-self"], "[Me] Atorvastatin");
    assert_eq!(by_id["t-mom"], "[Mom] Pick up Rx");
    assert_eq!(by_id["prn-mom"], "[Mom] Ibuprofen");

    let snooze_multi = ffi::snooze_spec_for_profiles(
        med_self.clone(),
        multi_active,
        at_utc(10, 9, 0),
        now + 600_000,
        now,
    );
    assert_eq!(snooze_multi.title, "[Me] Atorvastatin (20mg) (snoozed)");
    assert_eq!(snooze_multi.profile_id, "self");

    // Original functions remain unprefixed for golden/single-profile parity
    let base_specs = desired_notifications(&reminders, now, &tz, &HashSet::new(), &takings);
    assert_eq!(base_specs[0].title, "Amoxicillin");
    assert_eq!(
        snooze_spec(&med_self, at_utc(10, 9, 0), now + 600_000, now).title,
        "Atorvastatin (20mg) (snoozed)"
    );
    assert_eq!(format_profile_title("Med", Some("Mom")), "[Mom] Med");
    assert_eq!(format_profile_title("Med", None), "Med");
    assert_eq!(format_profile_title("Med", Some("  ")), "Med");
}

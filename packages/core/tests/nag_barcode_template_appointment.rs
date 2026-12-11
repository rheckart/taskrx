use std::collections::{HashMap, HashSet};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, Nonce};
use jiff::tz::TimeZone;

use taskrx_core::barcode::{
    NdcBarcodeFormat, NdcErrorKind, NdcParseResult, format_ndc11, parse_ndc_barcode,
    validate_gs1_check_digit,
};
use taskrx_core::domain::{
    APPOINTMENT_TAG, DEFAULT_PROFILE_ID, InstanceStatus, Priority, Reminder, ReminderKind,
    ScheduleTimes, TimezonePolicy, is_appointment,
};
use taskrx_core::events::crypto::event_aad;
use taskrx_core::events::{
    DomainEvent, EVENT_KIND_E2EE_V1, EventStore, Hlc, MasterKey, ProjectionState, WireEvent,
    open_envelope, seal_notice_envelope,
};
use taskrx_core::notifications::{
    ArmedNotification, MAX_MEDICATION_TRIGGERS, NAG_ID_PREFIX, NagPolicy, NagSlot, ParsedNagId,
    Tier, belongs_to_reminder, default_nag_policy, desired_notifications, expand_horizon_nags,
    is_nag_for_occurrence, is_nag_notification_id, medication_notification_id, nag_notification_id,
    nag_plan, nag_plan_slots, nag_spec, parse_nag_notification_id, plan_reschedule,
    ready_notification_id, snooze_notification_id, task_notification_id, with_horizon_nags,
};
use taskrx_core::schedule::ScheduledOccurrence;
use taskrx_core::sweep::GRACE_PERIOD_MS;
use taskrx_core::template::{
    Template, template_from_reminder, template_to_draft, template_to_reminder_draft,
    validate_template,
};

const MIN: i64 = 60_000;
const HOUR: i64 = 3_600_000;

fn sample_occurrence(reminder_id: &str, fire_at: i64) -> ScheduledOccurrence {
    ScheduledOccurrence {
        occurrence_id: format!("{reminder_id}-{fire_at}"),
        reminder_id: reminder_id.to_string(),
        profile_id: DEFAULT_PROFILE_ID.to_string(),
        name: "Metformin".to_string(),
        dosage: Some("500mg".to_string()),
        fire_at,
        dose_units: Some(1.0),
    }
}

fn sample_reminder(id: &str, kind: ReminderKind, schedule: ScheduleTimes) -> Reminder {
    Reminder {
        id: id.to_string(),
        user_id: "u1".to_string(),
        profile_id: DEFAULT_PROFILE_ID.to_string(),
        kind,
        name: format!("Name {id}"),
        dosage: if kind == ReminderKind::Medication {
            Some("500mg".to_string())
        } else {
            None
        },
        instructions: Some("With food".to_string()),
        schedule,
        timezone_policy: TimezonePolicy::FollowLocalClock,
        priority: Priority::Normal,
        tags: Vec::new(),
        pills_remaining: if kind == ReminderKind::Medication {
            Some(30.0)
        } else {
            None
        },
        pills_per_dose: if kind == ReminderKind::Medication {
            Some(1.0)
        } else {
            None
        },
        refill_reminder_days: if kind == ReminderKind::Medication {
            Some(7)
        } else {
            None
        },
        caregiver_ids: Vec::new(),
        active: true,
        created_at: 1_000,
        updated_at: 1_000,
        pauses: Vec::new(),
        overrides: Vec::new(),
        notice_rules: Vec::new(),
    }
}

// =================================================================================================
// 1. Repeat-until-answered Nag
// =================================================================================================

#[test]
fn nag_plan_default_policy_and_boundaries() {
    let policy = default_nag_policy();
    assert_eq!(policy.offsets_minutes, vec![5, 15, 30]);
    assert_eq!(policy.max_nags, 3);
    assert_eq!(policy.grace_period_ms, GRACE_PERIOD_MS);

    let scheduled = 10 * HOUR;
    let occ = sample_occurrence("med-1", scheduled);

    // Before scheduled time, unanswered (`None` and `Pending`): all 3 nags planned.
    let expected = vec![scheduled + 5 * MIN, scheduled + 15 * MIN, scheduled + 30 * MIN];
    assert_eq!(nag_plan(&occ, None, Tier::Medication, scheduled - HOUR, &policy), expected);
    assert_eq!(
        nag_plan(
            &occ,
            Some(InstanceStatus::Pending),
            Tier::Medication,
            scheduled,
            &policy
        ),
        expected
    );

    // After nag 1 fires (now = scheduled + 5 min): only nags 2 & 3 remain, preserving indices 2 & 3!
    let slots = nag_plan_slots(&occ, None, Tier::Medication, scheduled + 5 * MIN, &policy);
    assert_eq!(
        slots,
        vec![
            NagSlot {
                index: 2,
                total: 3,
                fire_at: scheduled + 15 * MIN,
            },
            NagSlot {
                index: 3,
                total: 3,
                fire_at: scheduled + 30 * MIN,
            },
        ]
    );

    // After nag 3 fires: empty.
    assert!(nag_plan(&occ, None, Tier::Medication, scheduled + 30 * MIN, &policy).is_empty());

    // Strictly `< scheduled_time + grace_period_ms`: 120 min == 2h grace is excluded, 119 min kept.
    let boundary_policy = NagPolicy {
        offsets_minutes: vec![0, -5, 119, 120, 125, 119],
        max_nags: 3,
        grace_period_ms: GRACE_PERIOD_MS,
    };
    assert_eq!(
        nag_plan(&occ, None, Tier::Medication, scheduled, &boundary_policy),
        vec![scheduled + 119 * MIN]
    );

    // max_nags caps before `> now` filtering so passing nag 1 never unlocks a 4th offset.
    let capped_policy = NagPolicy {
        offsets_minutes: vec![45, 5, 15, 30, 60],
        max_nags: 3,
        grace_period_ms: GRACE_PERIOD_MS,
    };
    assert_eq!(
        nag_plan(&occ, None, Tier::Medication, scheduled + 10 * MIN, &capped_policy),
        vec![scheduled + 15 * MIN, scheduled + 30 * MIN]
    );

    // Zero / negative max_nags or grace disables nagging.
    let disabled = NagPolicy {
        offsets_minutes: vec![5, 15, 30],
        max_nags: 0,
        grace_period_ms: GRACE_PERIOD_MS,
    };
    assert!(nag_plan(&occ, None, Tier::Medication, scheduled, &disabled).is_empty());
}

#[test]
fn nag_plan_rejects_tasks_and_answered_or_snoozed_occurrences() {
    let policy = default_nag_policy();
    let occ = sample_occurrence("r1", 10 * HOUR);

    // Strictly Medication-tier ONLY.
    assert!(nag_plan(&occ, None, Tier::Task, 9 * HOUR, &policy).is_empty());
    assert!(
        nag_plan(
            &occ,
            Some(InstanceStatus::Pending),
            Tier::Task,
            9 * HOUR,
            &policy
        )
        .is_empty()
    );

    // Answered, missed, and snoozed occurrences produce zero nags.
    for status in [
        InstanceStatus::Completed,
        InstanceStatus::Skipped,
        InstanceStatus::Missed,
        InstanceStatus::Snoozed,
    ] {
        assert!(
            nag_plan(&occ, Some(status), Tier::Medication, 9 * HOUR, &policy).is_empty(),
            "expected empty nag plan for status {status:?}"
        );
    }
}

#[test]
fn nag_notification_id_is_disjoint_and_parses_uuid_reminder_ids() {
    let uuid = "550e8400-e29b-41d4-a716-446655440000";
    let t = 1_700_000_000_000i64;
    let id = nag_notification_id(uuid, t, 2);
    assert_eq!(id, format!("nag-{uuid}-{t}-2"));
    assert!(id.starts_with(NAG_ID_PREFIX));

    // Disjoint from dose, task, snooze, ready namespaces.
    assert_ne!(id, medication_notification_id(uuid, t));
    assert_ne!(id, task_notification_id(uuid, t));
    assert_ne!(id, snooze_notification_id(uuid, t, t + 5 * MIN));
    assert_ne!(id, ready_notification_id(uuid, t));
    assert!(!is_nag_notification_id(&medication_notification_id(uuid, t)));
    assert!(!is_nag_notification_id(&task_notification_id(uuid, t)));
    assert!(!is_nag_notification_id(&snooze_notification_id(uuid, t, t + 5 * MIN)));
    assert!(!is_nag_notification_id(&ready_notification_id(uuid, t)));

    // Round-trip parse and occurrence matcher.
    assert_eq!(
        parse_nag_notification_id(&id),
        Some(ParsedNagId {
            reminder_id: uuid.to_string(),
            scheduled_time: t,
            index: 2,
        })
    );
    assert!(is_nag_notification_id(&id));
    assert!(is_nag_for_occurrence(&id, uuid, t));
    assert!(!is_nag_for_occurrence(&id, uuid, t + 1));
    assert!(!is_nag_for_occurrence(&id, "other-id", t));
    assert!(!is_nag_for_occurrence(&id, "", t));

    // Malformed nag IDs rejected cleanly.
    assert_eq!(parse_nag_notification_id("nag-"), None);
    assert_eq!(parse_nag_notification_id("nag--1000-1"), None);
    assert_eq!(parse_nag_notification_id("nag-r1-abc-1"), None);
    assert_eq!(parse_nag_notification_id("nag-r1-1000-xyz"), None);

    // belongs_to_reminder recognizes nag IDs for that reminder and rejects other reminders.
    assert!(belongs_to_reminder(&id, uuid));
    assert!(!belongs_to_reminder(&id, "other-reminder"));
}

#[test]
fn horizon_nag_expansion_never_shrinks_64_dose_budget_and_cancels_on_answer() {
    let tz = TimeZone::UTC;
    let med = sample_reminder(
        "med-1",
        ReminderKind::Medication,
        ScheduleTimes::Daily {
            times: vec!["08:00".into(), "20:00".into()],
        },
    );
    let task = sample_reminder(
        "task-1",
        ReminderKind::Task,
        ScheduleTimes::Daily {
            times: vec!["09:00".into()],
        },
    );
    let prn = sample_reminder(
        "prn-1",
        ReminderKind::Medication,
        ScheduleTimes::AsNeeded {
            min_gap_minutes: 240,
            max_per_24h: None,
        },
    );

    let now = 0i64;
    let takings = HashMap::from([("prn-1".to_string(), vec![-HOUR])]);
    let base = desired_notifications(&[med, task, prn], now, &tz, &HashSet::new(), &takings);
    let base_med_count = base
        .iter()
        .filter(|s| s.tier == Tier::Medication && !s.as_needed)
        .count();
    assert_eq!(base_med_count, MAX_MEDICATION_TRIGGERS);

    let policy = default_nag_policy();
    let combined = with_horizon_nags(&base, &HashMap::new(), now, &policy);

    // All 64 scheduled medication doses are preserved untouched!
    let scheduled_med_after = combined
        .iter()
        .filter(|s| s.tier == Tier::Medication && !s.as_needed && !is_nag_notification_id(&s.id))
        .count();
    assert_eq!(scheduled_med_after, MAX_MEDICATION_TRIGGERS);

    // Exactly 3 nags per scheduled medication dose; zero nags for tasks or as-needed prompts.
    let nag_specs: Vec<_> = combined
        .iter()
        .filter(|s| is_nag_notification_id(&s.id))
        .collect();
    assert_eq!(nag_specs.len(), MAX_MEDICATION_TRIGGERS * 3);
    assert!(nag_specs.iter().all(|s| s.reminder_id == "med-1" && s.tier == Tier::Medication));

    // Verify nag_spec formatting & metadata preservation.
    let first_base = &base[0];
    let first_nag = nag_spec(first_base, first_base.scheduled_time + 5 * MIN, 1, 3);
    assert_eq!(first_nag.id, format!("nag-med-1-{}-1", first_base.scheduled_time));
    assert_eq!(first_nag.scheduled_time, first_base.scheduled_time);
    assert_eq!(first_nag.body, format!("Reminder 1 of 3: {}", first_base.body));

    // Answering the first occurrence drops all 3 of its nags so `plan_reschedule` cancels them.
    let first_time = first_base.scheduled_time;
    let armed: Vec<ArmedNotification> = combined
        .iter()
        .map(|s| ArmedNotification {
            id: s.id.clone(),
            tier: s.tier,
            degraded: false,
        })
        .collect();
    let statuses = HashMap::from([(("med-1".to_string(), first_time), InstanceStatus::Completed)]);
    let after_answer = with_horizon_nags(
        &base
            .iter()
            .filter(|s| !(s.reminder_id == "med-1" && s.scheduled_time == first_time))
            .cloned()
            .collect::<Vec<_>>(),
        &statuses,
        now,
        &policy,
    );
    let plan = plan_reschedule(&after_answer, &armed, true, &HashSet::new());
    assert!(plan.cancel.contains(&medication_notification_id("med-1", first_time)));
    assert!(plan.cancel.contains(&nag_notification_id("med-1", first_time, 1)));
    assert!(plan.cancel.contains(&nag_notification_id("med-1", first_time, 2)));
    assert!(plan.cancel.contains(&nag_notification_id("med-1", first_time, 3)));

    // Duplicate base specs are deduplicated cleanly in `expand_horizon_nags`.
    let dup = expand_horizon_nags(
        &[first_base.clone(), first_base.clone()],
        &HashMap::new(),
        now,
        &policy,
    );
    assert_eq!(dup.len(), 3);
}

// =================================================================================================
// 2. NDC Barcode Normalization
// =================================================================================================

#[test]
fn ndc_hyphenated_10_and_11_digit_layouts_normalize_unambiguously() {
    // 4-4-2 -> pad labeler
    let r442 = parse_ndc_barcode("0071-0155-23");
    match r442 {
        NdcParseResult::Valid { normalization } => {
            assert_eq!(normalization.format, NdcBarcodeFormat::Ndc10Hyphenated442);
            assert_eq!(normalization.canonical_ndc11.as_deref(), Some("00071015523"));
            assert_eq!(normalization.candidates_ndc11, vec!["00071015523"]);
            assert_eq!(normalization.formatted_candidates, vec!["00071-0155-23"]);
            assert_eq!(normalization.raw_ndc10.as_deref(), Some("0071015523"));
        }
        other => panic!("expected valid 4-4-2, got {other:?}"),
    }

    // 5-3-2 -> pad product
    let r532 = parse_ndc_barcode("NDC 12345-678-90");
    match r532 {
        NdcParseResult::Valid { normalization } => {
            assert_eq!(normalization.format, NdcBarcodeFormat::Ndc10Hyphenated532);
            assert_eq!(normalization.canonical_ndc11.as_deref(), Some("12345067890"));
            assert_eq!(normalization.formatted_candidates, vec!["12345-0678-90"]);
            assert_eq!(normalization.raw_ndc10.as_deref(), Some("1234567890"));
        }
        other => panic!("expected valid 5-3-2, got {other:?}"),
    }

    // 5-4-1 -> pad package
    let r541 = parse_ndc_barcode("ndc: 12345-6789-1");
    match r541 {
        NdcParseResult::Valid { normalization } => {
            assert_eq!(normalization.format, NdcBarcodeFormat::Ndc10Hyphenated541);
            assert_eq!(normalization.canonical_ndc11.as_deref(), Some("12345678901"));
            assert_eq!(normalization.formatted_candidates, vec!["12345-6789-01"]);
            assert_eq!(normalization.raw_ndc10.as_deref(), Some("1234567891"));
        }
        other => panic!("expected valid 5-4-1, got {other:?}"),
    }

    // 5-4-2 (11-digit hyphenated) and raw 11-digit
    let r11h = parse_ndc_barcode("00071-0155-23");
    match r11h {
        NdcParseResult::Valid { normalization } => {
            assert_eq!(normalization.format, NdcBarcodeFormat::Ndc11Hyphenated);
            assert_eq!(normalization.canonical_ndc11.as_deref(), Some("00071015523"));
            assert_eq!(normalization.raw_ndc10, None);
        }
        other => panic!("expected valid 11-digit hyphenated, got {other:?}"),
    }

    let r11raw = parse_ndc_barcode("00071015523");
    match r11raw {
        NdcParseResult::Valid { normalization } => {
            assert_eq!(normalization.format, NdcBarcodeFormat::Ndc11);
            assert_eq!(normalization.canonical_ndc11.as_deref(), Some("00071015523"));
            assert_eq!(normalization.formatted_candidates, vec!["00071-0155-23"]);
        }
        other => panic!("expected valid raw 11-digit, got {other:?}"),
    }

    assert_eq!(format_ndc11("00071015523").as_deref(), Some("00071-0155-23"));
    assert_eq!(format_ndc11("0071015523"), None);
    assert_eq!(format_ndc11("0007101552a"), None);
}

#[test]
fn ndc_upca_ean13_gtin14_and_gs1_datamatrix_with_check_digits() {
    // 10-digit inner NDC "0071015523":
    //   UPC-A  = 300710155237 (valid Mod-10 check digit 7)
    //   EAN-13 = 0300710155237
    //   GTIN14 = 00300710155237 (indicator 0) or 10300710155234 (indicator 1: sum 53+3=56 -> check 4)
    let expected_candidates = vec![
        "00071015523".to_string(), // 4-4-2
        "00710015523".to_string(), // 5-3-2
        "00710155203".to_string(), // 5-4-1
    ];

    assert!(validate_gs1_check_digit("300710155237"));
    assert!(!validate_gs1_check_digit("300710155238"));
    assert!(validate_gs1_check_digit("0300710155237"));
    assert!(validate_gs1_check_digit("00300710155237"));
    assert!(validate_gs1_check_digit("10300710155234"));
    assert!(!validate_gs1_check_digit("12345"));

    for (raw, expected_fmt) in [
        ("0071015523", NdcBarcodeFormat::Ndc10Raw),
        ("300710155237", NdcBarcodeFormat::UpcA),
        ("0300710155237", NdcBarcodeFormat::Ean13),
        ("00300710155237", NdcBarcodeFormat::Gtin14),
        ("10300710155234", NdcBarcodeFormat::Gtin14),
        ("01003007101552371726123110LOT99", NdcBarcodeFormat::Gs1DataMatrix),
        ("]d201003007101552371726123110LOT99", NdcBarcodeFormat::Gs1DataMatrix),
        ("\u{001D}0100300710155237\u{001D}21SER123", NdcBarcodeFormat::Gs1DataMatrix),
        ("(01)00300710155237(17)261231(10)LOT99", NdcBarcodeFormat::Gs1DataMatrix),
        ("17261231\u{001D}0110300710155234", NdcBarcodeFormat::Gs1DataMatrix),
    ] {
        match parse_ndc_barcode(raw) {
            NdcParseResult::Valid { normalization } => {
                assert_eq!(normalization.format, expected_fmt, "raw={raw}");
                assert_eq!(normalization.canonical_ndc11, None, "ambiguous raw={raw}");
                assert_eq!(normalization.candidates_ndc11, expected_candidates, "raw={raw}");
                assert_eq!(normalization.raw_ndc10.as_deref(), Some("0071015523"));
            }
            other => panic!("expected valid for {raw}, got {other:?}"),
        }
    }

    // Check-digit failures rejected cleanly.
    for bad_cd in [
        "300710155238",
        "0300710155238",
        "00300710155238",
        "010030071015523817261231",
        "(01)00300710155238",
    ] {
        assert!(
            matches!(
                parse_ndc_barcode(bad_cd),
                NdcParseResult::Invalid {
                    kind: NdcErrorKind::InvalidCheckDigit,
                    ..
                }
            ),
            "expected InvalidCheckDigit for {bad_cd}"
        );
    }

    // Valid check digit, but non-US-NDC prefix rejected cleanly.
    for non_us in [
        "012345678905",          // UPC-A prefix 0
        "4006381333931",         // EAN-13 prefix 40
        "04006381333931",        // GTIN-14 prefix 40
        "(01)04006381333931",    // GS1 DataMatrix prefix 40
    ] {
        assert!(validate_gs1_check_digit(non_us.trim_start_matches("(01)")));
        assert!(
            matches!(
                parse_ndc_barcode(non_us),
                NdcParseResult::Invalid {
                    kind: NdcErrorKind::NotUsNdcPrefix,
                    ..
                }
            ),
            "expected NotUsNdcPrefix for {non_us}"
        );
    }

    // Empty and malformed inputs rejected cleanly.
    assert!(matches!(
        parse_ndc_barcode("   "),
        NdcParseResult::Invalid {
            kind: NdcErrorKind::Empty,
            ..
        }
    ));
    for malformed in [
        "123-456-78",
        "1234-5678",
        "1234-5678-90-1",
        "abcd-1234-56",
        "123456789",
        "123456789012345",
        "(01)12345",
        "(01)003007101552379",
        "NDC:   ",
    ] {
        assert!(
            matches!(parse_ndc_barcode(malformed), NdcParseResult::Invalid { .. }),
            "expected Invalid for {malformed}"
        );
    }
}

// =================================================================================================
// 3. Templates + E2EE EventStore + Forward Compatibility
// =================================================================================================

#[test]
fn template_helpers_enforce_kind_rules_and_validation() {
    let mut med = sample_reminder(
        "med-1",
        ReminderKind::Medication,
        ScheduleTimes::Daily {
            times: vec!["08:00".into(), "20:00".into()],
        },
    );
    med.timezone_policy = TimezonePolicy::FixedZone {
        zone_id: "America/New_York".into(),
    };
    med.tags = vec![" morning ".into(), "morning".into(), "".into(), "daily".into()];

    let med_tpl = template_from_reminder(&med, " tpl-1 ", Some(" 860975 "), 5_000);
    assert_eq!(med_tpl.id, "tpl-1");
    assert_eq!(med_tpl.kind, ReminderKind::Medication);
    assert_eq!(med_tpl.dosage.as_deref(), Some("500mg"));
    assert_eq!(med_tpl.pills_per_dose, Some(1.0));
    assert_eq!(med_tpl.refill_reminder_days, Some(7));
    assert_eq!(med_tpl.rxcui.as_deref(), Some("860975"));
    assert_eq!(med_tpl.tags, vec!["morning", "daily"]);
    assert_eq!(
        med_tpl.timezone_policy,
        TimezonePolicy::FixedZone {
            zone_id: "America/New_York".into()
        }
    );
    assert!(validate_template(&med_tpl).is_ok());

    let draft = template_to_draft(&med_tpl);
    assert_eq!(draft.name, "Name med-1");
    assert_eq!(draft.rxcui.as_deref(), Some("860975"));
    assert_eq!(draft.tags, vec!["morning", "daily"]);
    assert_eq!(draft.timezone_policy, med_tpl.timezone_policy);

    let rem_draft = template_to_reminder_draft(&med_tpl);
    assert_eq!(rem_draft.name, "Name med-1");
    assert_eq!(rem_draft.dosage.as_deref(), Some("500mg"));
    assert_eq!(rem_draft.pills_remaining, None);
    assert_eq!(rem_draft.rxcui.as_deref(), Some("860975"));

    // Task reminder strips medication-only fields and normalizes AsNeeded -> None.
    let mut task = sample_reminder(
        "task-1",
        ReminderKind::Task,
        ScheduleTimes::AsNeeded {
            min_gap_minutes: 60,
            max_per_24h: None,
        },
    );
    task.dosage = Some("should-drop".into());
    task.pills_per_dose = Some(2.0);
    task.refill_reminder_days = Some(5);
    task.tags = vec![APPOINTMENT_TAG.into()];

    let task_tpl = template_from_reminder(&task, "tpl-task", Some("999"), 6_000);
    assert_eq!(task_tpl.kind, ReminderKind::Task);
    assert_eq!(task_tpl.dosage, None);
    assert_eq!(task_tpl.pills_per_dose, None);
    assert_eq!(task_tpl.refill_reminder_days, None);
    assert_eq!(task_tpl.rxcui, None);
    assert_eq!(task_tpl.schedule, ScheduleTimes::None);
    assert_eq!(task_tpl.tags, vec!["appointment"]);
    assert!(validate_template(&task_tpl).is_ok());

    // Validation rejections.
    let mut bad = med_tpl.clone();
    bad.name = "  ".into();
    assert!(validate_template(&bad).is_err());

    let mut bad_task_prn = task_tpl.clone();
    bad_task_prn.schedule = ScheduleTimes::AsNeeded {
        min_gap_minutes: 60,
        max_per_24h: None,
    };
    assert!(validate_template(&bad_task_prn).is_err());

    let mut bad_ppd = med_tpl.clone();
    bad_ppd.pills_per_dose = Some(0.0);
    assert!(validate_template(&bad_ppd).is_err());

    let mut bad_refill = med_tpl;
    bad_refill.refill_reminder_days = Some(-1);
    assert!(validate_template(&bad_refill).is_err());
}

#[test]
fn template_event_store_crud_hlc_lww_sync_and_forward_compat() {
    let key = MasterKey::generate();
    let store_a = EventStore::open_in_memory(key.clone(), "dev-a").unwrap();
    let store_b = EventStore::open_in_memory(key.clone(), "dev-b").unwrap();

    let t1 = Template {
        id: "tpl-b".into(),
        user_id: "u1".into(),
        name: "Evening Vitamin D".into(),
        kind: ReminderKind::Medication,
        dosage: Some("2000 IU".into()),
        instructions: Some("With dinner".into()),
        schedule: ScheduleTimes::Daily {
            times: vec!["19:00".into()],
        },
        timezone_policy: TimezonePolicy::FollowLocalClock,
        tags: vec!["vitamin".into()],
        pills_per_dose: Some(1.0),
        refill_reminder_days: Some(14),
        rxcui: Some("316672".into()),
        created_at: 1_000,
        updated_at: 1_000,
    };
    let t2 = Template {
        id: "tpl-a".into(),
        user_id: "u1".into(),
        name: "Cardiology Follow-up".into(),
        kind: ReminderKind::Task,
        dosage: Some("ignored-on-task".into()),
        instructions: Some("Bring med list".into()),
        schedule: ScheduleTimes::None,
        timezone_policy: TimezonePolicy::FollowLocalClock,
        tags: vec![APPOINTMENT_TAG.into()],
        pills_per_dose: Some(1.0),
        refill_reminder_days: Some(7),
        rxcui: Some("12345".into()),
        created_at: 2_000,
        updated_at: 2_000,
    };

    store_a.upsert_template(&t1, 1_000).unwrap();
    store_a.upsert_template(&t2, 2_000).unwrap();

    // Alphabetical ordering and kind filtering.
    let all = store_a.list_templates("u1", None).unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].id, "tpl-a");
    assert_eq!(all[0].dosage, None);
    assert_eq!(all[0].rxcui, None);
    assert_eq!(all[1].id, "tpl-b");
    assert_eq!(all[1].rxcui.as_deref(), Some("316672"));

    assert_eq!(
        store_a
            .list_templates("u1", Some(ReminderKind::Medication))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        store_a
            .list_templates("u1", Some(ReminderKind::Task))
            .unwrap()
            .len(),
        1
    );

    // Update + delete + sync across devices.
    let mut t1_updated = t1.clone();
    t1_updated.name = "Evening Vitamin D3".into();
    t1_updated.updated_at = 3_000;
    store_a.upsert_template(&t1_updated, 3_000).unwrap();
    store_a.delete_template("tpl-a", 4_000, 4_000).unwrap();

    assert_eq!(store_a.get_template("tpl-a").unwrap(), None);
    assert_eq!(
        store_a.get_template("tpl-b").unwrap().unwrap().name,
        "Evening Vitamin D3"
    );

    // Sync pending wire events from A -> B in reverse order to verify order-independent HLC LWW!
    let mut pending = store_a.pending_events().unwrap();
    pending.reverse();
    let report = store_b.ingest_remote(&pending).unwrap();
    assert_eq!(report.accepted, 4);
    assert_eq!(report.rejected, 0);
    assert_eq!(
        store_b.list_templates("u1", None).unwrap(),
        store_a.list_templates("u1", None).unwrap()
    );

    // Delete-then-resurrect LWW convergence in pure ProjectionState.
    let h1 = Hlc {
        wall_ms: 100,
        counter: 0,
        device_id: "a".into(),
    };
    let h2 = Hlc {
        wall_ms: 200,
        counter: 0,
        device_id: "b".into(),
    };
    let h3 = Hlc {
        wall_ms: 300,
        counter: 0,
        device_id: "a".into(),
    };
    let ev_create = DomainEvent::TemplateUpserted {
        template_id: "t-x".into(),
        user_id: "local-u".into(),
        name: "Initial".into(),
        kind: ReminderKind::Task,
        dosage: None,
        instructions: None,
        schedule: ScheduleTimes::None,
        timezone_policy: TimezonePolicy::FollowLocalClock,
        tags: vec![],
        pills_per_dose: None,
        refill_reminder_days: None,
        rxcui: None,
        created_at: 100,
        updated_at: 100,
    };
    let ev_del = DomainEvent::TemplateDeleted {
        template_id: "t-x".into(),
        deleted_at: 200,
    };
    let ev_resurrect = DomainEvent::TemplateUpserted {
        template_id: "t-x".into(),
        user_id: "local-u".into(),
        name: "Restored".into(),
        kind: ReminderKind::Task,
        dosage: None,
        instructions: None,
        schedule: ScheduleTimes::None,
        timezone_policy: TimezonePolicy::FollowLocalClock,
        tags: vec![],
        pills_per_dose: None,
        refill_reminder_days: None,
        rxcui: None,
        created_at: 100,
        updated_at: 300,
    };
    let ev_adopt = DomainEvent::LocalUserAdopted {
        from_user_id: "local-u".into(),
        to_user_id: "cloud-u".into(),
    };

    let p_fwd = ProjectionState::from_events(vec![
        (h1.clone(), "e1".into(), ev_create.clone()),
        (h2.clone(), "e2".into(), ev_del.clone()),
        (h3.clone(), "e3".into(), ev_resurrect.clone()),
        (h3.clone(), "e4".into(), ev_adopt.clone()),
    ]);
    let p_rev = ProjectionState::from_events(vec![
        (h3.clone(), "e4".into(), ev_adopt),
        (h3, "e3".into(), ev_resurrect),
        (h2, "e2".into(), ev_del),
        (h1, "e1".into(), ev_create),
    ]);
    assert_eq!(
        p_fwd.list_templates("cloud-u", None),
        p_rev.list_templates("cloud-u", None)
    );
    assert_eq!(p_fwd.get_template("t-x").unwrap().name, "Restored");
    assert_eq!(p_fwd.get_template("t-x").unwrap().user_id, "cloud-u");

    // Forward-compat: unknown future event type decodes to DomainEvent::Unknown;
    // unknown schedule inside TemplateUpserted falls back to ScheduleTimes::None;
    // sealed_notice_v1 rejects TemplateUpserted.
    let encrypt_raw = |event_id: &str, json_bytes: &[u8]| -> WireEvent {
        let hlc = Hlc {
            wall_ms: 9_000,
            counter: 0,
            device_id: "future-dev".into(),
        };
        let aad = event_aad(event_id, hlc.wall_ms, hlc.counter, &hlc.device_id);
        let nonce_bytes = [7u8; 12];
        let aead_key = key.event_aead_key();
        let ct = ChaCha20Poly1305::new((&aead_key).into())
            .encrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: json_bytes,
                    aad: &aad,
                },
            )
            .unwrap();
        WireEvent {
            event_id: event_id.into(),
            hlc_wall_ms: hlc.wall_ms,
            hlc_counter: hlc.counter,
            device_id: hlc.device_id,
            server_seq: None,
            kind: EVENT_KIND_E2EE_V1.into(),
            nonce: BASE64.encode(nonce_bytes),
            ciphertext: BASE64.encode(ct),
        }
    };

    let future_unknown = encrypt_raw("evt-fut-1", br#"{"type":"brandNewEventV9","x":1}"#);
    assert_eq!(open_envelope(&key, &future_unknown).unwrap(), DomainEvent::Unknown);

    let future_tpl_sched = encrypt_raw(
        "evt-fut-2",
        br#"{"type":"templateUpserted","templateId":"t-fut","userId":"u1","name":"Future","kind":"medication","schedule":{"type":"lunar","phase":"full"},"createdAt":10,"updatedAt":10}"#,
    );
    match open_envelope(&key, &future_tpl_sched).unwrap() {
        DomainEvent::TemplateUpserted { schedule, .. } => assert_eq!(schedule, ScheduleTimes::None),
        other => panic!("expected TemplateUpserted with fallback schedule, got {other:?}"),
    }

    let sealed_tpl = seal_notice_envelope(
        &key.mailbox_pubkey_base64(),
        "evt-sealed-tpl",
        &Hlc {
            wall_ms: 9_500,
            counter: 0,
            device_id: "relay".into(),
        },
        &DomainEvent::TemplateDeleted {
            template_id: "tpl-b".into(),
            deleted_at: 9_500,
        },
    )
    .unwrap();
    let sealed_report = store_a.ingest_remote(&[sealed_tpl]).unwrap();
    assert_eq!(sealed_report.rejected, 1);
    assert!(store_a.get_template("tpl-b").unwrap().is_some());
}

// =================================================================================================
// 4. Appointment Tag Helper (ADR 0001)
// =================================================================================================

#[test]
fn appointment_helper_matches_only_tasks_with_appointment_tag() {
    assert_eq!(APPOINTMENT_TAG, "appointment");

    let mut task_appt = sample_reminder("t1", ReminderKind::Task, ScheduleTimes::None);
    task_appt.tags = vec!["doctor".into(), "appointment".into()];
    assert!(is_appointment(&task_appt));

    let mut task_case_and_space = sample_reminder("t2", ReminderKind::Task, ScheduleTimes::None);
    task_case_and_space.tags = vec![" Appointment ".into()];
    assert!(is_appointment(&task_case_and_space));

    let mut task_other = sample_reminder("t3", ReminderKind::Task, ScheduleTimes::None);
    task_other.tags = vec!["appointments".into(), "errand".into()];
    assert!(!is_appointment(&task_other));

    // Strictly NO third Kind per ADR 0001: a Medication tagged "appointment" is NOT an appointment.
    let mut med_tagged = sample_reminder(
        "m1",
        ReminderKind::Medication,
        ScheduleTimes::Daily {
            times: vec!["09:00".into()],
        },
    );
    med_tagged.tags = vec![APPOINTMENT_TAG.into()];
    assert!(!is_appointment(&med_tagged));
}

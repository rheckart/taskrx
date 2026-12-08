use std::collections::HashSet;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use taskrx_core::domain::{
    InstanceStatus, Notice, NoticeResolution, NoticeRule, OccurrenceOverride, PauseWindow,
    Priority, Profile, Reminder, ReminderInstance, ReminderKind, ScheduleTimes, SourceKind,
    WatchedSource, default_profile_id, instance_id_for,
};
use taskrx_core::events::crypto::{
    EVENT_KIND_SEALED_NOTICE_V1, MasterKey, generate_recovery_key, mailbox_pubkey_for_recovery_key,
    open_envelope, seal_notice_envelope, validate_recovery_key,
};
use taskrx_core::events::hlc::{Hlc, HlcClock};
use taskrx_core::events::model::{
    DomainEvent, LegacyInstance, LegacyNotice, LegacyReminder, LegacySnapshot, LegacyWatchSource,
    PatchField, PushAck, ReminderEventPatch, WireEvent,
};
use taskrx_core::events::projection::ProjectionState;
use taskrx_core::events::store::{AnswerOccurrenceInput, EventStore};

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        let mut z = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        self.0 = z;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn gen_range(&mut self, bound: usize) -> usize {
        (self.next_u64() % (bound as u64)) as usize
    }

    fn gen_skew_ms(&mut self) -> i64 {
        // ±30 minutes in ms
        let span = 60 * 60 * 1000_u64;
        (self.next_u64() % span) as i64 - 30 * 60 * 1000
    }

    fn shuffle<T>(&mut self, slice: &mut [T]) {
        for i in (1..slice.len()).rev() {
            let j = self.gen_range(i + 1);
            slice.swap(i, j);
        }
    }
}

fn sample_med_event(reminder_id: &str, user_id: &str, pills: Option<f64>) -> DomainEvent {
    DomainEvent::ReminderCreated {
        reminder_id: reminder_id.to_string(),
        user_id: user_id.to_string(),
        profile_id: default_profile_id(),
        kind: ReminderKind::Medication,
        name: "Metformin".to_string(),
        rxcui: Some("6809".to_string()),
        dosage: Some("500mg".to_string()),
        instructions: Some("with breakfast".to_string()),
        schedule: ScheduleTimes::Daily {
            times: vec!["08:00".to_string()],
        },
        timezone_policy: taskrx_core::domain::TimezonePolicy::FollowLocalClock,
        priority: Priority::High,
        tags: vec!["diabetes".to_string()],
        pills_remaining: pills,
        pills_per_dose: Some(1.0),
        refill_reminder_days: Some(7),
        caregiver_ids: vec!["cg-1".to_string()],
        active: true,
        pauses: vec![],
        overrides: vec![],
        notice_rules: vec![],
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
    }
}

#[test]
fn hlc_clock_monotonic_and_receive_rules() {
    let mut a = HlcClock::new("dev-a").unwrap();
    let mut b = HlcClock::new("dev-b").unwrap();

    // Starts clean even at wall_ms = 0
    let t0 = a.tick(0);
    assert_eq!(t0.wall_ms, 0);
    assert_eq!(t0.counter, 0);

    // Same wall time increments counter
    let t1 = a.tick(0);
    assert_eq!(t1.wall_ms, 0);
    assert_eq!(t1.counter, 1);

    // Backward physical clock stays monotonic
    let t2 = a.tick(-500);
    assert_eq!(t2.wall_ms, 0);
    assert_eq!(t2.counter, 2);
    assert!(t2 > t1 && t1 > t0);

    // Receiving future remote advances B past A even when B's physical clock lags
    let future = Hlc {
        wall_ms: 5000,
        counter: 7,
        device_id: "dev-a".to_string(),
    };
    let rx = b.receive(&future, 100);
    assert_eq!(rx.wall_ms, 5000);
    assert_eq!(rx.counter, 8);
    assert!(rx > future);

    // Lexicographical Ord uses wall_ms -> counter -> device_id
    let h1 = Hlc {
        wall_ms: 100,
        counter: 1,
        device_id: "a".to_string(),
    };
    let h2 = Hlc {
        wall_ms: 100,
        counter: 1,
        device_id: "b".to_string(),
    };
    let h3 = Hlc {
        wall_ms: 100,
        counter: 2,
        device_id: "a".to_string(),
    };
    let h4 = Hlc {
        wall_ms: 101,
        counter: 0,
        device_id: "a".to_string(),
    };
    assert!(h1 < h2 && h2 < h3 && h3 < h4);
    assert!(HlcClock::new("   ").is_err());
}

#[test]
fn crypto_recovery_key_aead_tamper_and_sealed_notice() {
    let key = MasterKey::generate();
    let rec = key.to_recovery_key();
    assert!(rec.starts_with("TRXK-"));
    assert!(validate_recovery_key(&rec));

    // Case-insensitive, whitespace/hyphen tolerant round-trip
    let messy = format!("  {}  ", rec.to_lowercase().replace('-', "  "));
    let parsed = MasterKey::from_recovery_key(&messy).expect("messy key must parse");
    assert_eq!(parsed.as_bytes(), key.as_bytes());
    assert_eq!(
        mailbox_pubkey_for_recovery_key(&messy).unwrap(),
        key.mailbox_pubkey_base64()
    );

    // Generated keys are valid
    let generated_key = generate_recovery_key();
    assert!(validate_recovery_key(&generated_key));

    // Tampered checksum / wrong prefix / bad length fail
    let mut bad_chars = rec.chars().collect::<Vec<_>>();
    let last_idx = bad_chars.len() - 1;
    bad_chars[last_idx] = if bad_chars[last_idx] == 'A' { 'B' } else { 'A' };
    let bad_checksum: String = bad_chars.into_iter().collect();
    assert!(!validate_recovery_key(&bad_checksum));
    assert!(!validate_recovery_key(&rec.replacen("TRXK", "XXXX", 1)));
    assert!(!validate_recovery_key("TRXK-AAAA"));

    // e2ee_v1 encrypt & decrypt + AAD tamper detection
    let hlc = Hlc {
        wall_ms: 1_700_000_000_000,
        counter: 3,
        device_id: "dev-a".to_string(),
    };
    let event = sample_med_event("rem-1", "u1", Some(30.0));
    let wire = key.encrypt_event("evt-1", &hlc, &event).unwrap();
    assert_eq!(open_envelope(&key, &wire).unwrap(), event);

    // Wrong key fails
    let wrong_key = MasterKey::generate();
    assert!(open_envelope(&wrong_key, &wire).is_err());

    // Tampered AAD fields fail
    let mut bad_id = wire.clone();
    bad_id.event_id = "evt-2".to_string();
    assert!(open_envelope(&key, &bad_id).is_err());

    let mut bad_wall = wire.clone();
    bad_wall.hlc_wall_ms += 1;
    assert!(open_envelope(&key, &bad_wall).is_err());

    let mut bad_counter = wire.clone();
    bad_counter.hlc_counter += 1;
    assert!(open_envelope(&key, &bad_counter).is_err());

    let mut bad_dev = wire.clone();
    bad_dev.device_id = "dev-b".to_string();
    assert!(open_envelope(&key, &bad_dev).is_err());

    // Tampered ciphertext fails
    let mut bad_ct = wire.clone();
    let mut ct_bytes = BASE64.decode(&bad_ct.ciphertext).unwrap();
    ct_bytes[0] ^= 0xff;
    bad_ct.ciphertext = BASE64.encode(ct_bytes);
    assert!(open_envelope(&key, &bad_ct).is_err());

    // Sealed notice envelope X25519 round-trip (44-byte nonce: eph_pk[32] || aead_nonce[12])
    let pub_b64 = key.mailbox_pubkey_base64();
    let notice_ev = DomainEvent::NoticeRecorded {
        notice_id: "n-1".to_string(),
        user_id: "u1".to_string(),
        source_kind: SourceKind::Email,
        source_value: "rx@pharmacy.com".to_string(),
        title: "Refill Ready".to_string(),
        sentence: Some("Pick up on Dec 5".to_string()),
        received_at: 1_700_000_010_000,
        external_id: Some("jmap-123".to_string()),
        resolution: NoticeResolution::None,
        resolved_at: None,
        created_at: 1_700_000_010_000,
        updated_at: 1_700_000_010_000,
    };
    let sealed = seal_notice_envelope(&pub_b64, "evt-n1", &hlc, &notice_ev).unwrap();
    assert_eq!(sealed.kind, EVENT_KIND_SEALED_NOTICE_V1);
    assert_eq!(BASE64.decode(&sealed.nonce).unwrap().len(), 44);
    assert_eq!(open_envelope(&key, &sealed).unwrap(), notice_ev);
    assert!(open_envelope(&wrong_key, &sealed).is_err());

    // Store rejects sealed_notice_v1 carrying non-NoticeRecorded payloads and tampered events
    let store = EventStore::open_in_memory(key.clone(), "dev-a").unwrap();
    let bad_sealed = seal_notice_envelope(&pub_b64, "evt-bad-sealed", &hlc, &event).unwrap();
    let report = store.ingest_remote(&[bad_ct, bad_sealed, sealed]).unwrap();
    assert_eq!(report.accepted, 1);
    assert_eq!(report.rejected, 2);
    assert_eq!(store.list_reminders("u1", None, true).unwrap().len(), 0);
    assert_eq!(store.list_notices("u1", None).unwrap().len(), 1);
}

#[test]
fn lattice_causal_reopen_skew_immunity_and_pn_counter() {
    let key = MasterKey::generate();
    let store_a = EventStore::open_in_memory(key.clone(), "dev-a").unwrap();
    let store_b = EventStore::open_in_memory(key, "dev-b").unwrap();

    // Create medication with 30 pills, 2 per dose
    let created = store_a
        .append_local(
            DomainEvent::ReminderCreated {
                reminder_id: "med-1".to_string(),
                user_id: "u1".to_string(),
                profile_id: default_profile_id(),
                kind: ReminderKind::Medication,
                name: "Lisinopril".to_string(),
                rxcui: Some("29046".to_string()),
                dosage: Some("10mg".to_string()),
                instructions: None,
                schedule: ScheduleTimes::Daily {
                    times: vec!["08:00".to_string()],
                },
                timezone_policy: taskrx_core::domain::TimezonePolicy::FollowLocalClock,
                priority: Priority::Normal,
                tags: vec![],
                pills_remaining: Some(30.0),
                pills_per_dose: Some(2.0),
                refill_reminder_days: Some(5),
                caregiver_ids: vec![],
                active: true,
                pauses: vec![],
                overrides: vec![],
                notice_rules: vec![],
                created_at: 1_000,
                updated_at: 1_000,
            },
            1_000,
        )
        .unwrap();
    store_b.ingest_remote(&[created]).unwrap();

    // Verify lattice rank Completed(4) > Skipped(3) > Snoozed(2) > Missed(1) > Pending(0)
    // even when lower rank has +30m clock skew!
    let inst_1 = instance_id_for("med-1", 10_000);
    let e_missed = store_b
        .append_local(
            DomainEvent::OccurrenceAnswered {
                instance_id: inst_1.clone(),
                reminder_id: "med-1".to_string(),
                user_id: "u1".to_string(),
                reminder_kind: ReminderKind::Medication,
                scheduled_time: 10_000,
                status: InstanceStatus::Missed,
                completed_at: None,
                snoozed_until: None,
                snooze_count_delta: 0,
                notes: None,
                units_consumed: None,
                created_at: 10_000,
                updated_at: 10_000,
            },
            1_810_000, // +30m skewed
        )
        .unwrap();
    let e_snoozed = store_a
        .append_local(
            DomainEvent::OccurrenceAnswered {
                instance_id: inst_1.clone(),
                reminder_id: "med-1".to_string(),
                user_id: "u1".to_string(),
                reminder_kind: ReminderKind::Medication,
                scheduled_time: 10_000,
                status: InstanceStatus::Snoozed,
                completed_at: None,
                snoozed_until: Some(15_000),
                snooze_count_delta: 1,
                notes: Some("take after food".to_string()),
                units_consumed: None,
                created_at: 10_000,
                updated_at: 12_000,
            },
            12_000,
        )
        .unwrap();
    let e_skipped = store_b
        .append_local(
            DomainEvent::OccurrenceAnswered {
                instance_id: inst_1.clone(),
                reminder_id: "med-1".to_string(),
                user_id: "u1".to_string(),
                reminder_kind: ReminderKind::Medication,
                scheduled_time: 10_000,
                status: InstanceStatus::Skipped,
                completed_at: None,
                snoozed_until: None,
                snooze_count_delta: 0,
                notes: None,
                units_consumed: None,
                created_at: 10_000,
                updated_at: 13_000,
            },
            1_813_000,
        )
        .unwrap();

    store_a.ingest_remote(&[e_missed.clone(), e_skipped.clone()]).unwrap();
    store_b.ingest_remote(std::slice::from_ref(&e_snoozed)).unwrap();
    assert_eq!(
        store_a.get_instance(&inst_1).unwrap().unwrap().status,
        InstanceStatus::Skipped
    );
    assert_eq!(
        store_b.get_instance(&inst_1).unwrap().unwrap().status,
        InstanceStatus::Skipped
    );

    // Completed beats Skipped even with earlier wall time
    let e_completed = store_a
        .append_local(
            DomainEvent::OccurrenceAnswered {
                instance_id: inst_1.clone(),
                reminder_id: "med-1".to_string(),
                user_id: "u1".to_string(),
                reminder_kind: ReminderKind::Medication,
                scheduled_time: 10_000,
                status: InstanceStatus::Completed,
                completed_at: Some(14_000),
                snoozed_until: None,
                snooze_count_delta: 0,
                notes: None,
                units_consumed: None,
                created_at: 10_000,
                updated_at: 14_000,
            },
            14_000,
        )
        .unwrap();
    store_b.ingest_remote(std::slice::from_ref(&e_completed)).unwrap();
    assert_eq!(
        store_b.get_instance(&inst_1).unwrap().unwrap().status,
        InstanceStatus::Completed
    );
    assert_eq!(
        store_b.get_reminder("med-1").unwrap().unwrap().pills_remaining,
        Some(28.0)
    );

    // Edit completed_at (changeCompletedAt) does NOT double-deduct!
    let e_edit_time = store_a
        .answer_occurrence(
            AnswerOccurrenceInput {
                instance_id: inst_1.clone(),
                reminder_id: "med-1".to_string(),
                user_id: "u1".to_string(),
                reminder_kind: ReminderKind::Medication,
                scheduled_time: 10_000,
                status: InstanceStatus::Completed,
                completed_at: Some(13_500),
                snoozed_until: None,
                snooze_count_delta: 0,
                notes: None,
                units_consumed: None,
                created_at: 10_000,
                updated_at: 15_000,
            },
            15_000,
        )
        .unwrap();
    store_b.ingest_remote(&[e_edit_time]).unwrap();
    let edited = store_b.get_instance(&inst_1).unwrap().unwrap();
    assert_eq!(edited.completed_at, Some(13_500));
    assert_eq!(
        store_b.get_reminder("med-1").unwrap().unwrap().pills_remaining,
        Some(28.0)
    );

    // Concurrent completion on another device NOT known to A when A reopens:
    // A's clock is +30m skewed when reopening, B's concurrent completion has smaller HLC,
    // yet causal supersedes protects B's concurrent completion!
    let inst_2 = instance_id_for("med-1", 20_000);
    let e_comp_a = store_a
        .append_local(
            DomainEvent::OccurrenceAnswered {
                instance_id: inst_2.clone(),
                reminder_id: "med-1".to_string(),
                user_id: "u1".to_string(),
                reminder_kind: ReminderKind::Medication,
                scheduled_time: 20_000,
                status: InstanceStatus::Completed,
                completed_at: Some(20_100),
                snoozed_until: None,
                snooze_count_delta: 0,
                notes: None,
                units_consumed: None,
                created_at: 20_000,
                updated_at: 20_100,
            },
            20_100,
        )
        .unwrap();
    let e_comp_b_concurrent = store_b
        .append_local(
            DomainEvent::OccurrenceAnswered {
                instance_id: inst_2.clone(),
                reminder_id: "med-1".to_string(),
                user_id: "u1".to_string(),
                reminder_kind: ReminderKind::Medication,
                scheduled_time: 20_000,
                status: InstanceStatus::Completed,
                completed_at: Some(20_200),
                snoozed_until: None,
                snooze_count_delta: 0,
                notes: None,
                units_consumed: None,
                created_at: 20_000,
                updated_at: 20_200,
            },
            20_200, // much earlier than A's skewed reopen
        )
        .unwrap();

    // A reopens inst_2 with +30m skew (knows only e_comp_a, not e_comp_b_concurrent)
    let e_reopen_a = store_a
        .reopen_occurrence(&inst_2, 2_000_000, 2_000_000)
        .unwrap();
    assert_eq!(
        store_a.get_instance(&inst_2).unwrap().unwrap().status,
        InstanceStatus::Pending
    );

    // Now sync A and B: B's concurrent completion survives because it's NOT in supersedes!
    store_a.ingest_remote(&[e_comp_b_concurrent]).unwrap();
    store_b.ingest_remote(&[e_comp_a, e_reopen_a]).unwrap();
    assert_eq!(
        store_a.get_instance(&inst_2).unwrap().unwrap().status,
        InstanceStatus::Completed
    );
    assert_eq!(
        store_b.get_instance(&inst_2).unwrap().unwrap().status,
        InstanceStatus::Completed
    );

    // Now A reopens inst_1 (no concurrent answer), preserving snooze_count=1 and notes, and refunding 2 pills!
    let e_reopen_1 = store_a.reopen_occurrence(&inst_1, 2_001_000, 2_001_000).unwrap();
    store_b.ingest_remote(&[e_reopen_1]).unwrap();
    let reopened_1 = store_b.get_instance(&inst_1).unwrap().unwrap();
    assert_eq!(reopened_1.status, InstanceStatus::Pending);
    assert_eq!(reopened_1.completed_at, None);
    assert_eq!(reopened_1.snoozed_until, None);
    assert_eq!(reopened_1.snooze_count, 1);
    assert_eq!(reopened_1.notes.as_deref(), Some("take after food"));
    assert!(store_b.active_answer_event_ids(&inst_1).unwrap().is_empty());
    // Only inst_2 is Completed (30 - 2 = 28)
    assert_eq!(
        store_b.get_reminder("med-1").unwrap().unwrap().pills_remaining,
        Some(28.0)
    );

    // SupplySet(3.0) + 2 completions clamps at 0.0
    let s1 = store_a
        .append_local(
            DomainEvent::SupplySet {
                reminder_id: "med-1".to_string(),
                pills_remaining: Some(3.0),
                updated_at: 3_000_000,
            },
            3_000_000,
        )
        .unwrap();
    let inst_3 = instance_id_for("med-1", 30_000);
    let inst_4 = instance_id_for("med-1", 40_000);
    let batch = store_a
        .append_local_batch(
            vec![
                DomainEvent::OccurrenceAnswered {
                    instance_id: inst_3,
                    reminder_id: "med-1".to_string(),
                    user_id: "u1".to_string(),
                    reminder_kind: ReminderKind::Medication,
                    scheduled_time: 30_000,
                    status: InstanceStatus::Completed,
                    completed_at: Some(30_000),
                    snoozed_until: None,
                    snooze_count_delta: 0,
                    notes: None,
                    units_consumed: None,
                    created_at: 30_000,
                    updated_at: 30_000,
                },
                DomainEvent::OccurrenceAnswered {
                    instance_id: inst_4,
                    reminder_id: "med-1".to_string(),
                    user_id: "u1".to_string(),
                    reminder_kind: ReminderKind::Medication,
                    scheduled_time: 40_000,
                    status: InstanceStatus::Completed,
                    completed_at: Some(40_000),
                    snoozed_until: None,
                    snooze_count_delta: 0,
                    notes: None,
                    units_consumed: None,
                    created_at: 40_000,
                    updated_at: 40_000,
                },
            ],
            3_001_000,
        )
        .unwrap();
    assert_eq!(
        store_a.get_reminder("med-1").unwrap().unwrap().pills_remaining,
        Some(0.0)
    );
    store_b.ingest_remote(&[s1]).unwrap();
    store_b.ingest_remote(&batch).unwrap();
    assert_eq!(
        store_b.get_reminder("med-1").unwrap().unwrap().pills_remaining,
        Some(0.0)
    );

    // Clearing pills_remaining via ReminderFieldUpdated sets it to None
    let clear_evt = store_a
        .append_local(
            DomainEvent::ReminderFieldUpdated {
                reminder_id: "med-1".to_string(),
                patch: ReminderEventPatch {
                    pills_remaining: PatchField::Clear,
                    ..Default::default()
                },
                updated_at: 3_002_000,
            },
            3_002_000,
        )
        .unwrap();
    store_b.ingest_remote(&[clear_evt]).unwrap();
    assert_eq!(
        store_b.get_reminder("med-1").unwrap().unwrap().pills_remaining,
        None
    );

    // Lifecycle check in answer_occurrence blocks Missed after Completed
    let err = store_b.answer_occurrence(
        AnswerOccurrenceInput {
            instance_id: inst_2,
            reminder_id: "med-1".to_string(),
            user_id: "u1".to_string(),
            reminder_kind: ReminderKind::Medication,
            scheduled_time: 20_000,
            status: InstanceStatus::Missed,
            completed_at: None,
            snoozed_until: None,
            snooze_count_delta: 0,
            notes: None,
            units_consumed: None,
            created_at: 20_000,
            updated_at: 3_005_000,
        },
        3_005_000,
    );
    assert!(err.is_err());
}

#[test]
fn legacy_import_zero_data_loss_idempotency_and_sqlite_wal_reopen() {
    let tmp = std::env::temp_dir().join(format!(
        "taskrx_event_store_test_{}.sqlite3",
        uuid::Uuid::new_v4()
    ));
    let key = MasterKey::generate();

    let med = Reminder {
        id: "rem-med-1".to_string(),
        user_id: "local-user".to_string(),
        profile_id: default_profile_id(),
        kind: ReminderKind::Medication,
        name: "Atorvastatin".to_string(),
        dosage: Some("20mg".to_string()),
        instructions: Some("before bed".to_string()),
        schedule: ScheduleTimes::Daily {
            times: vec!["21:00".to_string()],
        },
        timezone_policy: taskrx_core::domain::TimezonePolicy::FollowLocalClock,
        priority: Priority::High,
        tags: vec!["lipid".to_string()],
        pills_remaining: Some(25.0),
        pills_per_dose: Some(1.0),
        refill_reminder_days: Some(7),
        caregiver_ids: vec!["cg-1".to_string()],
        active: true,
        created_at: 1_000,
        updated_at: 2_000,
        pauses: vec![PauseWindow {
            from: 5_000,
            until: Some(10_000),
        }],
        overrides: vec![],
        notice_rules: vec![NoticeRule {
            source_kind: SourceKind::Email,
            source_value: "rx@example.com".to_string(),
            terms: vec!["refill".to_string()],
        }],
    };
    let task = Reminder {
        id: "rem-task-1".to_string(),
        user_id: "local-user".to_string(),
        profile_id: default_profile_id(),
        kind: ReminderKind::Task,
        name: "Pay water bill".to_string(),
        dosage: None,
        instructions: None,
        schedule: ScheduleTimes::Weekly {
            days_of_week: vec![1, 4],
            times: vec!["09:00".to_string()],
        },
        timezone_policy: taskrx_core::domain::TimezonePolicy::FollowLocalClock,
        priority: Priority::Normal,
        tags: vec!["home".to_string()],
        pills_remaining: None,
        pills_per_dose: None,
        refill_reminder_days: None,
        caregiver_ids: vec![],
        active: false,
        created_at: 1_100,
        updated_at: 2_100,
        pauses: vec![],
        overrides: vec![OccurrenceOverride {
            from: 10_000,
            to: 20_000,
            notice_id: Some("n-1".to_string()),
        }],
        notice_rules: vec![],
    };

    let inst_hist_completed = ReminderInstance {
        id: "legacy-inst-1".to_string(), // non-deterministic legacy id
        reminder_id: "rem-med-1".to_string(),
        user_id: "local-user".to_string(),
        reminder_kind: ReminderKind::Medication,
        scheduled_time: 1_500,
        status: InstanceStatus::Completed,
        completed_at: Some(1_550),
        snoozed_until: None,
        snooze_count: 1,
        notes: Some("taken late".to_string()),
        units_consumed: None,
        created_at: 1_500,
        updated_at: 1_550,
    };
    let inst_pending = ReminderInstance {
        id: instance_id_for("rem-task-1", 20_000),
        reminder_id: "rem-task-1".to_string(),
        user_id: "local-user".to_string(),
        reminder_kind: ReminderKind::Task,
        scheduled_time: 20_000,
        status: InstanceStatus::Pending,
        completed_at: None,
        snoozed_until: None,
        snooze_count: 2,
        notes: Some("snoozed twice earlier".to_string()),
        units_consumed: None,
        created_at: 2_000,
        updated_at: 2_500,
    };

    let notice = Notice {
        id: "n-1".to_string(),
        user_id: "local-user".to_string(),
        source_kind: SourceKind::Email,
        source_value: "city@water.org".to_string(),
        title: "Water bill due".to_string(),
        sentence: Some("Due May 5".to_string()),
        received_at: 3_000,
        external_id: Some("ext-water-1".to_string()),
        resolution: NoticeResolution::Applied,
        resolved_at: Some(3_500),
        created_at: 3_000,
        updated_at: 3_500,
    };

    let ws_email = WatchedSource {
        id: "ws-1".to_string(),
        user_id: "local-user".to_string(),
        kind: SourceKind::Email,
        value: "city@water.org".to_string(),
        label: "City Water".to_string(),
        created_at: 500,
        updated_at: 500,
    };
    let ws_app = WatchedSource {
        id: "ws-2".to_string(),
        user_id: "local-user".to_string(),
        kind: SourceKind::App,
        value: "com.pharmacy.app".to_string(),
        label: "Pharmacy App".to_string(),
        created_at: 600,
        updated_at: 600,
    };

    let mut legacy_med = LegacyReminder::from(med.clone());
    legacy_med.rxcui = Some("83367".to_string());
    let snapshot = LegacySnapshot {
        reminders: vec![legacy_med, LegacyReminder::from(task.clone())],
        instances: vec![
            LegacyInstance::from(inst_hist_completed.clone()),
            LegacyInstance::from(inst_pending.clone()),
        ],
        notices: vec![LegacyNotice::from(notice.clone())],
        watch_sources: vec![
            LegacyWatchSource::from(ws_email.clone()),
            LegacyWatchSource::from(ws_app.clone()),
        ],
    };

    {
        let store = EventStore::open(&tmp, key.clone(), "dev-android").unwrap();
        let rep1 = store.import_legacy_snapshot(&snapshot, 100_000).unwrap();
        assert_eq!(rep1.reminders_imported, 2);
        assert_eq!(rep1.instances_imported, 2);
        assert_eq!(rep1.notices_imported, 1);
        assert_eq!(rep1.watch_sources_imported, 2);
        assert_eq!(rep1.events_created, 8); // 2 rem + 2 inst + 1 supply + 1 notice + 2 ws
        assert_eq!(rep1.events_skipped, 0);

        // Historical completed dose MUST NOT double-deduct imported pills_remaining (25.0)!
        let got_med = store.get_reminder("rem-med-1").unwrap().unwrap();
        assert_eq!(got_med, med);
        assert_eq!(
            store.get_reminder_rxcui("rem-med-1").unwrap().as_deref(),
            Some("83367")
        );
        assert_eq!(store.get_reminder("rem-task-1").unwrap().unwrap(), task);
        assert_eq!(
            store.get_instance("legacy-inst-1").unwrap().unwrap(),
            inst_hist_completed
        );
        assert_eq!(
            store
                .get_instance(&inst_pending.id)
                .unwrap()
                .unwrap(),
            inst_pending
        );
        assert_eq!(store.get_notice("n-1").unwrap().unwrap(), notice);
        assert_eq!(
            store
                .find_notice_by_external_id("local-user", "ext-water-1")
                .unwrap()
                .unwrap(),
            notice
        );
        assert_eq!(
            store.watched_emails("local-user").unwrap(),
            vec!["city@water.org".to_string()]
        );

        // Re-running import_legacy_snapshot is 100% idempotent even at a different clock
        let rep2 = store.import_legacy_snapshot(&snapshot, 200_000).unwrap();
        assert_eq!(rep2.events_created, 0);
        assert_eq!(rep2.events_skipped, 8);
        assert_eq!(store.pending_count().unwrap(), 8);

        // Mark first 3 events pushed, update server_seq and metadata
        let pending = store.pending_events().unwrap();
        let acks: Vec<PushAck> = pending[..3]
            .iter()
            .enumerate()
            .map(|(idx, e)| PushAck {
                event_id: e.event_id.clone(),
                server_seq: Some((idx + 1) as i64),
            })
            .collect();
        assert_eq!(store.mark_pushed(&acks).unwrap(), 3);
        assert_eq!(store.pending_count().unwrap(), 5);
        store.set_last_server_seq(3).unwrap();
        store.meta_set("custom_key", "custom_val").unwrap();
    }

    // Wrong master key cannot open existing encrypted WAL database
    let wrong = MasterKey::generate();
    assert!(EventStore::open(&tmp, wrong, "dev-android").is_err());

    // Reopen with correct master key: persistence, WAL state, HLC monotonicity, user adoption
    {
        let reopened = EventStore::open(&tmp, key, "dev-android").unwrap();
        assert_eq!(reopened.pending_count().unwrap(), 5);
        assert_eq!(reopened.last_server_seq().unwrap(), Some(3));
        assert_eq!(
            reopened.meta_get("custom_key").unwrap().as_deref(),
            Some("custom_val")
        );
        assert_eq!(reopened.get_reminder("rem-med-1").unwrap().unwrap(), med);

        // Even with wall clock stepping backwards to 50_000, new local event ticks monotonically > 100_000
        let adopted_wire = reopened
            .append_local(
                DomainEvent::LocalUserAdopted {
                    from_user_id: "local-user".to_string(),
                    to_user_id: "clerk_user_42".to_string(),
                },
                50_000,
            )
            .unwrap();
        assert!(adopted_wire.hlc_wall_ms >= 100_000);

        // All entities now belong to clerk_user_42
        assert!(reopened.list_reminders("local-user", None, true).unwrap().is_empty());
        assert_eq!(
            reopened
                .list_reminders("clerk_user_42", Some(ReminderKind::Medication), false)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            reopened
                .list_reminders("clerk_user_42", None, true)
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            reopened
                .pending_instances_through("clerk_user_42", 25_000)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            reopened
                .last_completed_for("clerk_user_42", "rem-med-1")
                .unwrap()
                .unwrap()
                .id,
            "legacy-inst-1"
        );
        assert_eq!(
            reopened
                .all_instances_for_occurrence("clerk_user_42", "rem-task-1", 20_000)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            reopened
                .list_notices("clerk_user_42", Some(NoticeResolution::Applied))
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            reopened.list_watch_sources("clerk_user_42").unwrap().len(),
            2
        );
        assert_eq!(
            reopened.watched_emails("clerk_user_42").unwrap(),
            vec!["city@water.org".to_string()]
        );
    }

    let _ = std::fs::remove_file(&tmp);
    let _ = std::fs::remove_file(format!("{}-wal", tmp.display()));
    let _ = std::fs::remove_file(format!("{}-shm", tmp.display()));
}

#[test]
fn convergence_1000_trials_three_replicas_skew_shuffle_duplicates() {
    let mut rng = Rng::new(0x5eed_cafe_1234_5678);
    let key = MasterKey::generate();
    let pub_b64 = key.mailbox_pubkey_base64();
    let base_t = 1_700_000_000_000_i64;

    for trial in 0..1000_u64 {
        let stores = [
            EventStore::open_in_memory(key.clone(), "dev-a").unwrap(),
            EventStore::open_in_memory(key.clone(), "dev-b").unwrap(),
            EventStore::open_in_memory(key.clone(), "dev-c").unwrap(),
        ];
        let skews = [rng.gen_skew_ms(), rng.gen_skew_ms(), rng.gen_skew_ms()];
        let mut all_wires: Vec<WireEvent> = Vec::new();
        let mut active_answers_per_rep: [Vec<String>; 3] = [vec![], vec![], vec![]];

        let rem_id = format!("rem-{trial}");
        let task_id = format!("task-{trial}");
        let inst_id_1 = instance_id_for(&rem_id, base_t + 10_000);
        let inst_id_2 = instance_id_for(&rem_id, base_t + 20_000);
        let notice_id = format!("notice-{trial}");
        let ws_id = format!("ws-{trial}");

        // Initial creations on random replicas
        let creator = rng.gen_range(3);
        let w_rem = stores[creator]
            .append_local(
                sample_med_event(&rem_id, "local", Some(20.0)),
                base_t + skews[creator],
            )
            .unwrap();
        let w_task = stores[creator]
            .append_local(
                DomainEvent::ReminderCreated {
                    reminder_id: task_id.clone(),
                    user_id: "local".to_string(),
                    profile_id: default_profile_id(),
                    kind: ReminderKind::Task,
                    name: "Walk".to_string(),
                    rxcui: None,
                    dosage: None,
                    instructions: None,
                    schedule: ScheduleTimes::Daily {
                        times: vec!["12:00".to_string()],
                    },
                    timezone_policy: taskrx_core::domain::TimezonePolicy::FollowLocalClock,
                    priority: Priority::Normal,
                    tags: vec![],
                    pills_remaining: None,
                    pills_per_dose: None,
                    refill_reminder_days: None,
                    caregiver_ids: vec![],
                    active: true,
                    pauses: vec![],
                    overrides: vec![],
                    notice_rules: vec![],
                    created_at: base_t,
                    updated_at: base_t,
                },
                base_t + 10 + skews[creator],
            )
            .unwrap();
        all_wires.push(w_rem);
        all_wires.push(w_task);

        // Concurrent field updates, answers, supply sets, reopens, notices, watch sources across all 3 replicas
        for step in 1..=8_i64 {
            let r = rng.gen_range(3);
            let now = base_t + step * 1_000 + skews[r];
            let choice = rng.gen_range(8);
            let wire = match choice {
                0 => {
                    let patch = ReminderEventPatch {
                        name: Some(format!("Med-v{step}-r{r}")),
                        dosage: if step % 2 == 0 {
                            PatchField::Set(format!("{}mg", step * 10))
                        } else {
                            PatchField::Clear
                        },
                        rxcui: if step % 3 == 0 {
                            PatchField::Set("9999".to_string())
                        } else {
                            PatchField::Unchanged
                        },
                        priority: Some(if step % 2 == 0 {
                            Priority::Critical
                        } else {
                            Priority::Normal
                        }),
                        tags: Some(vec![format!("t{step}")]),
                        active: Some(step != 7 || r != 2),
                        ..Default::default()
                    };
                    stores[r]
                        .append_local(
                            DomainEvent::ReminderFieldUpdated {
                                reminder_id: rem_id.clone(),
                                patch,
                                updated_at: now,
                            },
                            now,
                        )
                        .unwrap()
                }
                1 => {
                    let statuses = [
                        InstanceStatus::Pending,
                        InstanceStatus::Missed,
                        InstanceStatus::Snoozed,
                        InstanceStatus::Skipped,
                        InstanceStatus::Completed,
                    ];
                    let st = statuses[rng.gen_range(statuses.len())];
                    let target_inst = if step % 2 == 0 { &inst_id_1 } else { &inst_id_2 };
                    let w = stores[r]
                        .append_local(
                            DomainEvent::OccurrenceAnswered {
                                instance_id: target_inst.clone(),
                                reminder_id: rem_id.clone(),
                                user_id: "local".to_string(),
                                reminder_kind: ReminderKind::Medication,
                                scheduled_time: if step % 2 == 0 {
                                    base_t + 10_000
                                } else {
                                    base_t + 20_000
                                },
                                status: st,
                                completed_at: (st == InstanceStatus::Completed).then_some(now),
                                snoozed_until: (st == InstanceStatus::Snoozed)
                                    .then_some(now + 600_000),
                                snooze_count_delta: i32::from(st == InstanceStatus::Snoozed),
                                notes: if step % 3 == 0 {
                                    Some(format!("note-{step}-r{r}"))
                                } else {
                                    None
                                },
                                units_consumed: None,
                                created_at: base_t + 10_000,
                                updated_at: now,
                            },
                            now,
                        )
                        .unwrap();
                    if target_inst == &inst_id_1 {
                        active_answers_per_rep[r].push(w.event_id.clone());
                    }
                    w
                }
                2 => {
                    let supersedes = std::mem::take(&mut active_answers_per_rep[r]);
                    stores[r]
                        .append_local(
                            DomainEvent::OccurrenceReopened {
                                instance_id: inst_id_1.clone(),
                                reminder_id: rem_id.clone(),
                                scheduled_time: base_t + 10_000,
                                supersedes,
                                updated_at: now,
                            },
                            now,
                        )
                        .unwrap()
                }
                3 => stores[r]
                    .append_local(
                        DomainEvent::SupplySet {
                            reminder_id: rem_id.clone(),
                            pills_remaining: Some((15 + step) as f64),
                            updated_at: now,
                        },
                        now,
                    )
                    .unwrap(),
                4 => {
                    let hlc = Hlc {
                        wall_ms: now,
                        counter: step as u32,
                        device_id: format!("relay-r{r}"),
                    };
                    seal_notice_envelope(
                        &pub_b64,
                        &format!("sealed-{trial}-{step}-{r}"),
                        &hlc,
                        &DomainEvent::NoticeRecorded {
                            notice_id: notice_id.clone(),
                            user_id: "local".to_string(),
                            source_kind: SourceKind::Email,
                            source_value: "clinic@example.com".to_string(),
                            title: format!("Appointment {step}"),
                            sentence: Some("Moved to tomorrow".to_string()),
                            received_at: now,
                            external_id: Some(format!("ext-{trial}")),
                            resolution: NoticeResolution::None,
                            resolved_at: None,
                            created_at: now,
                            updated_at: now,
                        },
                    )
                    .unwrap()
                }
                5 => stores[r]
                    .append_local(
                        DomainEvent::NoticeResolved {
                            notice_id: notice_id.clone(),
                            resolution: NoticeResolution::Applied,
                            resolved_at: Some(now),
                            updated_at: now,
                        },
                        now,
                    )
                    .unwrap(),
                6 => stores[r]
                    .append_local(
                        DomainEvent::WatchedSourceUpserted {
                            source_id: ws_id.clone(),
                            user_id: "local".to_string(),
                            kind: SourceKind::Email,
                            value: "clinic@example.com".to_string(),
                            label: format!("Clinic-{step}"),
                            created_at: base_t,
                            updated_at: now,
                        },
                        now,
                    )
                    .unwrap(),
                _ => stores[r]
                    .append_local(
                        DomainEvent::LocalUserAdopted {
                            from_user_id: "local".to_string(),
                            to_user_id: "user-final".to_string(),
                        },
                        now,
                    )
                    .unwrap(),
            };
            all_wires.push(wire);
        }

        // Deliver all events in independently shuffled order with duplicates to each replica
        for store in &stores {
            let mut delivery = all_wires.clone();
            // Add random duplicates (~30%)
            let extra = (all_wires.len() / 3).max(1);
            for _ in 0..extra {
                let idx = rng.gen_range(all_wires.len());
                delivery.push(all_wires[idx].clone());
            }
            rng.shuffle(&mut delivery);
            // Split into random mini-batches
            let mut pos = 0;
            while pos < delivery.len() {
                let chunk = (rng.gen_range(4) + 1).min(delivery.len() - pos);
                let rep = store.ingest_remote(&delivery[pos..pos + chunk]).unwrap();
                assert_eq!(rep.rejected, 0);
                pos += chunk;
            }
        }

        // Compare final converged state across all 3 replicas + fresh ProjectionState::from_events
        let mut decrypted_pairs = Vec::with_capacity(all_wires.len());
        let mut seen = HashSet::new();
        for w in &all_wires {
            if seen.insert(w.event_id.clone()) {
                let ev = open_envelope(&key, w).unwrap();
                decrypted_pairs.push((w.hlc(), w.event_id.clone(), ev));
            }
        }
        rng.shuffle(&mut decrypted_pairs);
        let fresh = ProjectionState::from_events(decrypted_pairs);

        for uid in ["local", "user-final"] {
            let r0 = stores[0].list_reminders(uid, None, true).unwrap();
            let r1 = stores[1].list_reminders(uid, None, true).unwrap();
            let r2 = stores[2].list_reminders(uid, None, true).unwrap();
            let rf = fresh.list_reminders(uid, None, true);
            assert_eq!(r0, r1, "trial {trial} reminders A!=B");
            assert_eq!(r1, r2, "trial {trial} reminders B!=C");
            assert_eq!(r0, rf, "trial {trial} reminders A!=fresh");

            let i0 = stores[0]
                .list_instances(uid, None, None, None, None, None)
                .unwrap();
            let i1 = stores[1]
                .list_instances(uid, None, None, None, None, None)
                .unwrap();
            let i2 = stores[2]
                .list_instances(uid, None, None, None, None, None)
                .unwrap();
            let if_ = fresh.list_instances(uid, None, None, None, None, None);
            assert_eq!(i0, i1, "trial {trial} instances A!=B");
            assert_eq!(i1, i2, "trial {trial} instances B!=C");
            assert_eq!(i0, if_, "trial {trial} instances A!=fresh");

            let n0 = stores[0].list_notices(uid, None).unwrap();
            let n1 = stores[1].list_notices(uid, None).unwrap();
            let n2 = stores[2].list_notices(uid, None).unwrap();
            let nf = fresh.list_notices(uid, None);
            assert_eq!(n0, n1, "trial {trial} notices A!=B");
            assert_eq!(n1, n2, "trial {trial} notices B!=C");
            assert_eq!(n0, nf, "trial {trial} notices A!=fresh");

            let w0 = stores[0].list_watch_sources(uid).unwrap();
            let w1 = stores[1].list_watch_sources(uid).unwrap();
            let w2 = stores[2].list_watch_sources(uid).unwrap();
            let wf = fresh.list_watch_sources(uid);
            assert_eq!(w0, w1, "trial {trial} ws A!=B");
            assert_eq!(w1, w2, "trial {trial} ws B!=C");
            assert_eq!(w0, wf, "trial {trial} ws A!=fresh");
        }
        assert_eq!(
            stores[0].get_reminder_rxcui(&rem_id).unwrap(),
            stores[1].get_reminder_rxcui(&rem_id).unwrap()
        );
        assert_eq!(
            stores[1].get_reminder_rxcui(&rem_id).unwrap(),
            stores[2].get_reminder_rxcui(&rem_id).unwrap()
        );
    }
}

#[test]
fn ffi_event_store_deletions_and_legacy_room_shapes() {
    use taskrx_core::ffi::{
        self, FfiAnswerOccurrenceInput, FfiEventStore, TaskRxCoreError,
    };

    let rec_key = ffi::generate_recovery_key();
    assert!(ffi::validate_recovery_key(rec_key.clone()));
    assert!(!ffi::validate_recovery_key("bad".into()));
    let pub_b64 = ffi::mailbox_pubkey_for_recovery_key(rec_key.clone()).unwrap();
    assert!(!pub_b64.is_empty());

    let store = FfiEventStore::open_in_memory(rec_key, "dev-ffi".into()).unwrap();
    assert_eq!(store.mailbox_pubkey_base64().unwrap(), pub_b64);

    // Legacy JSON with Room `$type` schedule & JSON-string columns + float64 timestamps
    let legacy_json = r#"{
        "reminders": [{
            "id": "r-room-1",
            "userId": "u-local",
            "kind": "medication",
            "name": "Metformin",
            "rxcui": "6809",
            "schedule": "{\"$type\":\"DailyTimes\",\"Times\":[\"08:00:00\"]}",
            "priority": "high",
            "tags": "[\"morning\"]",
            "pillsRemaining": 14.0,
            "pillsPerDose": 1.0,
            "refillReminderDays": 5.0,
            "caregiverIds": "[]",
            "active": true,
            "createdAt": 1000.0,
            "updatedAt": 2000.0,
            "pauses": "[]",
            "overrides": "[]",
            "noticeRules": "[]"
        }],
        "instances": [{
            "id": "legacy-room-inst-1",
            "reminderId": "r-room-1",
            "userId": "u-local",
            "reminderKind": "medication",
            "scheduledTime": 1500.0,
            "status": "completed",
            "completedAt": 1550.0,
            "snoozeCount": 0.0,
            "createdAt": 1500.0,
            "updatedAt": 1550.0
        }],
        "notices": [],
        "watchSources": []
    }"#;
    let imp = store
        .import_legacy_snapshot_json(legacy_json.into(), 50_000)
        .unwrap();
    assert_eq!(imp.reminders_imported, 1);
    assert_eq!(imp.instances_imported, 1);

    let med = store.get_reminder("r-room-1".into()).unwrap().unwrap();
    assert_eq!(
        med.schedule,
        ScheduleTimes::Daily {
            times: vec!["08:00".into()]
        }
    );
    assert_eq!(med.pills_remaining, Some(14.0));
    assert_eq!(store.get_reminder_rxcui("r-room-1".into()).unwrap().as_deref(), Some("6809"));

    // Patch + SupplySet + Occurrence + Reopen + Notice + WatchSource delete via FfiEventStore
    store
        .update_reminder_patch_json(
            "r-room-1".into(),
            r#"{"dosage":{"op":"set","value":"500mg"}}"#.into(),
            60_000,
            60_000,
        )
        .unwrap();
    assert_eq!(
        store.get_reminder("r-room-1".into()).unwrap().unwrap().dosage.as_deref(),
        Some("500mg")
    );

    store
        .set_supply("r-room-1".into(), Some(20.0), 61_000, 61_000)
        .unwrap();

    let inst_id = instance_id_for("r-room-1", 70_000);
    store
        .answer_occurrence(
            FfiAnswerOccurrenceInput {
                instance_id: inst_id.clone(),
                reminder_id: "r-room-1".into(),
                user_id: "u-local".into(),
                reminder_kind: ReminderKind::Medication,
                scheduled_time: 70_000,
                status: InstanceStatus::Completed,
                completed_at: Some(70_500),
                snoozed_until: None,
                snooze_count_delta: 0,
                notes: Some("ok".into()),
                units_consumed: None,
                created_at: 70_000,
                updated_at: 70_500,
            },
            70_500,
        )
        .unwrap();
    assert_eq!(
        store.get_reminder("r-room-1".into()).unwrap().unwrap().pills_remaining,
        Some(19.0)
    );
    store.reopen_occurrence(inst_id.clone(), 71_000, 71_000).unwrap();
    assert_eq!(
        store.get_instance(inst_id).unwrap().unwrap().status,
        InstanceStatus::Pending
    );
    assert_eq!(
        store.get_reminder("r-room-1".into()).unwrap().unwrap().pills_remaining,
        Some(20.0)
    );

    // Notice record + resolve + delete
    store
        .record_notice(
            Notice {
                id: "n-del".into(),
                user_id: "u-local".into(),
                source_kind: SourceKind::Email,
                source_value: "a@b.com".into(),
                title: "Title".into(),
                sentence: None,
                received_at: 1000,
                external_id: Some("ext-del".into()),
                resolution: NoticeResolution::None,
                resolved_at: None,
                created_at: 1000,
                updated_at: 1000,
            },
            72_000,
        )
        .unwrap();
    store
        .resolve_notice("n-del".into(), NoticeResolution::Dismissed, Some(72_500), 72_500, 72_500)
        .unwrap();
    assert_eq!(
        store.get_notice("n-del".into()).unwrap().unwrap().resolution,
        NoticeResolution::Dismissed
    );
    store.delete_notice("n-del".into(), 73_000, 73_000).unwrap();
    assert!(store.get_notice("n-del".into()).unwrap().is_none());
    assert!(store
        .find_notice_by_external_id("u-local".into(), "ext-del".into())
        .unwrap()
        .is_none());

    // WatchedSource upsert + delete
    store
        .upsert_watch_source(
            WatchedSource {
                id: "ws-del".into(),
                user_id: "u-local".into(),
                kind: SourceKind::Email,
                value: "watch@b.com".into(),
                label: "Watch".into(),
                created_at: 1000,
                updated_at: 1000,
            },
            74_000,
        )
        .unwrap();
    assert_eq!(
        store.watched_emails("u-local".into()).unwrap(),
        vec!["watch@b.com".to_string()]
    );
    store.delete_watch_source("ws-del".into(), 75_000, 75_000).unwrap();
    assert!(store.get_watch_source("ws-del".into()).unwrap().is_none());
    assert!(store.watched_emails("u-local".into()).unwrap().is_empty());

    // Sealed notice via FFI helper
    let sealed_json = ffi::seal_notice_envelope_json(
        pub_b64,
        "sealed-ffi-1".into(),
        76_000,
        0,
        "relay".into(),
        r#"{"type":"noticeRecorded","noticeId":"n-sealed","userId":"u-local","sourceKind":"email","sourceValue":"rx@b.com","title":"Ready","receivedAt":76000,"createdAt":76000,"updatedAt":76000}"#.into(),
    )
    .unwrap();
    let ing = store
        .ingest_remote_events_json(format!("[{sealed_json}]"))
        .unwrap();
    assert_eq!(ing.accepted, 1);
    assert!(store.get_notice("n-sealed".into()).unwrap().is_some());

    // Error variants map cleanly to TaskRxCoreError
    assert!(matches!(
        FfiEventStore::open_in_memory("invalid-key".into(), "dev".into()),
        Err(TaskRxCoreError::InvalidArgument { .. })
    ));
    assert!(matches!(
        store.append_events_json("{bad".into(), 0),
        Err(TaskRxCoreError::InvalidJson { .. })
    ));
    assert!(matches!(
        store.append_events_json(r#"[{"type":"unknown"}]"#.into(), 0),
        Err(TaskRxCoreError::Rejected { .. })
    ));

    // FfiEventStore::answer_occurrence with explicit variable units_consumed + reopen refund
    let inst_var = instance_id_for("r-room-1", 80_000);
    store
        .answer_occurrence(
            FfiAnswerOccurrenceInput {
                instance_id: inst_var.clone(),
                reminder_id: "r-room-1".into(),
                user_id: "u-local".into(),
                reminder_kind: ReminderKind::Medication,
                scheduled_time: 80_000,
                status: InstanceStatus::Completed,
                completed_at: Some(80_500),
                snoozed_until: None,
                snooze_count_delta: 0,
                notes: None,
                units_consumed: Some(2.5),
                created_at: 80_000,
                updated_at: 80_500,
            },
            80_500,
        )
        .unwrap();
    assert_eq!(
        store.get_reminder("r-room-1".into()).unwrap().unwrap().pills_remaining,
        Some(17.5)
    );
    assert_eq!(
        store.get_instance(inst_var.clone()).unwrap().unwrap().units_consumed,
        Some(2.5)
    );
    store.reopen_occurrence(inst_var, 81_000, 81_000).unwrap();
    assert_eq!(
        store.get_reminder("r-room-1".into()).unwrap().unwrap().pills_remaining,
        Some(20.0)
    );
}

#[test]
fn variable_units_consumed_pn_counter_backward_compat_and_reanchoring() {
    let key = MasterKey::generate();
    let store_a = EventStore::open_in_memory(key.clone(), "dev-a").unwrap();
    let store_b = EventStore::open_in_memory(key, "dev-b").unwrap();

    // Backward compat: JSON without `unitsConsumed` deserializes cleanly & omits `unitsConsumed` when None
    let legacy_event_json = r#"{
        "type": "occurrenceAnswered",
        "instanceId": "inst-legacy",
        "reminderId": "med-v",
        "userId": "u1",
        "reminderKind": "medication",
        "scheduledTime": 5000,
        "status": "completed",
        "completedAt": 5100,
        "snoozeCountDelta": 0,
        "createdAt": 5000,
        "updatedAt": 5100
    }"#;
    let parsed_event: DomainEvent = serde_json::from_str(legacy_event_json).unwrap();
    let serialized = serde_json::to_string(&parsed_event).unwrap();
    assert!(!serialized.contains("unitsConsumed"));

    let legacy_inst_json = r#"{
        "id": "li-1",
        "reminderId": "med-v",
        "userId": "u1",
        "reminderKind": "medication",
        "scheduledTime": 5000,
        "status": "completed",
        "createdAt": 5000,
        "updatedAt": 5100
    }"#;
    let parsed_inst: LegacyInstance = serde_json::from_str(legacy_inst_json).unwrap();
    assert_eq!(parsed_inst.units_consumed, None);

    // Create medication with 20.0 pills, 1.0 per dose
    let created = store_a
        .append_local(
            DomainEvent::ReminderCreated {
                reminder_id: "med-v".into(),
                user_id: "u1".into(),
                profile_id: default_profile_id(),
                kind: ReminderKind::Medication,
                name: "Prednisone".into(),
                rxcui: None,
                dosage: Some("5mg".into()),
                instructions: None,
                schedule: ScheduleTimes::Daily {
                    times: vec!["09:00".into()],
                },
                timezone_policy: taskrx_core::domain::TimezonePolicy::FollowLocalClock,
                priority: Priority::Normal,
                tags: vec![],
                pills_remaining: Some(20.0),
                pills_per_dose: Some(1.0),
                refill_reminder_days: Some(7),
                caregiver_ids: vec![],
                active: true,
                pauses: vec![],
                overrides: vec![],
                notice_rules: vec![],
                created_at: 1_000,
                updated_at: 1_000,
            },
            1_000,
        )
        .unwrap();

    // Mixed legacy (None) + explicit variable (Some(2.5)) + ChangeCompletedTime preserving 2.5
    let i_legacy = instance_id_for("med-v", 10_000);
    let i_var = instance_id_for("med-v", 20_000);
    let w1 = store_a
        .answer_occurrence(
            AnswerOccurrenceInput {
                instance_id: i_legacy.clone(),
                reminder_id: "med-v".into(),
                user_id: "u1".into(),
                reminder_kind: ReminderKind::Medication,
                scheduled_time: 10_000,
                status: InstanceStatus::Completed,
                completed_at: Some(10_100),
                snoozed_until: None,
                snooze_count_delta: 0,
                notes: None,
                units_consumed: None,
                created_at: 10_000,
                updated_at: 10_100,
            },
            10_100,
        )
        .unwrap();
    let w2 = store_a
        .answer_occurrence(
            AnswerOccurrenceInput {
                instance_id: i_var.clone(),
                reminder_id: "med-v".into(),
                user_id: "u1".into(),
                reminder_kind: ReminderKind::Medication,
                scheduled_time: 20_000,
                status: InstanceStatus::Completed,
                completed_at: Some(20_100),
                snoozed_until: None,
                snooze_count_delta: 0,
                notes: None,
                units_consumed: Some(2.5),
                created_at: 20_000,
                updated_at: 20_100,
            },
            20_100,
        )
        .unwrap();
    // ChangeCompletedTime with units_consumed: None preserves 2.5
    let w2_edit = store_a
        .answer_occurrence(
            AnswerOccurrenceInput {
                instance_id: i_var.clone(),
                reminder_id: "med-v".into(),
                user_id: "u1".into(),
                reminder_kind: ReminderKind::Medication,
                scheduled_time: 20_000,
                status: InstanceStatus::Completed,
                completed_at: Some(20_200),
                snoozed_until: None,
                snooze_count_delta: 0,
                notes: None,
                units_consumed: None,
                created_at: 20_000,
                updated_at: 20_200,
            },
            20_200,
        )
        .unwrap();

    // Update pills_per_dose to 2.0: legacy (None) uses 2.0, frozen (2.5) stays 2.5 -> 20 - 4.5 = 15.5
    let w_patch = store_a
        .append_local(
            DomainEvent::ReminderFieldUpdated {
                reminder_id: "med-v".into(),
                patch: ReminderEventPatch {
                    pills_per_dose: PatchField::Set(2.0),
                    ..Default::default()
                },
                updated_at: 21_000,
            },
            21_000,
        )
        .unwrap();

    assert_eq!(
        store_a.get_reminder("med-v").unwrap().unwrap().pills_remaining,
        Some(15.5)
    );
    assert_eq!(
        store_a.get_instance(&i_var).unwrap().unwrap().units_consumed,
        Some(2.5)
    );

    // SupplySet re-anchoring to 0.3, followed by three 0.1 completions -> exact 0.0 (float dust cleaned)
    let w_supply = store_a
        .append_local(
            DomainEvent::SupplySet {
                reminder_id: "med-v".into(),
                pills_remaining: Some(0.3),
                updated_at: 30_000,
            },
            30_000,
        )
        .unwrap();
    let mut post_wires = Vec::new();
    let mut post_inst_ids = Vec::new();
    for k in 0..3_i64 {
        let sched = 40_000 + k * 1_000;
        let iid = instance_id_for("med-v", sched);
        post_inst_ids.push(iid.clone());
        post_wires.push(
            store_a
                .answer_occurrence(
                    AnswerOccurrenceInput {
                        instance_id: iid,
                        reminder_id: "med-v".into(),
                        user_id: "u1".into(),
                        reminder_kind: ReminderKind::Medication,
                        scheduled_time: sched,
                        status: InstanceStatus::Completed,
                        completed_at: Some(sched + 50),
                        snoozed_until: None,
                        snooze_count_delta: 0,
                        notes: None,
                        units_consumed: Some(0.1),
                        created_at: sched,
                        updated_at: sched + 50,
                    },
                    sched + 50,
                )
                .unwrap(),
        );
    }
    assert_eq!(
        store_a.get_reminder("med-v").unwrap().unwrap().pills_remaining,
        Some(0.0)
    );

    // Reopening pre-anchor i_var must NOT alter post-anchor supply (stays 0.0)
    let w_reopen_pre = store_a.reopen_occurrence(&i_var, 50_000, 50_000).unwrap();
    assert_eq!(
        store_a.get_reminder("med-v").unwrap().unwrap().pills_remaining,
        Some(0.0)
    );

    // Reopening post-anchor inst_ids[0] refunds exact 0.1
    let w_reopen_post = store_a
        .reopen_occurrence(&post_inst_ids[0], 51_000, 51_000)
        .unwrap();
    assert_eq!(
        store_a.get_reminder("med-v").unwrap().unwrap().pills_remaining,
        Some(0.1)
    );

    // Replicate in shuffled order to store_b and confirm identical convergence
    let mut all = vec![created, w1, w2, w2_edit, w_patch, w_supply, w_reopen_pre, w_reopen_post];
    all.extend(post_wires);
    all.reverse();
    store_b.ingest_remote(&all).unwrap();
    assert_eq!(
        store_a.get_reminder("med-v").unwrap(),
        store_b.get_reminder("med-v").unwrap()
    );
    assert_eq!(
        store_a.list_instances("u1", Some("med-v"), None, None, None, None).unwrap(),
        store_b.list_instances("u1", Some("med-v"), None, None, None, None).unwrap()
    );
}

#[test]
fn forward_compat_unknown_events_and_schedules_over_e2ee_v1() {
    use chacha20poly1305::aead::{Aead, Payload};
    use chacha20poly1305::{ChaCha20Poly1305, KeyInit, Nonce};
    use taskrx_core::events::crypto::event_aad;

    let encrypt_raw_e2ee = |key: &MasterKey, event_id: &str, hlc: &Hlc, json_str: &str| -> WireEvent {
        let aead_key = key.event_aead_key();
        let cipher = ChaCha20Poly1305::new((&aead_key).into());
        let nonce_bytes = [7u8; 12];
        let aad = event_aad(event_id, hlc.wall_ms, hlc.counter, &hlc.device_id);
        let ct = cipher
            .encrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: json_str.as_bytes(),
                    aad: &aad,
                },
            )
            .unwrap();
        WireEvent {
            event_id: event_id.to_string(),
            hlc_wall_ms: hlc.wall_ms,
            hlc_counter: hlc.counter,
            device_id: hlc.device_id.clone(),
            server_seq: Some(42),
            kind: taskrx_core::events::crypto::EVENT_KIND_E2EE_V1.to_string(),
            nonce: BASE64.encode(nonce_bytes),
            ciphertext: BASE64.encode(ct),
        }
    };

    let tmp = std::env::temp_dir().join(format!(
        "taskrx_forward_compat_{}.sqlite3",
        uuid::Uuid::new_v4()
    ));
    let key = MasterKey::generate();
    let hlc1 = Hlc {
        wall_ms: 10_000,
        counter: 0,
        device_id: "future-dev".into(),
    };
    let hlc2 = Hlc {
        wall_ms: 11_000,
        counter: 0,
        device_id: "future-dev".into(),
    };
    let hlc3 = Hlc {
        wall_ms: 12_000,
        counter: 0,
        device_id: "future-dev".into(),
    };

    // Strict ScheduleTimes parsing rejects unknown variants and malformed known variants
    let future_sched_json = r#"{"type":"futureCadence","anchorDate":"2026-08-01","times":["09:00"]}"#;
    assert!(serde_json::from_str::<ScheduleTimes>(future_sched_json).is_err());
    let malformed_cycle_json = r#"{"type":"cycle","onDays":21,"offDays":7,"anchorDate":"2026-08-01","times":["09:00"]}"#;
    assert!(serde_json::from_str::<ScheduleTimes>(malformed_cycle_json).is_err());

    let unknown_event_wire = encrypt_raw_e2ee(
        &key,
        "evt-future-profile",
        &hlc1,
        r#"{"type":"profileCreated","profileId":"prof-2","name":"Child"}"#,
    );
    assert_eq!(
        open_envelope(&key, &unknown_event_wire).unwrap(),
        DomainEvent::Unknown
    );

    let future_created_wire = encrypt_raw_e2ee(
        &key,
        "evt-future-sched-create",
        &hlc2,
        r#"{"type":"reminderCreated","reminderId":"rem-cyc","userId":"u1","kind":"medication","name":"Pill","schedule":{"type":"futureCadence","cadence":[21,7]},"priority":"normal","createdAt":11000,"updatedAt":11000}"#,
    );
    let mut future_patch_wire = encrypt_raw_e2ee(
        &key,
        "evt-future-sched-patch",
        &hlc3,
        r#"{"type":"reminderFieldUpdated","reminderId":"rem-cyc","patch":{"schedule":{"type":"futureTaper","stages":[]}},"updatedAt":12000}"#,
    );
    future_patch_wire.server_seq = Some(43);

    // sealed_notice_v1 carrying non-NoticeRecorded payloads must still be rejected
    let sealed_bad_rem = seal_notice_envelope(
        &key.mailbox_pubkey_base64(),
        "evt-sealed-rem",
        &hlc1,
        &sample_med_event("rem-x", "u1", Some(10.0)),
    )
    .unwrap();

    // Local writes reject DomainEvent::Unknown
    assert!(key.encrypt_event("e-unk", &hlc1, &DomainEvent::Unknown).is_err());
    assert!(
        seal_notice_envelope(
            &key.mailbox_pubkey_base64(),
            "e-unk-s",
            &hlc1,
            &DomainEvent::Unknown
        )
        .is_err()
    );

    {
        let store = EventStore::open(&tmp, key.clone(), "dev-p1").unwrap();
        assert!(store.append_local(DomainEvent::Unknown, 1_000).is_err());
        assert!(
            store
                .append_local_batch(vec![DomainEvent::Unknown], 1_000)
                .is_err()
        );

        let report = store
            .ingest_remote(&[
                unknown_event_wire,
                future_created_wire,
                future_patch_wire,
                sealed_bad_rem,
            ])
            .unwrap();
        assert_eq!(report.accepted, 3);
        assert_eq!(report.rejected, 1);
        assert_eq!(report.highest_server_seq, Some(43));
        store
            .set_last_server_seq(report.highest_server_seq.unwrap())
            .unwrap();

        let rem = store.get_reminder("rem-cyc").unwrap().unwrap();
        assert_eq!(rem.schedule, ScheduleTimes::None);
    }

    // Reopening persisted SQLite WAL DB cleanly opens unknown stored events without error
    {
        let reopened = EventStore::open(&tmp, key, "dev-p1").unwrap();
        assert_eq!(reopened.last_server_seq().unwrap(), Some(43));
        let rem = reopened.get_reminder("rem-cyc").unwrap().unwrap();
        assert_eq!(rem.schedule, ScheduleTimes::None);
    }

    let _ = std::fs::remove_file(&tmp);
    let _ = std::fs::remove_file(format!("{}-wal", tmp.display()));
    let _ = std::fs::remove_file(format!("{}-shm", tmp.display()));
}

#[test]
fn cycle_and_phased_e2ee_roundtrip_legacy_import_and_wal_reopen() {
    use taskrx_core::domain::PhaseRule;

    let tmp = std::env::temp_dir().join(format!(
        "taskrx_p2_regimens_{}.sqlite3",
        uuid::Uuid::new_v4()
    ));
    let key = MasterKey::generate();

    let cycle_sched = ScheduleTimes::Cycle {
        anchor_date: "2026-08-01".into(),
        active_days: 21,
        off_days: 7,
        times: vec!["09:00".into()],
        dose_units: Some(1.5),
    };
    let phased_sched = ScheduleTimes::Phased {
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
                times: vec!["09:00".into(), "21:00".into()],
                dose_units: Some(1.0),
            },
        ],
    };

    {
        let store = EventStore::open(&tmp, key.clone(), "dev-a").unwrap();
        let cycle_created = DomainEvent::ReminderCreated {
            reminder_id: "rem-cycle".into(),
            user_id: "u1".into(),
            profile_id: default_profile_id(),
            kind: ReminderKind::Medication,
            name: "CycleMed".into(),
            rxcui: None,
            dosage: Some("10mg".into()),
            instructions: None,
            schedule: cycle_sched.clone(),
            timezone_policy: taskrx_core::domain::TimezonePolicy::FollowLocalClock,
            priority: Priority::Normal,
            tags: vec![],
            pills_remaining: Some(30.0),
            pills_per_dose: None,
            refill_reminder_days: Some(7),
            caregiver_ids: vec![],
            active: true,
            pauses: vec![],
            overrides: vec![],
            notice_rules: vec![],
            created_at: 10_000,
            updated_at: 10_000,
        };
        store.append_local(cycle_created, 10_000).unwrap();

        let phased_created = DomainEvent::ReminderCreated {
            reminder_id: "rem-phased".into(),
            user_id: "u1".into(),
            profile_id: default_profile_id(),
            kind: ReminderKind::Medication,
            name: "Prednisone".into(),
            rxcui: None,
            dosage: Some("5mg".into()),
            instructions: None,
            schedule: ScheduleTimes::Daily {
                times: vec!["09:00".into()],
            },
            timezone_policy: taskrx_core::domain::TimezonePolicy::FollowLocalClock,
            priority: Priority::Normal,
            tags: vec![],
            pills_remaining: Some(25.0),
            pills_per_dose: None,
            refill_reminder_days: Some(7),
            caregiver_ids: vec![],
            active: true,
            pauses: vec![],
            overrides: vec![],
            notice_rules: vec![],
            created_at: 11_000,
            updated_at: 11_000,
        };
        store.append_local(phased_created, 11_000).unwrap();
        store
            .append_local(
                DomainEvent::ReminderFieldUpdated {
                    reminder_id: "rem-phased".into(),
                    patch: ReminderEventPatch {
                        schedule: Some(phased_sched.clone()),
                        ..Default::default()
                    },
                    updated_at: 12_000,
                },
                12_000,
            )
            .unwrap();

        // Legacy Convex-format snapshot import (float64 day counts + unpadded "9:00")
        let legacy_json = serde_json::json!({
            "reminders": [
                {
                    "id": "leg-cycle",
                    "userId": "u1",
                    "kind": "medication",
                    "name": "LegacyCycle",
                    "schedule": {
                        "type": "cycle",
                        "anchorDate": "2026-08-01",
                        "activeDays": 21.0,
                        "offDays": 7.0,
                        "times": ["9:00"],
                        "doseUnits": 2.0
                    },
                    "priority": "normal",
                    "active": true,
                    "createdAt": 13000.0,
                    "updatedAt": 13000.0
                },
                {
                    "id": "leg-phased",
                    "userId": "u1",
                    "kind": "medication",
                    "name": "LegacyPhased",
                    "schedule": {
                        "type": "phased",
                        "anchorDate": "2026-08-01",
                        "phases": [
                            { "durationDays": 5.0, "times": ["9:00"], "doseUnits": 3.0 },
                            { "durationDays": 2.0 },
                            { "durationDays": 5.0, "times": ["8:30"], "doseUnits": 1.0 }
                        ]
                    },
                    "priority": "normal",
                    "active": true,
                    "createdAt": 14000.0,
                    "updatedAt": 14000.0
                }
            ]
        });
        let snapshot: LegacySnapshot = serde_json::from_value(legacy_json).unwrap();
        let report = store.import_legacy_snapshot(&snapshot, 15_000).unwrap();
        assert_eq!(report.reminders_imported, 2);

        // Replicate encrypted wire events to a fresh store
        let wires = store.pending_events().unwrap();
        let store_b = EventStore::open_in_memory(key.clone(), "dev-b").unwrap();
        let ingest = store_b.ingest_remote(&wires).unwrap();
        assert_eq!(ingest.accepted, 5);
        assert_eq!(ingest.rejected, 0);
        assert_eq!(
            store_b.get_reminder("rem-cycle").unwrap().unwrap().schedule,
            cycle_sched
        );
        assert_eq!(
            store_b.get_reminder("rem-phased").unwrap().unwrap().schedule,
            phased_sched
        );
    }

    // Reopen persisted SQLite WAL DB cleanly
    {
        let reopened = EventStore::open(&tmp, key, "dev-a").unwrap();
        assert_eq!(
            reopened.get_reminder("rem-cycle").unwrap().unwrap().schedule,
            cycle_sched
        );
        assert_eq!(
            reopened.get_reminder("rem-phased").unwrap().unwrap().schedule,
            phased_sched
        );
        assert_eq!(
            reopened.get_reminder("leg-cycle").unwrap().unwrap().schedule,
            ScheduleTimes::Cycle {
                anchor_date: "2026-08-01".into(),
                active_days: 21,
                off_days: 7,
                times: vec!["09:00".into()],
                dose_units: Some(2.0),
            }
        );
        assert_eq!(
            reopened.get_reminder("leg-phased").unwrap().unwrap().schedule,
            ScheduleTimes::Phased {
                anchor_date: "2026-08-01".into(),
                phases: vec![
                    PhaseRule {
                        duration_days: 5,
                        times: vec!["09:00".into()],
                        dose_units: Some(3.0),
                    },
                    PhaseRule {
                        duration_days: 2,
                        times: vec![],
                        dose_units: None,
                    },
                    PhaseRule {
                        duration_days: 5,
                        times: vec!["08:30".into()],
                        dose_units: Some(1.0),
                    },
                ],
            }
        );
    }

    let _ = std::fs::remove_file(&tmp);
    let _ = std::fs::remove_file(format!("{}-wal", tmp.display()));
    let _ = std::fs::remove_file(format!("{}-shm", tmp.display()));
}

#[test]
fn multi_profile_events_crdt_adoption_and_zero_migration() {
    use taskrx_core::domain::{DEFAULT_PROFILE_ID, DEFAULT_PROFILE_NAME, normalize_profile_id};
    use taskrx_core::events::EventError;
    use taskrx_core::ffi::{FfiEventStore, TaskRxCoreError};

    let key = MasterKey::generate();
    let store_a = EventStore::open_in_memory(key.clone(), "dev-a").unwrap();
    let store_b = EventStore::open_in_memory(key.clone(), "dev-b").unwrap();

    // 1. Default synthesized "self" profile ("Me") when no ProfileUpserted exists
    let initial = store_a.list_profiles("local-u", false).unwrap();
    assert_eq!(
        initial,
        vec![Profile {
            id: DEFAULT_PROFILE_ID.to_string(),
            user_id: "local-u".to_string(),
            name: DEFAULT_PROFILE_NAME.to_string(),
            active: true,
            created_at: 0,
            updated_at: 0,
        }]
    );
    assert_eq!(
        store_a.get_profile("local-u", "self").unwrap(),
        Some(initial[0].clone())
    );
    assert_eq!(store_a.get_profile("local-u", "").unwrap(), None);

    // 2. Zero-migration: legacy ReminderCreated JSON without `profileId` & LegacyReminder without `profileId`
    let pre_p3_event_json = r#"{
        "type": "reminderCreated",
        "reminderId": "rem-pre-p3",
        "userId": "local-u",
        "kind": "medication",
        "name": "Aspirin",
        "schedule": {"type": "daily", "times": ["08:00"]},
        "priority": "normal",
        "createdAt": 1000,
        "updatedAt": 1000
    }"#;
    let parsed_ev: DomainEvent = serde_json::from_str(pre_p3_event_json).unwrap();
    let w_pre = store_a.append_local(parsed_ev, 1_000).unwrap();
    assert_eq!(
        store_a.get_reminder("rem-pre-p3").unwrap().unwrap().profile_id,
        "self"
    );

    let legacy_snap: LegacySnapshot = serde_json::from_str(
        r#"{
            "reminders": [{
                "id": "rem-legacy-no-prof",
                "userId": "local-u",
                "kind": "task",
                "name": "Legacy Task",
                "schedule": {"type": "none"},
                "priority": "normal",
                "createdAt": 1100,
                "updatedAt": 1100
            }]
        }"#,
    )
    .unwrap();
    store_a.import_legacy_snapshot(&legacy_snap, 1_100).unwrap();
    assert_eq!(
        store_a
            .get_reminder("rem-legacy-no-prof")
            .unwrap()
            .unwrap()
            .profile_id,
        "self"
    );

    // 3. Profile validation: reject empty id/name & archiving "self"
    assert!(matches!(
        store_a.upsert_profile(
            &Profile {
                id: "   ".into(),
                user_id: "local-u".into(),
                name: "Mom".into(),
                active: true,
                created_at: 2_000,
                updated_at: 2_000,
            },
            2_000,
        ),
        Err(EventError::InvalidArgument(_))
    ));
    assert!(matches!(
        store_a.upsert_profile(
            &Profile {
                id: "mom".into(),
                user_id: "local-u".into(),
                name: "  \t ".into(),
                active: true,
                created_at: 2_000,
                updated_at: 2_000,
            },
            2_000,
        ),
        Err(EventError::InvalidArgument(_))
    ));
    assert!(matches!(
        store_a.archive_profile("self", 2_000, 2_000),
        Err(EventError::InvalidState(_))
    ));

    // 4. Upsert profiles + rename self + archive + re-upsert + out-of-order CRDT convergence
    let w_self = store_a
        .upsert_profile(
            &Profile {
                id: "self".into(),
                user_id: "local-u".into(),
                name: "Alex".into(),
                active: true,
                created_at: 2_000,
                updated_at: 2_000,
            },
            2_000,
        )
        .unwrap();
    let w_zoe = store_a
        .upsert_profile(
            &Profile {
                id: "zoe".into(),
                user_id: "local-u".into(),
                name: "zoe".into(),
                active: true,
                created_at: 2_100,
                updated_at: 2_100,
            },
            2_100,
        )
        .unwrap();
    let w_mom = store_a
        .upsert_profile(
            &Profile {
                id: "mom".into(),
                user_id: "local-u".into(),
                name: "Mom".into(),
                active: true,
                created_at: 2_200,
                updated_at: 2_200,
            },
            2_200,
        )
        .unwrap();
    let w_mom_arch = store_a.archive_profile("mom", 2_300, 2_300).unwrap();

    // Ordering: "self" first, then case-insensitive (name.to_lowercase(), id)
    let active_a = store_a.list_profiles("local-u", false).unwrap();
    assert_eq!(
        active_a.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        vec!["self", "zoe"]
    );
    let all_a = store_a.list_profiles("local-u", true).unwrap();
    assert_eq!(
        all_a.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        vec!["self", "mom", "zoe"]
    );
    assert!(!all_a[1].active);

    // Rogue remote ProfileArchived("self") cannot archive or deactivate "self"
    let rogue_self_arch = store_b
        .append_local(
            DomainEvent::ProfileArchived {
                profile_id: "self".into(),
                archived_at: 9_000,
            },
            9_000,
        )
        .unwrap();

    // Deliver to store_b in reverse order (archive BEFORE upsert!)
    let mut rev_wires = vec![
        w_mom_arch.clone(),
        w_mom.clone(),
        w_zoe.clone(),
        w_self.clone(),
        w_pre,
    ];
    rev_wires.reverse();
    store_b.ingest_remote(&rev_wires).unwrap();
    store_a.ingest_remote(&[rogue_self_arch]).unwrap();

    assert_eq!(
        store_a.list_profiles("local-u", true).unwrap(),
        store_b.list_profiles("local-u", true).unwrap()
    );
    assert!(store_b.get_profile("local-u", "self").unwrap().unwrap().active);

    // Create reminders for "mom" and "zoe", then adopt local user -> cloud user
    let w_mom_med = store_a
        .append_local(
            DomainEvent::ReminderCreated {
                reminder_id: "rem-mom".into(),
                user_id: "local-u".into(),
                profile_id: " mom ".into(),
                kind: ReminderKind::Medication,
                name: "Lisinopril".into(),
                rxcui: None,
                dosage: None,
                instructions: None,
                schedule: ScheduleTimes::Daily {
                    times: vec!["09:00".into()],
                },
                timezone_policy: taskrx_core::domain::TimezonePolicy::FollowLocalClock,
                priority: Priority::Normal,
                tags: vec![],
                pills_remaining: Some(30.0),
                pills_per_dose: Some(1.0),
                refill_reminder_days: Some(7),
                caregiver_ids: vec![],
                active: true,
                pauses: vec![],
                overrides: vec![],
                notice_rules: vec![],
                created_at: 3_000,
                updated_at: 3_000,
            },
            3_000,
        )
        .unwrap();
    let w_adopt = store_a
        .append_local(
            DomainEvent::LocalUserAdopted {
                from_user_id: "local-u".into(),
                to_user_id: "acct-1".into(),
            },
            4_000,
        )
        .unwrap();
    store_b.ingest_remote(&[w_adopt, w_mom_med]).unwrap();

    assert_eq!(
        store_a.list_profiles("acct-1", true).unwrap(),
        store_b.list_profiles("acct-1", true).unwrap()
    );
    assert_eq!(
        store_a
            .list_profiles("acct-1", true)
            .unwrap()
            .into_iter()
            .map(|p| (p.id, p.user_id, p.name, p.active))
            .collect::<Vec<_>>(),
        vec![
            ("self".into(), "acct-1".into(), "Alex".into(), true),
            ("mom".into(), "acct-1".into(), "Mom".into(), false),
            ("zoe".into(), "acct-1".into(), "zoe".into(), true),
        ]
    );
    assert_eq!(
        store_a
            .list_reminders_for_profile("acct-1", Some("mom"), None, true)
            .unwrap()
            .iter()
            .map(|r| (r.id.as_str(), r.profile_id.as_str()))
            .collect::<Vec<_>>(),
        vec![("rem-mom", "mom")]
    );
    assert_eq!(
        store_a
            .list_reminders_for_profile("acct-1", Some("self"), None, true)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        store_a
            .list_reminders_for_profile("acct-1", None, None, true)
            .unwrap()
            .len(),
        3
    );

    // Patching a reminder does not mutate profile_id (immutable ownership invariant, ADR 0023)
    store_a
        .append_local(
            DomainEvent::ReminderFieldUpdated {
                reminder_id: "rem-mom".into(),
                patch: ReminderEventPatch {
                    name: Some("Lisinopril XL".into()),
                    ..Default::default()
                },
                updated_at: 5_000,
            },
            5_000,
        )
        .unwrap();
    let updated_mom = store_a.get_reminder("rem-mom").unwrap().unwrap();
    assert_eq!(updated_mom.name, "Lisinopril XL");
    assert_eq!(updated_mom.profile_id, "mom");

    // Re-upserting an archived profile restores active = true via LWW
    let w_mom_reopen = store_b
        .upsert_profile(
            &Profile {
                id: "mom".into(),
                user_id: "acct-1".into(),
                name: "Mom".into(),
                active: true,
                created_at: 6_000,
                updated_at: 6_000,
            },
            6_000,
        )
        .unwrap();
    store_a.ingest_remote(&[w_mom_reopen]).unwrap();
    assert!(store_a.get_profile("acct-1", "mom").unwrap().unwrap().active);

    // Instance ID remains pure UUIDv5 of reminderId@scheduledTime regardless of profile
    let ns = uuid::Uuid::parse_str(taskrx_core::domain::instance_id::INSTANCE_ID_NAMESPACE).unwrap();
    let expected_uuid = uuid::Uuid::new_v5(&ns, b"rem-mom@1700000000000").to_string();
    assert_eq!(instance_id_for("rem-mom", 1_700_000_000_000), expected_uuid);
    assert_eq!(normalize_profile_id(Some("  ")), "self");

    // FfiEventStore profile endpoints, WAL reopen persistence & error mapping
    let tmp_prof = std::env::temp_dir().join(format!(
        "taskrx_p3_profiles_{}.sqlite3",
        uuid::Uuid::new_v4()
    ));
    let rec_key = key.to_recovery_key();
    {
        let ffi_store =
            FfiEventStore::open(tmp_prof.to_string_lossy().into_owned(), rec_key.clone(), "dev-ffi".into())
                .unwrap();
        ffi_store
            .upsert_profile(
                Profile {
                    id: "kid".into(),
                    user_id: "u1".into(),
                    name: "Leo".into(),
                    active: true,
                    created_at: 100,
                    updated_at: 100,
                },
                100,
            )
            .unwrap();
        assert_eq!(
            ffi_store
                .list_profiles("u1".into(), false)
                .unwrap()
                .into_iter()
                .map(|p| p.id)
                .collect::<Vec<_>>(),
            vec!["self", "kid"]
        );
        assert_eq!(
            ffi_store
                .get_profile("u1".into(), "kid".into())
                .unwrap()
                .map(|p| p.name),
            Some("Leo".into())
        );
        assert!(matches!(
            ffi_store.archive_profile("self".into(), 200, 200),
            Err(TaskRxCoreError::Rejected { .. })
        ));
        assert!(matches!(
            ffi_store.upsert_profile(
                Profile {
                    id: "".into(),
                    user_id: "u1".into(),
                    name: "Bad".into(),
                    active: true,
                    created_at: 200,
                    updated_at: 200,
                },
                200,
            ),
            Err(TaskRxCoreError::InvalidArgument { .. })
        ));
        ffi_store
            .create_reminder(
                Reminder {
                    id: "r-kid".into(),
                    user_id: "u1".into(),
                    profile_id: "kid".into(),
                    kind: ReminderKind::Medication,
                    name: "Amoxicillin".into(),
                    dosage: Some("250mg".into()),
                    instructions: None,
                    schedule: ScheduleTimes::Daily {
                        times: vec!["08:00".into()],
                    },
                    timezone_policy: taskrx_core::domain::TimezonePolicy::FollowLocalClock,
                    priority: Priority::Normal,
                    tags: vec![],
                    pills_remaining: Some(14.0),
                    pills_per_dose: Some(1.0),
                    refill_reminder_days: Some(3),
                    caregiver_ids: vec![],
                    active: true,
                    created_at: 250,
                    updated_at: 250,
                    pauses: vec![],
                    overrides: vec![],
                    notice_rules: vec![],
                },
                None,
                250,
            )
            .unwrap();
        assert_eq!(
            ffi_store
                .list_reminders_for_profile("u1".into(), Some("kid".into()), None, false)
                .unwrap()
                .len(),
            1
        );
        ffi_store.archive_profile("kid".into(), 300, 300).unwrap();
        assert_eq!(ffi_store.list_profiles("u1".into(), false).unwrap().len(), 1);
        assert_eq!(ffi_store.list_profiles("u1".into(), true).unwrap().len(), 2);
    }
    {
        let reopened =
            FfiEventStore::open(tmp_prof.to_string_lossy().into_owned(), rec_key, "dev-ffi".into())
                .unwrap();
        assert_eq!(reopened.list_profiles("u1".into(), false).unwrap().len(), 1);
        let all = reopened.list_profiles("u1".into(), true).unwrap();
        assert_eq!(all.len(), 2);
        assert!(!all[1].active);
        assert_eq!(
            reopened
                .list_reminders_for_profile("u1".into(), Some("kid".into()), None, true)
                .unwrap()[0]
                .profile_id,
            "kid"
        );
    }

    let _ = std::fs::remove_file(&tmp_prof);
    let _ = std::fs::remove_file(format!("{}-wal", tmp_prof.display()));
    let _ = std::fs::remove_file(format!("{}-shm", tmp_prof.display()));
}

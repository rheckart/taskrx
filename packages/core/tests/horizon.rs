use jiff::Timestamp;
use jiff::tz::TimeZone;
use taskrx_core::domain::{Priority, Reminder, ReminderKind, ScheduleTimes, default_profile_id};
use taskrx_core::schedule::{select_medication_horizon, select_task_horizon};

fn ms(iso: &str) -> i64 {
    iso.parse::<Timestamp>().unwrap().as_millisecond()
}

fn item(id: &str, kind: ReminderKind, schedule: ScheduleTimes, active: bool) -> Reminder {
    Reminder {
        id: id.into(),
        user_id: "user-1".into(),
        profile_id: default_profile_id(),
        kind,
        name: format!("Item {id}"),
        dosage: (kind == ReminderKind::Medication).then(|| "10mg".into()),
        instructions: None,
        schedule,
        timezone_policy: taskrx_core::domain::TimezonePolicy::FollowLocalClock,
        priority: Priority::Normal,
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

#[test]
fn medication_and_task_horizons_isolate_bounds_and_order() {
    let noon = ms("2026-07-26T12:00:00Z");
    let tz = TimeZone::UTC;

    let med = item(
        "m1",
        ReminderKind::Medication,
        ScheduleTimes::Daily {
            times: vec!["09:00".into()],
        },
        true,
    );
    assert!(select_medication_horizon(std::slice::from_ref(&med), noon, 0, &tz).is_empty());
    assert!(select_medication_horizon(std::slice::from_ref(&med), noon, -5, &tz).is_empty());
    assert!(select_medication_horizon(&[], noon, 64, &tz).is_empty());

    let mut tasks: Vec<Reminder> = (0..12)
        .map(|i| {
            item(
                &format!("t-{i}"),
                ReminderKind::Task,
                ScheduleTimes::Daily {
                    times: vec!["13:00".into()],
                },
                true,
            )
        })
        .collect();
    let insulin = item(
        "insulin",
        ReminderKind::Medication,
        ScheduleTimes::Daily {
            times: vec!["21:00".into()],
        },
        true,
    );
    tasks.push(insulin);

    let med_only = select_medication_horizon(&tasks, noon, 1, &tz);
    assert_eq!(med_only.iter().map(|o| o.reminder_id.as_str()).collect::<Vec<_>>(), vec!["insulin"]);

    let task_cap = select_task_horizon(&tasks, noon, 32, &tz);
    assert_eq!(task_cap.len(), 32);
    assert!(task_cap.iter().all(|o| o.reminder_id.starts_with("t-")));

    let alpha = item(
        "alpha",
        ReminderKind::Medication,
        ScheduleTimes::Daily {
            times: vec!["15:00".into()],
        },
        true,
    );
    let bravo = item(
        "bravo",
        ReminderKind::Medication,
        ScheduleTimes::Daily {
            times: vec!["15:00".into()],
        },
        true,
    );
    let fwd = select_medication_horizon(&[alpha.clone(), bravo.clone()], noon, 2, &tz);
    let rev = select_medication_horizon(&[bravo, alpha], noon, 2, &tz);
    assert_eq!(fwd.iter().map(|o| o.reminder_id.as_str()).collect::<Vec<_>>(), vec!["alpha", "bravo"]);
    assert_eq!(rev.iter().map(|o| o.reminder_id.as_str()).collect::<Vec<_>>(), vec!["alpha", "bravo"]);

    let once_task = item("once", ReminderKind::Task, ScheduleTimes::Once { at: ms("2026-07-31T14:00:00Z") }, true);
    let backlog = item("backlog", ReminderKind::Task, ScheduleTimes::None, true);
    let inactive = item(
        "off",
        ReminderKind::Task,
        ScheduleTimes::Daily {
            times: vec!["14:00".into()],
        },
        false,
    );
    let t_res = select_task_horizon(&[once_task, backlog, inactive], noon, 4, &tz);
    assert_eq!(t_res.len(), 1);
    assert_eq!(t_res[0].fire_at, ms("2026-07-31T14:00:00Z"));
}

use jiff::tz::TimeZone;
use taskrx_core::adherence::{ADHERENCE_PERIOD_DAYS, AdherenceStats, adherence_period, compute_adherence};
use taskrx_core::domain::{InstanceStatus, ReminderInstance, ReminderKind};

const MS_PER_HOUR: i64 = 3_600_000;
const MS_PER_DAY: i64 = 24 * MS_PER_HOUR;

fn utc() -> TimeZone {
    TimeZone::UTC
}

fn ny() -> TimeZone {
    TimeZone::get("America/New_York").unwrap()
}

fn at(year: i16, month: i8, day: i8, hour: i8, minute: i8, tz: &TimeZone) -> i64 {
    jiff::civil::date(year, month, day)
        .at(hour, minute, 0, 0)
        .to_zoned(tz.clone())
        .unwrap()
        .timestamp()
        .as_millisecond()
}

fn utc_at(year: i16, month: i8, day: i8, hour: i8, minute: i8) -> i64 {
    at(year, month, day, hour, minute, &utc())
}

fn inst(scheduled_time: i64, status: InstanceStatus, reminder_kind: ReminderKind) -> ReminderInstance {
    ReminderInstance {
        id: "instance".into(),
        reminder_id: "reminder-1".into(),
        user_id: "user-1".into(),
        reminder_kind,
        scheduled_time,
        status,
        completed_at: None,
        snoozed_until: None,
        snooze_count: 0,
        notes: None,
        units_consumed: None,
        created_at: 0,
        updated_at: 0,
    }
}

fn med_inst(scheduled_time: i64, status: InstanceStatus) -> ReminderInstance {
    inst(scheduled_time, status, ReminderKind::Medication)
}

fn assert_stats_counts(stats: &AdherenceStats, completed: i32, missed: i32, skipped: i32, snoozed: i32, total: i32) {
    assert_eq!(stats.completed, completed);
    assert_eq!(stats.missed, missed);
    assert_eq!(stats.skipped, skipped);
    assert_eq!(stats.snoozed, snoozed);
    assert_eq!(stats.total, total);
}

#[test]
fn compute_all_taken_returns_100_percent() {
    let from = utc_at(2026, 7, 1, 0, 0);
    let to = from + MS_PER_DAY;
    let instances = vec![
        med_inst(from + 8 * MS_PER_HOUR, InstanceStatus::Completed),
        med_inst(from + 14 * MS_PER_HOUR, InstanceStatus::Completed),
    ];
    let stats = compute_adherence(&instances, from, to, &utc());
    assert_eq!(stats.percent, 100.0);
    assert_stats_counts(&stats, 2, 0, 0, 0, 2);
}

#[test]
fn compute_all_missed_returns_zero_percent() {
    let from = utc_at(2026, 7, 1, 0, 0);
    let to = from + MS_PER_DAY;
    let instances = vec![
        med_inst(from + 8 * MS_PER_HOUR, InstanceStatus::Missed),
        med_inst(from + 14 * MS_PER_HOUR, InstanceStatus::Missed),
    ];
    let stats = compute_adherence(&instances, from, to, &utc());
    assert_eq!(stats.percent, 0.0);
    assert_stats_counts(&stats, 0, 2, 0, 0, 2);
}

#[test]
fn compute_mixed_statuses_returns_fifty_percent() {
    let from = utc_at(2026, 7, 1, 0, 0);
    let to = from + MS_PER_DAY;
    let instances = vec![
        med_inst(from + 8 * MS_PER_HOUR, InstanceStatus::Completed),
        med_inst(from + 10 * MS_PER_HOUR, InstanceStatus::Completed),
        med_inst(from + 12 * MS_PER_HOUR, InstanceStatus::Missed),
        med_inst(from + 14 * MS_PER_HOUR, InstanceStatus::Skipped),
    ];
    let stats = compute_adherence(&instances, from, to, &utc());
    assert_eq!(stats.percent, 50.0);
    assert_stats_counts(&stats, 2, 1, 1, 0, 4);
}

#[test]
fn compute_pending_only_returns_zero_and_zero_total() {
    let from = utc_at(2026, 7, 1, 0, 0);
    let to = from + MS_PER_DAY;
    let instances = vec![
        med_inst(from + 8 * MS_PER_HOUR, InstanceStatus::Pending),
        med_inst(from + 14 * MS_PER_HOUR, InstanceStatus::Pending),
    ];
    let stats = compute_adherence(&instances, from, to, &utc());
    assert_eq!(stats.percent, 0.0);
    assert_stats_counts(&stats, 0, 0, 0, 0, 0);
    assert!(stats.daily.iter().all(|d| d.total == 0));
}

#[test]
fn excludes_instances_outside_inclusive_bounds_and_includes_exact_bounds() {
    let from = utc_at(2026, 7, 2, 0, 0);
    let to = from + MS_PER_DAY;
    let instances = vec![
        med_inst(from - 1, InstanceStatus::Completed),
        med_inst(from, InstanceStatus::Missed),
        med_inst(to, InstanceStatus::Skipped),
        med_inst(to + 1, InstanceStatus::Completed),
    ];
    let stats = compute_adherence(&instances, from, to, &utc());
    assert_stats_counts(&stats, 0, 1, 1, 0, 2);
}

#[test]
fn groups_into_chronological_local_days() {
    let from = utc_at(2026, 7, 1, 0, 0);
    let to = utc_at(2026, 7, 2, 23, 59);
    let instances = vec![
        med_inst(from + MS_PER_DAY + 9 * MS_PER_HOUR, InstanceStatus::Completed),
        med_inst(from + MS_PER_DAY + 21 * MS_PER_HOUR, InstanceStatus::Skipped),
        med_inst(from + 8 * MS_PER_HOUR, InstanceStatus::Completed),
        med_inst(from + 14 * MS_PER_HOUR, InstanceStatus::Missed),
    ];
    let stats = compute_adherence(&instances, from, to, &utc());
    assert_eq!(stats.daily.len(), 2);
    assert_eq!(stats.daily[0].date, "2026-07-01");
    assert_eq!(stats.daily[0].completed, 1);
    assert_eq!(stats.daily[0].total, 2);
    assert_eq!(stats.daily[0].percent, 50.0);
    assert_eq!(stats.daily[1].date, "2026-07-02");
    assert_eq!(stats.daily[1].completed, 1);
    assert_eq!(stats.daily[1].total, 2);
    assert_eq!(stats.daily[1].percent, 50.0);
}

#[test]
fn snoozed_and_task_rules_match_adherence_invariants() {
    let from = utc_at(2026, 7, 1, 0, 0);
    let to = from + 4 * MS_PER_DAY;
    let instances = vec![
        med_inst(from + 8 * MS_PER_HOUR, InstanceStatus::Completed),
        med_inst(from + 20 * MS_PER_HOUR, InstanceStatus::Snoozed),
        med_inst(from + MS_PER_DAY + 9 * MS_PER_HOUR, InstanceStatus::Missed),
        med_inst(from + MS_PER_DAY + 21 * MS_PER_HOUR, InstanceStatus::Skipped),
        med_inst(from + 2 * MS_PER_DAY + 9 * MS_PER_HOUR, InstanceStatus::Completed),
        med_inst(from + 2 * MS_PER_DAY + 10 * MS_PER_HOUR, InstanceStatus::Pending),
        inst(from + 2 * MS_PER_DAY + 11 * MS_PER_HOUR, InstanceStatus::Completed, ReminderKind::Task),
        inst(from + 3 * MS_PER_DAY + 9 * MS_PER_HOUR, InstanceStatus::Snoozed, ReminderKind::Task),
    ];
    let stats = compute_adherence(&instances, from, to, &utc());
    assert_stats_counts(&stats, 2, 1, 1, 1, 5);
    let summed_completed: i32 = stats.daily.iter().map(|d| d.completed).sum();
    let summed_total: i32 = stats.daily.iter().map(|d| d.total).sum();
    assert_eq!(stats.total, summed_total);
    assert_eq!(stats.completed, summed_completed);
    assert_eq!(stats.percent, f64::from(summed_completed) / f64::from(summed_total) * 100.0);
}

#[test]
fn task_instances_do_not_create_medication_commitments() {
    let from = utc_at(2026, 7, 1, 0, 0);
    let to = utc_at(2026, 7, 2, 23, 59);
    let instances = vec![
        med_inst(from + 8 * MS_PER_HOUR, InstanceStatus::Completed),
        inst(from + MS_PER_DAY + 9 * MS_PER_HOUR, InstanceStatus::Completed, ReminderKind::Task),
        inst(from + 10 * MS_PER_HOUR, InstanceStatus::Missed, ReminderKind::Task),
        inst(from + 11 * MS_PER_HOUR, InstanceStatus::Skipped, ReminderKind::Task),
    ];
    let stats = compute_adherence(&instances, from, to, &utc());
    assert_stats_counts(&stats, 1, 0, 0, 0, 1);
    assert_eq!(stats.daily[1].date, "2026-07-02");
    assert_eq!(stats.daily[1].total, 0);
    assert_eq!(stats.daily[1].completed, 0);
}

#[test]
fn adherence_walks_across_months_and_empty_when_inverted() {
    let stats = compute_adherence(&[], utc_at(2026, 1, 30, 0, 0), utc_at(2026, 2, 2, 23, 59), &utc());
    let dates: Vec<&str> = stats.daily.iter().map(|d| d.date.as_str()).collect();
    assert_eq!(dates, vec!["2026-01-30", "2026-01-31", "2026-02-01", "2026-02-02"]);

    let inverted = compute_adherence(&[], utc_at(2026, 7, 3, 0, 0), utc_at(2026, 7, 1, 0, 0), &utc());
    assert!(inverted.daily.is_empty());
}

#[test]
fn adherence_dst_days_stay_local() {
    let ny_tz = ny();
    let from = at(2027, 3, 13, 0, 0, &ny_tz);
    let to = at(2027, 3, 15, 23, 59, &ny_tz);
    let spring = compute_adherence(
        &[
            med_inst(at(2027, 3, 13, 23, 0, &ny_tz), InstanceStatus::Completed),
            med_inst(at(2027, 3, 14, 9, 0, &ny_tz), InstanceStatus::Missed),
            med_inst(at(2027, 3, 14, 21, 0, &ny_tz), InstanceStatus::Completed),
        ],
        from,
        to,
        &ny_tz,
    );
    assert_eq!(spring.daily.len(), 3);
    assert_eq!(spring.daily[0].total, 1);
    assert_eq!(spring.daily[1].date, "2027-03-14");
    assert_eq!(spring.daily[1].total, 2);

    let fall_from = at(2027, 11, 6, 0, 0, &ny_tz);
    let fall_to = at(2027, 11, 8, 23, 59, &ny_tz);
    let fall = compute_adherence(
        &[
            med_inst(at(2027, 11, 7, 9, 0, &ny_tz), InstanceStatus::Completed),
            med_inst(at(2027, 11, 7, 21, 0, &ny_tz), InstanceStatus::Completed),
        ],
        fall_from,
        fall_to,
        &ny_tz,
    );
    assert_eq!(fall.daily.len(), 3);
    assert_eq!(fall.daily[1].date, "2027-11-07");
    assert_eq!(fall.daily[1].total, 2);
}

#[test]
fn adherence_period_bounds_and_dst() {
    assert_eq!(ADHERENCE_PERIOD_DAYS, 7);
    let p = adherence_period(utc_at(2026, 8, 13, 9, 30), 7, &utc());
    assert_eq!(p.from_ms, utc_at(2026, 8, 7, 0, 0));
    assert_eq!(p.to_ms, utc_at(2026, 8, 13, 23, 59) + 59_999);

    let one_day = adherence_period(utc_at(2026, 8, 13, 9, 30), 1, &utc());
    assert_eq!(one_day.from_ms, utc_at(2026, 8, 13, 0, 0));

    assert_eq!(
        adherence_period(utc_at(2026, 8, 13, 0, 1), 7, &utc()),
        adherence_period(utc_at(2026, 8, 13, 23, 58), 7, &utc()),
    );
    assert_eq!(adherence_period(utc_at(2026, 3, 2, 12, 0), 7, &utc()).from_ms, utc_at(2026, 2, 24, 0, 0));
    assert_eq!(adherence_period(utc_at(2026, 1, 3, 12, 0), 7, &utc()).from_ms, utc_at(2025, 12, 28, 0, 0));

    let ny_tz = ny();
    let dst_p = adherence_period(at(2027, 3, 16, 12, 0, &ny_tz), 7, &ny_tz);
    let start_zoned = jiff::Timestamp::from_millisecond(dst_p.from_ms).unwrap().to_zoned(ny_tz);
    assert_eq!(start_zoned.hour(), 0);
    assert_eq!(start_zoned.minute(), 0);
}

//! Adherence calculation and period bounds (medication-only).
//! Kotlin: `core/adherence/Calculator.kt`, `core/adherence/Period.kt`.

use std::collections::{HashMap, HashSet};

use jiff::ToSpan;
use jiff::civil::Date;
use jiff::tz::TimeZone;

use crate::domain::{
    InstanceStatus, Reminder, ReminderInstance, ReminderKind, normalize_profile_id,
};
use crate::time::{local_date, local_day_bounds};

/// How many local calendar days Adherence covers, the day holding `now` included.
pub const ADHERENCE_PERIOD_DAYS: i32 = 7;

/// A `[from_ms, to_ms]` pair in the shape [`compute_adherence`] reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct AdherencePeriod {
    pub from_ms: i64,
    pub to_ms: i64,
}

/// The `days` local calendar days ending with the one `now` falls in, from that first day's
/// midnight to the last instant of the last.
pub fn adherence_period(now: i64, days: i32, tz: &TimeZone) -> AdherencePeriod {
    AdherencePeriod {
        from_ms: local_day_bounds(now, -(days - 1), tz).start,
        to_ms: local_day_bounds(now, 0, tz).end,
    }
}

/// One local calendar day's adherence breakdown. `date` is ISO-8601 `"YYYY-MM-DD"`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DayAdherence {
    pub date: String,
    pub completed: i32,
    pub total: i32,
    pub percent: f64,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AdherenceStats {
    pub percent: f64,
    pub completed: i32,
    pub missed: i32,
    pub skipped: i32,
    pub snoozed: i32,
    pub total: i32,
    pub daily: Vec<DayAdherence>,
}

fn counts_toward_total(instance: &ReminderInstance) -> bool {
    instance.reminder_kind != ReminderKind::Task && instance.status != InstanceStatus::Pending
}

fn percent_of(completed: i32, total: i32) -> f64 {
    if total > 0 {
        f64::from(completed) / f64::from(total) * 100.0
    } else {
        0.0
    }
}

fn each_local_day(from_ms: i64, to_ms: i64, tz: &TimeZone) -> Vec<Date> {
    let mut cursor = local_date(from_ms, tz);
    let mut days = Vec::new();
    while cursor
        .to_zoned(tz.clone())
        .expect("a day in range")
        .timestamp()
        .as_millisecond()
        <= to_ms
    {
        days.push(cursor);
        cursor = cursor.checked_add(1.days()).expect("a day in range");
    }
    days
}

#[derive(Default)]
struct DayBucket {
    completed: i32,
    total: i32,
}

/// Adherence over `[from_ms, to_ms]` (both ends inclusive), grouped into local calendar days
/// ordered chronologically ascending.
pub fn compute_adherence(
    instances: &[ReminderInstance],
    from_ms: i64,
    to_ms: i64,
    tz: &TimeZone,
) -> AdherenceStats {
    let counted: Vec<&ReminderInstance> = instances
        .iter()
        .filter(|i| {
            i.scheduled_time >= from_ms && i.scheduled_time <= to_ms && counts_toward_total(i)
        })
        .collect();

    let completed = counted
        .iter()
        .filter(|i| i.status == InstanceStatus::Completed)
        .count() as i32;
    let missed = counted
        .iter()
        .filter(|i| i.status == InstanceStatus::Missed)
        .count() as i32;
    let skipped = counted
        .iter()
        .filter(|i| i.status == InstanceStatus::Skipped)
        .count() as i32;
    let snoozed = counted
        .iter()
        .filter(|i| i.status == InstanceStatus::Snoozed)
        .count() as i32;
    let total = counted.len() as i32;
    let percent = percent_of(completed, total);

    let mut buckets: HashMap<Date, DayBucket> = HashMap::new();
    for instance in counted {
        let bucket = buckets
            .entry(local_date(instance.scheduled_time, tz))
            .or_default();
        bucket.total += 1;
        if instance.status == InstanceStatus::Completed {
            bucket.completed += 1;
        }
    }

    let daily = each_local_day(from_ms, to_ms, tz)
        .into_iter()
        .map(|day| {
            let bucket = buckets.get(&day);
            let day_completed = bucket.map_or(0, |b| b.completed);
            let day_total = bucket.map_or(0, |b| b.total);
            DayAdherence {
                date: day.to_string(),
                completed: day_completed,
                total: day_total,
                percent: percent_of(day_completed, day_total),
            }
        })
        .collect();

    AdherenceStats {
        percent,
        completed,
        missed,
        skipped,
        snoozed,
        total,
        daily,
    }
}

/// Adherence over `[from_ms, to_ms]` scoped to one `profile_id` via parent [`Reminder::profile_id`].
pub fn compute_adherence_for_profile(
    reminders: &[Reminder],
    instances: &[ReminderInstance],
    profile_id: &str,
    from_ms: i64,
    to_ms: i64,
    tz: &TimeZone,
) -> AdherenceStats {
    let target_profile = normalize_profile_id(Some(profile_id));
    let allowed_reminders: HashSet<&str> = reminders
        .iter()
        .filter(|r| normalize_profile_id(Some(&r.profile_id)) == target_profile)
        .map(|r| r.id.as_str())
        .collect();
    let filtered: Vec<ReminderInstance> = instances
        .iter()
        .filter(|i| allowed_reminders.contains(i.reminder_id.as_str()))
        .cloned()
        .collect();
    compute_adherence(&filtered, from_ms, to_ms, tz)
}

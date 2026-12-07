//! The Occurrence engine. Kotlin: `core/schedule/Occurrences.kt`, `Types.kt`.
//!
//! Two behaviours a reimplementation gets wrong, kept here deliberately:
//!
//! - **The `from` boundary.** An occurrence landing exactly on `from` is excluded, for every
//!   variant: that is where an off-by-one produces a duplicate alarm as a dose comes due.
//! - **Calendar arithmetic.** Day-based schedules step local calendar days, so across a clock
//!   change a 09:00 dose stays at 09:00 and the gap between doses is what changes.

use std::collections::HashSet;

use jiff::ToSpan;
use jiff::civil::Date;
use jiff::tz::TimeZone;

use crate::domain::{
    DAYS_OF_MONTH, OccurrenceOverride, Reminder, ReminderKind, ScheduleTimes, is_paused_at,
};
use crate::time::{instant_at, local_date};

const MS_PER_HOUR: i64 = 3_600_000;
const MS_PER_DAY: i64 = 24 * MS_PER_HOUR;
const DAILY_HORIZON_DAYS: i32 = 60;
const WEEKLY_HORIZON_DAYS: i32 = 56;
/// A year of local days, and a margin: the timeline asks a monthly reminder furthest ahead.
const MONTHLY_HORIZON_DAYS: i32 = 400;

/// One computed Occurrence, with what a notification shows. `dosage` and `dose_units` are `None` for a task (or unset).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ScheduledOccurrence {
    pub occurrence_id: String,
    pub reminder_id: String,
    pub name: String,
    pub dosage: Option<String>,
    pub fire_at: i64,
    pub dose_units: Option<f64>,
}

/// A count below zero: the call cannot be answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidArgument(pub String);

/// `"H:MM"` or `"HH:MM"` as (hour, minute); malformed entries are dropped rather than trusted.
fn time_of_day(time: &str) -> Option<(i8, i8)> {
    let (h, m) = time.split_once(':')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !(1..=2).contains(&h.len()) || m.len() != 2 || !digits(h) || !digits(m) {
        return None;
    }
    let (hour, minute): (i8, i8) = (h.parse().ok()?, m.parse().ok()?);
    (hour <= 23 && minute <= 59).then_some((hour, minute))
}

/// The parseable times, earliest first. A time listed twice stays twice, as in the reference.
fn sorted_times(times: &[String]) -> Vec<(i8, i8)> {
    let mut parsed: Vec<(i8, i8)> = times.iter().filter_map(|t| time_of_day(t)).collect();
    parsed.sort();
    parsed
}

/// Day index, 0 = Sunday.
fn weekday_of(day: Date) -> i32 {
    i32::from(day.weekday().to_sunday_zero_offset())
}

fn occurrence_at(source: &Reminder, fire_at: i64) -> ScheduledOccurrence {
    let dose_units = if source.kind == ReminderKind::Medication {
        source.pills_per_dose.filter(|p| p.is_finite() && *p > 0.0)
    } else {
        None
    };
    ScheduledOccurrence {
        occurrence_id: format!("{}:{fire_at}", source.id),
        reminder_id: source.id.clone(),
        name: source.name.clone(),
        dosage: source.dosage.clone(),
        fire_at,
        dose_units,
    }
}

struct DayWalkBounds {
    start_day: Date,
    end_day: Date,
    min_fire_at: i64,
    max_fire_at: Option<i64>,
    max_count: usize,
}

fn walk_local_days_bounded(
    source: &Reminder,
    times: &[(i8, i8)],
    bounds: DayWalkBounds,
    tz: &TimeZone,
    on_day: impl Fn(Date) -> bool,
) -> Vec<ScheduledOccurrence> {
    let mut results = Vec::new();
    let mut day = bounds.start_day;
    while day <= bounds.end_day && results.len() < bounds.max_count {
        if on_day(day) {
            for &(hour, minute) in times {
                let fire_at = instant_at(day, hour, minute, 0, 0, tz);
                if fire_at < bounds.min_fire_at
                    || bounds.max_fire_at.is_some_and(|max| fire_at > max)
                {
                    continue;
                }
                results.push(occurrence_at(source, fire_at));
                if results.len() >= bounds.max_count {
                    break;
                }
            }
        }
        let Ok(next_day) = day.checked_add(1.days()) else {
            break;
        };
        day = next_day;
    }
    results
}

/// The shared walk for the day-based variants: local days from the one holding `from_ms`,
/// each of `times` on every day `on_day` admits, until `count` are found or the horizon is spent.
fn walk_local_days(
    source: &Reminder,
    times: &[(i8, i8)],
    from_ms: i64,
    count: usize,
    tz: &TimeZone,
    horizon_days: i32,
    on_day: impl Fn(Date) -> bool,
) -> Vec<ScheduledOccurrence> {
    if from_ms == i64::MAX || horizon_days <= 0 {
        return Vec::new();
    }
    let start_day = local_date(from_ms, tz);
    let end_day = start_day
        .checked_add((horizon_days - 1).days())
        .expect("a day in range");
    walk_local_days_bounded(
        source,
        times,
        DayWalkBounds {
            start_day,
            end_day,
            min_fire_at: from_ms + 1,
            max_fire_at: None,
            max_count: count,
        },
        tz,
        on_day,
    )
}

/// The date a `daysOfMonth` entry falls on in the month of `day`: the date itself, or the
/// month's last day when the month is shorter, so a 31st is never skipped.
fn day_of_month_in(day: Date, day_of_month: i32) -> Date {
    let last = i32::from(day.days_in_month());
    day.with()
        .day(day_of_month.min(last) as i8)
        .build()
        .expect("a date in the month")
}

fn scheduled_occurrences(
    reminder: &Reminder,
    from_ms: i64,
    count: usize,
    tz: &TimeZone,
) -> Vec<ScheduledOccurrence> {
    match &reminder.schedule {
        ScheduleTimes::Daily { times } => {
            let times = sorted_times(times);
            if times.is_empty() {
                return Vec::new();
            }
            walk_local_days(
                reminder,
                &times,
                from_ms,
                count,
                tz,
                DAILY_HORIZON_DAYS,
                |_| true,
            )
        }
        ScheduleTimes::Interval { hours, start_at } => {
            if *hours <= 0 {
                return Vec::new();
            }
            // Absolute: every N hours from `start_at`, whatever the calendar does.
            let interval = i64::from(*hours) * MS_PER_HOUR;
            let mut next = *start_at;
            if next <= from_ms {
                let steps = (from_ms - start_at).div_euclid(interval) + 1;
                next = start_at + steps * interval;
            }
            (0..count as i64)
                .map(|i| occurrence_at(reminder, next + i * interval))
                .collect()
        }
        ScheduleTimes::Weekly {
            days_of_week,
            times,
        } => {
            let times = sorted_times(times);
            if days_of_week.is_empty() || times.is_empty() {
                return Vec::new();
            }
            walk_local_days(
                reminder,
                &times,
                from_ms,
                count,
                tz,
                WEEKLY_HORIZON_DAYS,
                |day| days_of_week.contains(&weekday_of(day)),
            )
        }
        ScheduleTimes::Monthly {
            days_of_month,
            times,
        } => {
            let times = sorted_times(times);
            let days: Vec<i32> = days_of_month
                .iter()
                .copied()
                .filter(|d| DAYS_OF_MONTH.contains(&i64::from(*d)))
                .collect();
            if days.is_empty() || times.is_empty() {
                return Vec::new();
            }
            walk_local_days(
                reminder,
                &times,
                from_ms,
                count,
                tz,
                MONTHLY_HORIZON_DAYS,
                |day| days.iter().any(|d| day_of_month_in(day, *d) == day),
            )
        }
        ScheduleTimes::Once { at } => {
            if *at <= from_ms {
                Vec::new()
            } else {
                vec![occurrence_at(reminder, *at)]
            }
        }
        // The Backlog has no moments, and a medication taken as needed has none by design.
        ScheduleTimes::None | ScheduleTimes::AsNeeded { .. } => Vec::new(),
    }
}

/// Whether the Schedule still produces `moment` exactly. Pauses are not consulted.
fn is_scheduled_moment(reminder: &Reminder, moment: i64, tz: &TimeZone) -> bool {
    scheduled_occurrences(reminder, moment - 1, 1, tz)
        .first()
        .is_some_and(|o| o.fire_at == moment)
}

/// The Schedule's moments minus the paused ones, still `count` of them when it has that many:
/// each round asks for what is missing, and a pause with an end is jumped rather than walked.
fn unpaused_occurrences(
    reminder: &Reminder,
    from_ms: i64,
    count: usize,
    tz: &TimeZone,
) -> Vec<ScheduledOccurrence> {
    let mut results = Vec::new();
    let mut cursor = from_ms;
    while results.len() < count {
        if let Some(covering) = reminder
            .pauses
            .iter()
            .find(|p| is_paused_at(std::slice::from_ref(*p), cursor + 1))
        {
            let Some(until) = covering.until else { break };
            cursor = until - 1;
        }
        let batch = scheduled_occurrences(reminder, cursor, count - results.len(), tz);
        let Some(last) = batch.last().map(|o| o.fire_at) else {
            break;
        };
        results.extend(
            batch
                .into_iter()
                .filter(|o| !is_paused_at(&reminder.pauses, o.fire_at)),
        );
        cursor = last;
    }
    results
}

fn upcoming_occurrences(
    reminder: &Reminder,
    from_ms: i64,
    count: usize,
    tz: &TimeZone,
) -> Vec<ScheduledOccurrence> {
    if reminder.pauses.is_empty() {
        scheduled_occurrences(reminder, from_ms, count, tz)
    } else {
        unpaused_occurrences(reminder, from_ms, count, tz)
    }
}

/// The moves that still move something as of `from_ms`: a target ahead, a source the Schedule
/// still produces, and neither end paused (a pause wins over a move across it).
fn live_overrides<'a>(
    reminder: &'a Reminder,
    from_ms: i64,
    tz: &TimeZone,
) -> Vec<&'a OccurrenceOverride> {
    reminder
        .overrides
        .iter()
        .filter(|o| {
            o.to > from_ms
                && !is_paused_at(&reminder.pauses, o.from)
                && !is_paused_at(&reminder.pauses, o.to)
                && is_scheduled_moment(reminder, o.from, tz)
        })
        .collect()
}

fn merge_overrides(
    mut base: Vec<ScheduledOccurrence>,
    reminder: &Reminder,
    moved: &[&OccurrenceOverride],
    max_fire_at: Option<i64>,
) -> Vec<ScheduledOccurrence> {
    let sources: HashSet<i64> = moved.iter().map(|o| o.from).collect();
    base.retain(|o| !sources.contains(&o.fire_at));
    for o in moved {
        if max_fire_at.is_none_or(|max| o.to <= max) {
            base.push(occurrence_at(reminder, o.to));
        }
    }
    // One row per moment, the first kept; then in order (a stable sort, as the reference's).
    let mut seen = HashSet::new();
    base.retain(|o| seen.insert(o.fire_at));
    base.sort_by_key(|o| o.fire_at);
    base
}

/// The next `count` Occurrences strictly after `from_ms`, earliest first, with every live
/// move applied. Fewer when the schedule's horizon runs out (60 local days daily, 56 weekly,
/// 400 monthly); `interval` always gives `count`, `once` at most one, `none` nothing.
pub fn next_occurrences(
    reminder: &Reminder,
    from_ms: i64,
    count: i64,
    tz: &TimeZone,
) -> Result<Vec<ScheduledOccurrence>, InvalidArgument> {
    if count < 0 {
        return Err(InvalidArgument(format!(
            "count must be a non-negative integer, received {count}."
        )));
    }
    let count = count as usize;
    if count == 0 {
        return Ok(Vec::new());
    }
    let moved = live_overrides(reminder, from_ms, tz);
    if moved.is_empty() {
        return Ok(upcoming_occurrences(reminder, from_ms, count, tz));
    }
    // Asked for with room to spare: each applied move drops its own source from the batch.
    let base = upcoming_occurrences(reminder, from_ms, count + moved.len(), tz);
    let mut all = merge_overrides(base, reminder, &moved, None);
    all.truncate(count);
    Ok(all)
}

/// The most recent moment the Schedule produced strictly before `now`, or `None`. The search
/// reaches one full cycle (two days daily, eight weekly, 32 monthly, one interval), the most
/// that can separate two moments; a longer pause leaves nothing, deliberately.
pub fn latest_occurrence_before(
    reminder: &Reminder,
    now: i64,
    tz: &TimeZone,
) -> Option<ScheduledOccurrence> {
    let before = |list: Vec<ScheduledOccurrence>| list.into_iter().rev().find(|o| o.fire_at < now);
    let (span_ms, count) = match &reminder.schedule {
        ScheduleTimes::Once { at } => {
            return before(next_occurrences(reminder, at - 1, 1, tz).ok()?);
        }
        ScheduleTimes::Interval { hours, .. } => {
            if *hours <= 0 {
                return None;
            }
            (i64::from(*hours) * MS_PER_HOUR, 2)
        }
        ScheduleTimes::Daily { times } => (2 * MS_PER_DAY, times.len() as i64 * 2 + 2),
        ScheduleTimes::Weekly {
            days_of_week,
            times,
        } => (
            8 * MS_PER_DAY,
            (days_of_week.len() * times.len()) as i64 * 2 + 2,
        ),
        ScheduleTimes::Monthly {
            days_of_month,
            times,
        } => (
            32 * MS_PER_DAY,
            (days_of_month.len() * times.len()) as i64 * 2 + 2,
        ),
        ScheduleTimes::None | ScheduleTimes::AsNeeded { .. } => return None,
    };
    // A millisecond before the span, so a moment exactly on the boundary is included.
    before(next_occurrences(reminder, now - span_ms - 1, count, tz).ok()?)
}

const MAX_WINDOW_OCCURRENCES: usize = 10_000;
const MAX_WINDOW_CALENDAR_DAYS: i32 = 3_660;

fn walk_local_days_between(
    source: &Reminder,
    times: &[(i8, i8)],
    from_ms: i64,
    to_ms: i64,
    tz: &TimeZone,
    on_day: impl Fn(Date) -> bool,
) -> Vec<ScheduledOccurrence> {
    let start_day = local_date(from_ms, tz);
    let max_end_day = start_day
        .checked_add(MAX_WINDOW_CALENDAR_DAYS.days())
        .unwrap_or(start_day);
    let end_day = local_date(to_ms, tz).min(max_end_day);
    walk_local_days_bounded(
        source,
        times,
        DayWalkBounds {
            start_day,
            end_day,
            min_fire_at: from_ms,
            max_fire_at: Some(to_ms),
            max_count: MAX_WINDOW_OCCURRENCES,
        },
        tz,
        on_day,
    )
}

fn scheduled_occurrences_in_window(
    reminder: &Reminder,
    from_ms: i64,
    to_ms: i64,
    tz: &TimeZone,
) -> Vec<ScheduledOccurrence> {
    match &reminder.schedule {
        ScheduleTimes::Daily { times } => {
            let times = sorted_times(times);
            if times.is_empty() {
                return Vec::new();
            }
            walk_local_days_between(reminder, &times, from_ms, to_ms, tz, |_| true)
        }
        ScheduleTimes::Interval { hours, start_at } => {
            if *hours <= 0 {
                return Vec::new();
            }
            let Some(interval) = i64::from(*hours).checked_mul(MS_PER_HOUR) else {
                return Vec::new();
            };
            let mut next = *start_at;
            if next < from_ms {
                let diff = i128::from(from_ms) - i128::from(*start_at);
                let iv = i128::from(interval);
                let steps = (diff + iv - 1) / iv;
                let Some(first) = i128::from(*start_at)
                    .checked_add(steps * iv)
                    .and_then(|v| i64::try_from(v).ok())
                else {
                    return Vec::new();
                };
                next = first;
            }
            let mut out = Vec::new();
            while next <= to_ms && out.len() < MAX_WINDOW_OCCURRENCES {
                out.push(occurrence_at(reminder, next));
                let Some(n) = next.checked_add(interval) else {
                    break;
                };
                next = n;
            }
            out
        }
        ScheduleTimes::Weekly {
            days_of_week,
            times,
        } => {
            let times = sorted_times(times);
            let weekdays: Vec<i32> = days_of_week
                .iter()
                .copied()
                .filter(|d| (0..=6).contains(d))
                .collect();
            if weekdays.is_empty() || times.is_empty() {
                return Vec::new();
            }
            walk_local_days_between(reminder, &times, from_ms, to_ms, tz, |day| {
                weekdays.contains(&weekday_of(day))
            })
        }
        ScheduleTimes::Monthly {
            days_of_month,
            times,
        } => {
            let times = sorted_times(times);
            let days: Vec<i32> = days_of_month
                .iter()
                .copied()
                .filter(|d| DAYS_OF_MONTH.contains(&i64::from(*d)))
                .collect();
            if days.is_empty() || times.is_empty() {
                return Vec::new();
            }
            walk_local_days_between(reminder, &times, from_ms, to_ms, tz, |day| {
                days.iter().any(|d| day_of_month_in(day, *d) == day)
            })
        }
        ScheduleTimes::Once { at } => {
            if *at >= from_ms && *at <= to_ms {
                vec![occurrence_at(reminder, *at)]
            } else {
                Vec::new()
            }
        }
        ScheduleTimes::None | ScheduleTimes::AsNeeded { .. } => Vec::new(),
    }
}

/// All unpaused occurrences (with live overrides applied) in `[from_ms, to_ms]` inclusive,
/// without `next_occurrences`'s 56/60-day Daily/Weekly horizon truncation.
pub(crate) fn occurrences_in_window(
    reminder: &Reminder,
    from_ms: i64,
    to_ms: i64,
    tz: &TimeZone,
) -> Vec<ScheduledOccurrence> {
    if to_ms < from_ms {
        return Vec::new();
    }
    let mut base: Vec<ScheduledOccurrence> = scheduled_occurrences_in_window(reminder, from_ms, to_ms, tz)
        .into_iter()
        .filter(|o| !is_paused_at(&reminder.pauses, o.fire_at))
        .collect();
    let moved = live_overrides(reminder, from_ms.saturating_sub(1), tz);
    if moved.is_empty() {
        base.sort_by_key(|o| o.fire_at);
        return base;
    }
    merge_overrides(base, reminder, &moved, Some(to_ms))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{PauseWindow, Priority};

    fn utc() -> TimeZone {
        TimeZone::UTC
    }

    fn ms_utc(year: i16, month: i8, day: i8, hour: i8, minute: i8) -> i64 {
        jiff::civil::date(year, month, day)
            .at(hour, minute, 0, 0)
            .to_zoned(utc())
            .unwrap()
            .timestamp()
            .as_millisecond()
    }

    fn sample_reminder(
        kind: ReminderKind,
        schedule: ScheduleTimes,
        pills_per_dose: Option<f64>,
    ) -> Reminder {
        Reminder {
            id: "rem-1".into(),
            user_id: "u1".into(),
            kind,
            name: "Sample".into(),
            dosage: Some("10mg".into()),
            instructions: None,
            schedule,
            priority: Priority::Normal,
            tags: Vec::new(),
            pills_remaining: Some(30.0),
            pills_per_dose,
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

    #[test]
    fn dose_units_populated_only_for_valid_medication_doses() {
        let daily = ScheduleTimes::Daily {
            times: vec!["09:00".into()],
        };
        let tz = utc();
        let from = ms_utc(2026, 8, 1, 0, 0);

        let med = sample_reminder(ReminderKind::Medication, daily.clone(), Some(2.5));
        assert_eq!(
            next_occurrences(&med, from, 1, &tz).unwrap()[0].dose_units,
            Some(2.5)
        );

        let task = sample_reminder(ReminderKind::Task, daily.clone(), Some(2.5));
        assert_eq!(
            next_occurrences(&task, from, 1, &tz).unwrap()[0].dose_units,
            None
        );

        for invalid in [None, Some(0.0), Some(-1.0), Some(f64::NAN), Some(f64::INFINITY)] {
            let r = sample_reminder(ReminderKind::Medication, daily.clone(), invalid);
            assert_eq!(
                next_occurrences(&r, from, 1, &tz).unwrap()[0].dose_units,
                None
            );
        }
    }

    #[test]
    fn occurrences_in_window_spans_past_daily_weekly_horizon_and_respects_inclusive_bounds() {
        let tz = utc();
        let start = ms_utc(2026, 1, 1, 9, 0);
        let end_90d = ms_utc(2026, 3, 31, 9, 0); // 90 inclusive days: Jan 31 + Feb 28 + Mar 31 = 90

        let daily = sample_reminder(
            ReminderKind::Medication,
            ScheduleTimes::Daily {
                times: vec!["09:00".into()],
            },
            Some(1.0),
        );
        let occs = occurrences_in_window(&daily, start, end_90d, &tz);
        assert_eq!(occs.len(), 90);
        assert_eq!(occs.first().unwrap().fire_at, start);
        assert_eq!(occs.last().unwrap().fire_at, end_90d);

        // Weekly over 12 weeks (84 days) exceeds WEEKLY_HORIZON_DAYS (56)
        let weekly = sample_reminder(
            ReminderKind::Medication,
            ScheduleTimes::Weekly {
                days_of_week: vec![4], // Thursday (2026-01-01 is Thursday)
                times: vec!["09:00".into()],
            },
            Some(1.0),
        );
        let weekly_occs = occurrences_in_window(&weekly, start, ms_utc(2026, 3, 26, 9, 0), &tz);
        assert_eq!(weekly_occs.len(), 13);

        // Pauses & overrides inside window
        let mut paused_and_moved = sample_reminder(
            ReminderKind::Medication,
            ScheduleTimes::Daily {
                times: vec!["09:00".into()],
            },
            Some(1.5),
        );
        paused_and_moved.pauses = vec![PauseWindow {
            from: ms_utc(2026, 1, 2, 0, 0),
            until: Some(ms_utc(2026, 1, 4, 0, 0)),
        }];
        paused_and_moved.overrides = vec![OccurrenceOverride {
            from: ms_utc(2026, 1, 4, 9, 0),
            to: ms_utc(2026, 1, 10, 12, 0),
            notice_id: None,
        }];
        let win_occs = occurrences_in_window(
            &paused_and_moved,
            ms_utc(2026, 1, 1, 9, 0),
            ms_utc(2026, 1, 5, 9, 0),
            &tz,
        );
        // Days 1 and 5 only (2 & 3 paused, 4 moved out to Jan 10)
        assert_eq!(
            win_occs.iter().map(|o| o.fire_at).collect::<Vec<_>>(),
            vec![ms_utc(2026, 1, 1, 9, 0), ms_utc(2026, 1, 5, 9, 0)]
        );
    }

    #[test]
    fn occurrences_in_window_handles_spring_forward_dst_gap_non_monotonic_times() {
        let ny = TimeZone::get("America/New_York").unwrap();
        let ms_ny = |hour: i8, minute: i8| {
            jiff::civil::date(2027, 3, 14)
                .at(hour, minute, 0, 0)
                .to_zoned(ny.clone())
                .unwrap()
                .timestamp()
                .as_millisecond()
        };
        let med = sample_reminder(
            ReminderKind::Medication,
            ScheduleTimes::Daily {
                times: vec!["02:30".into(), "03:00".into()],
            },
            Some(1.0),
        );
        // 02:30 disambiguates to 03:30 EDT (> 03:15), while 03:00 is 03:00 EDT (<= 03:15)
        let through_0315 = occurrences_in_window(&med, ms_ny(1, 0), ms_ny(3, 15), &ny);
        assert_eq!(
            through_0315.iter().map(|o| o.fire_at).collect::<Vec<_>>(),
            vec![ms_ny(3, 0)]
        );
        // Window through 04:00 includes both, sorted chronologically (03:00 then 03:30)
        let through_0400 = occurrences_in_window(&med, ms_ny(1, 0), ms_ny(4, 0), &ny);
        assert_eq!(
            through_0400.iter().map(|o| o.fire_at).collect::<Vec<_>>(),
            vec![ms_ny(3, 0), ms_ny(3, 30)]
        );
    }
}

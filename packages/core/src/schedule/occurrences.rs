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
    DAYS_OF_MONTH, OccurrenceOverride, PauseWindow, PhaseRule, Reminder, ReminderKind,
    ScheduleTimes, TimezonePolicy, is_paused_at, parse_civil_date,
};
use crate::time::{instant_at, local_date, resolve_zone};

const MS_PER_HOUR: i64 = 3_600_000;
const MS_PER_DAY: i64 = 24 * MS_PER_HOUR;
const DAILY_HORIZON_DAYS: i32 = 60;
const WEEKLY_HORIZON_DAYS: i32 = 56;
/// A year of local days, and a margin: the timeline asks a monthly reminder furthest ahead.
const MONTHLY_HORIZON_DAYS: i32 = 400;
/// Adaptive safety ceiling for repeating `Cycle` regimens in `next_occurrences`.
const CYCLE_MAX_HORIZON_DAYS: i64 = 730;
/// Bounded backward lookback for `latest_occurrence_before` on `Cycle` and `Phased`.
const LATEST_LOOKBACK_DAYS: i64 = 730;

/// One computed Occurrence, with what a notification shows. `dosage` and `dose_units` are `None` for a task (or unset).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ScheduledOccurrence {
    pub occurrence_id: String,
    pub reminder_id: String,
    pub profile_id: String,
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

/// Proleptic Gregorian epoch days since 1970-01-01 (`days_from_civil`).
fn epoch_days(day: Date) -> i64 {
    let y = i64::from(day.year()) - i64::from(day.month() <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = u64::from(day.month() as u8);
    let d = u64::from(day.day() as u8);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + (doe as i64) - 719_468
}

/// Proleptic Gregorian `Date` from epoch days since 1970-01-01 (`civil_from_days`).
fn day_from_epoch(z: i64) -> Option<Date> {
    let z = z.checked_add(719_468)?;
    let era = if z >= 0 { z } else { z.checked_sub(146_096)? } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = i16::try_from(y + i64::from(m <= 2)).ok()?;
    let month = i8::try_from(m).ok()?;
    let day = i8::try_from(d).ok()?;
    Date::new(year, month, day).ok()
}

fn day_from_epoch_clamped(z: i64) -> Date {
    let min_e = epoch_days(Date::MIN);
    let max_e = epoch_days(Date::MAX);
    day_from_epoch(z.clamp(min_e, max_e)).expect("clamped epoch day is valid")
}

fn try_local_date(ms: i64, tz: &TimeZone) -> Option<Date> {
    jiff::Timestamp::from_millisecond(ms)
        .ok()
        .map(|ts| ts.to_zoned(tz.clone()).date())
}

fn occurrence_at_with_units(
    source: &Reminder,
    fire_at: i64,
    step_dose_units: Option<f64>,
) -> ScheduledOccurrence {
    let dose_units = if source.kind == ReminderKind::Medication {
        step_dose_units
            .filter(|u| u.is_finite() && *u > 0.0)
            .or_else(|| source.pills_per_dose.filter(|p| p.is_finite() && *p > 0.0))
    } else {
        None
    };
    ScheduledOccurrence {
        occurrence_id: format!("{}:{fire_at}", source.id),
        reminder_id: source.id.clone(),
        profile_id: source.profile_id.clone(),
        name: source.name.clone(),
        dosage: source.dosage.clone(),
        fire_at,
        dose_units,
    }
}

fn occurrence_at(source: &Reminder, fire_at: i64) -> ScheduledOccurrence {
    occurrence_at_with_units(source, fire_at, None)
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

#[allow(clippy::too_many_arguments)]
fn emit_day_occurrences(
    source: &Reminder,
    day: Date,
    times: &[(i8, i8)],
    dose_units: Option<f64>,
    min_fire_at: i64,
    max_fire_at: Option<i64>,
    max_count: usize,
    tz: &TimeZone,
    results: &mut Vec<ScheduledOccurrence>,
) {
    if results.len() >= max_count {
        return;
    }
    let mut day_occs = Vec::with_capacity(times.len());
    for &(hour, minute) in times {
        let fire_at = instant_at(day, hour, minute, 0, 0, tz);
        if fire_at < min_fire_at || max_fire_at.is_some_and(|max| fire_at > max) {
            continue;
        }
        day_occs.push(occurrence_at_with_units(source, fire_at, dose_units));
    }
    // Preserve chronological order if a spring-forward gap makes local wall times non-monotonic.
    day_occs.sort_by_key(|o| o.fire_at);
    let remaining = max_count - results.len();
    results.extend(day_occs.into_iter().take(remaining));
}

struct CycleParams<'a> {
    anchor_date: &'a str,
    active_days: i32,
    off_days: i32,
    times: &'a [String],
    dose_units: Option<f64>,
}

#[allow(clippy::too_many_arguments)]
fn walk_cycle_bounded(
    source: &Reminder,
    cycle: CycleParams<'_>,
    start_day: Date,
    end_day: Date,
    min_fire_at: i64,
    max_fire_at: Option<i64>,
    max_count: usize,
    tz: &TimeZone,
) -> Vec<ScheduledOccurrence> {
    let Some(anchor) = parse_civil_date(cycle.anchor_date) else {
        return Vec::new();
    };
    if cycle.active_days < 1
        || cycle.off_days < 1
        || cycle.active_days.checked_add(cycle.off_days).is_none()
    {
        return Vec::new();
    }
    let times = sorted_times(cycle.times);
    if times.is_empty() || max_count == 0 {
        return Vec::new();
    }

    let anchor_epoch = epoch_days(anchor);
    let active_len = i64::from(cycle.active_days);
    let off_len = i64::from(cycle.off_days);
    let cycle_len = active_len + off_len;

    let mut day_epoch = epoch_days(start_day.max(anchor));
    let end_epoch = epoch_days(end_day);
    let mut results = Vec::new();

    while day_epoch <= end_epoch && results.len() < max_count {
        let offset = day_epoch - anchor_epoch;
        let pos = offset.rem_euclid(cycle_len);
        if pos >= active_len {
            day_epoch = day_epoch.saturating_add(cycle_len - pos);
            continue;
        }
        let Some(day) = day_from_epoch(day_epoch) else {
            break;
        };
        emit_day_occurrences(
            source,
            day,
            &times,
            cycle.dose_units,
            min_fire_at,
            max_fire_at,
            max_count,
            tz,
            &mut results,
        );
        let step = if pos + 1 >= active_len { 1 + off_len } else { 1 };
        day_epoch = day_epoch.saturating_add(step);
    }
    results
}

struct PhaseRange<'a> {
    start: i64,
    end: i64,
    rule: &'a PhaseRule,
}

fn validate_phased<'a>(
    anchor_date: &str,
    phases: &'a [PhaseRule],
) -> Option<(Date, Vec<PhaseRange<'a>>)> {
    let anchor = parse_civil_date(anchor_date)?;
    if phases.is_empty() {
        return None;
    }
    let mut total_days: i32 = 0;
    let mut ranges = Vec::with_capacity(phases.len());
    let mut cursor = epoch_days(anchor);
    for rule in phases {
        if rule.duration_days < 1 {
            return None;
        }
        total_days = total_days.checked_add(rule.duration_days)?;
        let end = cursor.saturating_add(i64::from(rule.duration_days));
        ranges.push(PhaseRange {
            start: cursor,
            end,
            rule,
        });
        cursor = end;
    }
    Some((anchor, ranges))
}

#[allow(clippy::too_many_arguments)]
fn walk_phased_bounded(
    source: &Reminder,
    anchor_date: &str,
    phases: &[PhaseRule],
    from_day: Date,
    end_epoch_limit: Option<i64>,
    min_fire_at: i64,
    max_fire_at: Option<i64>,
    max_count: usize,
    tz: &TimeZone,
) -> Vec<ScheduledOccurrence> {
    let Some((anchor, ranges)) = validate_phased(anchor_date, phases) else {
        return Vec::new();
    };
    if max_count == 0 {
        return Vec::new();
    }
    let start_epoch = epoch_days(from_day.max(anchor));
    let max_date_epoch = epoch_days(Date::MAX);
    let mut results = Vec::new();

    for phase in ranges {
        if phase.end <= start_epoch {
            continue;
        }
        if let Some(limit) = end_epoch_limit
            && phase.start > limit
        {
            break;
        }
        let times = sorted_times(&phase.rule.times);
        if times.is_empty() {
            continue;
        }
        let active_start = phase.start.max(start_epoch);
        let active_end = match end_epoch_limit {
            Some(limit) => (phase.end - 1).min(limit),
            None => phase.end - 1,
        }
        .min(max_date_epoch);

        for day_epoch in active_start..=active_end {
            if results.len() >= max_count {
                return results;
            }
            let Some(day) = day_from_epoch(day_epoch) else {
                break;
            };
            emit_day_occurrences(
                source,
                day,
                &times,
                phase.rule.dose_units,
                min_fire_at,
                max_fire_at,
                max_count,
                tz,
                &mut results,
            );
        }
    }
    results
}

fn cycle_adaptive_horizon_days(active_days: i32, off_days: i32, time_count: usize, count: usize) -> i64 {
    let active_len = i64::from(active_days.max(1));
    let off_len = i64::from(off_days.max(1));
    let cycle_len = active_len + off_len;
    let doses_per_cycle = active_len.saturating_mul((time_count as i64).max(1)).max(1);
    let cycles_needed = ((count as i64).saturating_add(doses_per_cycle - 1)) / doses_per_cycle;
    cycles_needed
        .saturating_mul(cycle_len)
        .saturating_add(off_len)
        .clamp(i64::from(DAILY_HORIZON_DAYS), CYCLE_MAX_HORIZON_DAYS)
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
        ScheduleTimes::Cycle {
            anchor_date,
            active_days,
            off_days,
            times,
            dose_units,
        } => {
            if from_ms == i64::MAX || count == 0 {
                return Vec::new();
            }
            let Some(anchor) = parse_civil_date(anchor_date) else {
                return Vec::new();
            };
            let Some(from_day) = try_local_date(from_ms, tz) else {
                return Vec::new();
            };
            let start_day = from_day.max(anchor);
            let parsed_times = sorted_times(times);
            if parsed_times.is_empty() {
                return Vec::new();
            }
            let horizon_days =
                cycle_adaptive_horizon_days(*active_days, *off_days, parsed_times.len(), count);
            let end_day = day_from_epoch_clamped(epoch_days(start_day).saturating_add(horizon_days - 1));
            walk_cycle_bounded(
                reminder,
                CycleParams {
                    anchor_date,
                    active_days: *active_days,
                    off_days: *off_days,
                    times,
                    dose_units: *dose_units,
                },
                start_day,
                end_day,
                from_ms + 1,
                None,
                count,
                tz,
            )
        }
        ScheduleTimes::Phased {
            anchor_date,
            phases,
        } => {
            if from_ms == i64::MAX || count == 0 {
                return Vec::new();
            }
            let Some(from_day) = try_local_date(from_ms, tz) else {
                return Vec::new();
            };
            walk_phased_bounded(
                reminder,
                anchor_date,
                phases,
                from_day,
                None,
                from_ms + 1,
                None,
                count,
                tz,
            )
        }
    }
}

/// Returns the base scheduled occurrence at `moment` (ignoring pauses and overrides), if any.
fn scheduled_moment_at(
    reminder: &Reminder,
    moment: i64,
    tz: &TimeZone,
) -> Option<ScheduledOccurrence> {
    scheduled_occurrences_in_window(reminder, moment, moment, tz)
        .into_iter()
        .find(|o| o.fire_at == moment)
}

struct LiveOverride<'a> {
    override_: &'a OccurrenceOverride,
    dose_units: Option<f64>,
}

/// The moves that still move something as of `from_ms`: a target ahead, a source the Schedule
/// still produces, and neither end paused (a pause wins over a move across it).
fn live_overrides<'a>(
    reminder: &'a Reminder,
    from_ms: i64,
    tz: &TimeZone,
) -> Vec<LiveOverride<'a>> {
    reminder
        .overrides
        .iter()
        .filter_map(|o| {
            if o.to <= from_ms
                || is_paused_at(&reminder.pauses, o.from)
                || is_paused_at(&reminder.pauses, o.to)
            {
                return None;
            }
            let src = scheduled_moment_at(reminder, o.from, tz)?;
            Some(LiveOverride {
                override_: o,
                dose_units: src.dose_units,
            })
        })
        .collect()
}

fn merge_overrides(
    mut base: Vec<ScheduledOccurrence>,
    reminder: &Reminder,
    moved: &[LiveOverride<'_>],
    max_fire_at: Option<i64>,
) -> Vec<ScheduledOccurrence> {
    let sources: HashSet<i64> = moved.iter().map(|o| o.override_.from).collect();
    base.retain(|o| !sources.contains(&o.fire_at));
    for o in moved {
        if max_fire_at.is_none_or(|max| o.override_.to <= max) {
            base.push(occurrence_at_with_units(
                reminder,
                o.override_.to,
                o.dose_units,
            ));
        }
    }
    // One row per moment, the first kept; then in order (a stable sort, as the reference's).
    let mut seen = HashSet::new();
    base.retain(|o| seen.insert(o.fire_at));
    base.sort_by_key(|o| o.fire_at);
    base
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

/// Resolves the effective timezone for evaluating `reminder`'s calendar schedule (ADR 0024).
///
/// - `TimezonePolicy::FollowLocalClock` uses `device_tz`.
/// - `TimezonePolicy::FixedZone { zone_id }` resolves `zone_id`, falling back safely to
///   `device_tz` if `zone_id` is empty or unrecognized (for example, an older tzdb).
pub fn effective_zone(reminder: &Reminder, device_tz: &TimeZone) -> TimeZone {
    match &reminder.timezone_policy {
        TimezonePolicy::FollowLocalClock => device_tz.clone(),
        TimezonePolicy::FixedZone { zone_id } => {
            resolve_zone(zone_id).unwrap_or_else(|| device_tz.clone())
        }
    }
}

/// The next `count` Occurrences strictly after `from_ms`, earliest first, with every live
/// move applied. Fewer when the schedule's horizon runs out (60 local days daily, 56 weekly,
/// 400 monthly, up to 730 adaptive cycle); `interval` always gives `count`, `once` at most one,
/// `none` nothing.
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
    let zone = effective_zone(reminder, tz);
    let moved = live_overrides(reminder, from_ms, &zone);
    if moved.is_empty() {
        return Ok(upcoming_occurrences(reminder, from_ms, count, &zone));
    }
    // Asked for with room to spare: each applied move drops its own source from the batch.
    let base = upcoming_occurrences(reminder, from_ms, count + moved.len(), &zone);
    let mut all = merge_overrides(base, reminder, &moved, None);
    all.truncate(count);
    Ok(all)
}

fn full_day_pause(pauses: &[PauseWindow], day: Date, tz: &TimeZone) -> Option<PauseWindow> {
    if pauses.is_empty() {
        return None;
    }
    let day_start = day
        .to_zoned(tz.clone())
        .ok()?
        .timestamp()
        .as_millisecond();
    let day_end = instant_at(day, 23, 59, 59, 999, tz);
    pauses
        .iter()
        .copied()
        .find(|p| p.from <= day_start && p.until.is_none_or(|u| u > day_end))
}

fn latest_unpaused_on_day(
    reminder: &Reminder,
    day: Date,
    times: &[(i8, i8)],
    dose_units: Option<f64>,
    now: i64,
    moved_sources: &HashSet<i64>,
    tz: &TimeZone,
) -> Option<ScheduledOccurrence> {
    times
        .iter()
        .filter_map(|&(hour, minute)| {
            let fire_at = instant_at(day, hour, minute, 0, 0, tz);
            if fire_at < now
                && !is_paused_at(&reminder.pauses, fire_at)
                && !moved_sources.contains(&fire_at)
            {
                Some(fire_at)
            } else {
                None
            }
        })
        .max()
        .map(|fire_at| occurrence_at_with_units(reminder, fire_at, dose_units))
}

fn collect_override_history(
    reminder: &Reminder,
    now: i64,
    tz: &TimeZone,
) -> (HashSet<i64>, Option<ScheduledOccurrence>) {
    let mut moved_sources = HashSet::new();
    let mut best_override: Option<ScheduledOccurrence> = None;
    for o in &reminder.overrides {
        if is_paused_at(&reminder.pauses, o.from) || is_paused_at(&reminder.pauses, o.to) {
            continue;
        }
        let Some(src) = scheduled_moment_at(reminder, o.from, tz) else {
            continue;
        };
        moved_sources.insert(o.from);
        if o.to < now && best_override.as_ref().is_none_or(|b| o.to > b.fire_at) {
            best_override = Some(occurrence_at_with_units(reminder, o.to, src.dose_units));
        }
    }
    (moved_sources, best_override)
}

fn pick_later_occurrence(
    base: Option<ScheduledOccurrence>,
    ov: Option<ScheduledOccurrence>,
) -> Option<ScheduledOccurrence> {
    match (base, ov) {
        (Some(b), Some(o)) => Some(if b.fire_at >= o.fire_at { b } else { o }),
        (Some(b), None) => Some(b),
        (None, Some(o)) => Some(o),
        (None, None) => None,
    }
}

fn step_back_past_pause(
    pauses: &[PauseWindow],
    day: Date,
    day_epoch: i64,
    tz: &TimeZone,
) -> Option<i64> {
    let pause = full_day_pause(pauses, day, tz)?;
    let next_epoch = try_local_date(pause.from, tz)
        .map(epoch_days)
        .filter(|&p_epoch| p_epoch < day_epoch)
        .unwrap_or(day_epoch - 1);
    Some(next_epoch)
}

fn latest_cycle_before(
    reminder: &Reminder,
    cycle: CycleParams<'_>,
    now: i64,
    tz: &TimeZone,
) -> Option<ScheduledOccurrence> {
    if now == i64::MIN {
        return None;
    }
    let (moved_sources, best_override) = collect_override_history(reminder, now, tz);
    let anchor = parse_civil_date(cycle.anchor_date)?;
    if cycle.active_days < 1
        || cycle.off_days < 1
        || cycle.active_days.checked_add(cycle.off_days).is_none()
    {
        return best_override;
    }
    let times = sorted_times(cycle.times);
    if times.is_empty() {
        return best_override;
    }
    let today = try_local_date(now, tz)?;
    let today_epoch = epoch_days(today);
    let anchor_epoch = epoch_days(anchor);
    let lookback_floor = today_epoch
        .saturating_sub(LATEST_LOOKBACK_DAYS)
        .max(epoch_days(Date::MIN));
    let floor_epoch = anchor_epoch.max(lookback_floor);

    let active_len = i64::from(cycle.active_days);
    let off_len = i64::from(cycle.off_days);
    let cycle_len = active_len + off_len;

    let mut day_epoch = today_epoch;
    let mut best_base = None;
    while day_epoch >= floor_epoch {
        let offset = day_epoch - anchor_epoch;
        let pos = offset.rem_euclid(cycle_len);
        if pos >= active_len {
            day_epoch = day_epoch.saturating_sub(pos - (active_len - 1));
            continue;
        }
        let Some(day) = day_from_epoch(day_epoch) else {
            break;
        };
        if let Some(next_epoch) = step_back_past_pause(&reminder.pauses, day, day_epoch, tz) {
            day_epoch = next_epoch;
            continue;
        }
        if let Some(occ) =
            latest_unpaused_on_day(reminder, day, &times, cycle.dose_units, now, &moved_sources, tz)
        {
            best_base = Some(occ);
            break;
        }
        let step = if pos == 0 { 1 + off_len } else { 1 };
        day_epoch = day_epoch.saturating_sub(step);
    }

    pick_later_occurrence(best_base, best_override)
}

fn latest_phased_before(
    reminder: &Reminder,
    anchor_date: &str,
    phases: &[PhaseRule],
    now: i64,
    tz: &TimeZone,
) -> Option<ScheduledOccurrence> {
    if now == i64::MIN {
        return None;
    }
    let (moved_sources, best_override) = collect_override_history(reminder, now, tz);
    let Some((anchor, ranges)) = validate_phased(anchor_date, phases) else {
        return best_override;
    };
    let today = try_local_date(now, tz)?;
    let today_epoch = epoch_days(today);
    let anchor_epoch = epoch_days(anchor);
    let lookback_floor = today_epoch
        .saturating_sub(LATEST_LOOKBACK_DAYS)
        .max(epoch_days(Date::MIN));
    let floor_epoch = anchor_epoch.max(lookback_floor);

    let mut best_base = None;
    'outer: for phase in ranges.into_iter().rev() {
        if phase.start > today_epoch {
            continue;
        }
        if phase.end <= floor_epoch {
            break;
        }
        let times = sorted_times(&phase.rule.times);
        if times.is_empty() {
            continue;
        }
        let active_top = today_epoch.min(phase.end - 1).min(epoch_days(Date::MAX));
        let active_bot = floor_epoch.max(phase.start);
        let mut day_epoch = active_top;
        while day_epoch >= active_bot {
            let Some(day) = day_from_epoch(day_epoch) else {
                break;
            };
            if let Some(next_epoch) = step_back_past_pause(&reminder.pauses, day, day_epoch, tz) {
                day_epoch = next_epoch;
                continue;
            }
            if let Some(occ) = latest_unpaused_on_day(
                reminder,
                day,
                &times,
                phase.rule.dose_units,
                now,
                &moved_sources,
                tz,
            ) {
                best_base = Some(occ);
                break 'outer;
            }
            day_epoch -= 1;
        }
    }

    pick_later_occurrence(best_base, best_override)
}

/// The most recent moment the Schedule produced strictly before `now`, or `None`. For `Daily`,
/// `Weekly`, `Monthly`, `Interval`, and `Once`, the search reaches one full cycle (two days
/// daily, eight weekly, 32 monthly, one interval); for `Cycle` and `Phased`, it performs a
/// bounded backward local-day walk down to `max(anchor, today - 730)` so long rest blocks or
/// finite courses never truncate.
pub fn latest_occurrence_before(
    reminder: &Reminder,
    now: i64,
    tz: &TimeZone,
) -> Option<ScheduledOccurrence> {
    let zone = effective_zone(reminder, tz);
    let before = |list: Vec<ScheduledOccurrence>| list.into_iter().rev().find(|o| o.fire_at < now);
    let (span_ms, count) = match &reminder.schedule {
        ScheduleTimes::Once { at } => {
            return before(next_occurrences(reminder, at - 1, 1, &zone).ok()?);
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
        ScheduleTimes::Cycle {
            anchor_date,
            active_days,
            off_days,
            times,
            dose_units,
        } => {
            return latest_cycle_before(
                reminder,
                CycleParams {
                    anchor_date,
                    active_days: *active_days,
                    off_days: *off_days,
                    times,
                    dose_units: *dose_units,
                },
                now,
                &zone,
            );
        }
        ScheduleTimes::Phased {
            anchor_date,
            phases,
        } => {
            return latest_phased_before(reminder, anchor_date, phases, now, &zone);
        }
        ScheduleTimes::None | ScheduleTimes::AsNeeded { .. } => return None,
    };
    // A millisecond before the span, so a moment exactly on the boundary is included.
    before(next_occurrences(reminder, now - span_ms - 1, count, &zone).ok()?)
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
            if try_local_date(from_ms, tz).is_none() || try_local_date(to_ms, tz).is_none() {
                return Vec::new();
            }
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
            if try_local_date(from_ms, tz).is_none() || try_local_date(to_ms, tz).is_none() {
                return Vec::new();
            }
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
            if try_local_date(from_ms, tz).is_none() || try_local_date(to_ms, tz).is_none() {
                return Vec::new();
            }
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
        ScheduleTimes::Cycle {
            anchor_date,
            active_days,
            off_days,
            times,
            dose_units,
        } => {
            let (Some(from_day), Some(to_day)) =
                (try_local_date(from_ms, tz), try_local_date(to_ms, tz))
            else {
                return Vec::new();
            };
            let max_end_day =
                day_from_epoch_clamped(epoch_days(from_day).saturating_add(i64::from(MAX_WINDOW_CALENDAR_DAYS)));
            let end_day = to_day.min(max_end_day);
            walk_cycle_bounded(
                reminder,
                CycleParams {
                    anchor_date,
                    active_days: *active_days,
                    off_days: *off_days,
                    times,
                    dose_units: *dose_units,
                },
                from_day,
                end_day,
                from_ms,
                Some(to_ms),
                MAX_WINDOW_OCCURRENCES,
                tz,
            )
        }
        ScheduleTimes::Phased {
            anchor_date,
            phases,
        } => {
            let (Some(from_day), Some(to_day)) =
                (try_local_date(from_ms, tz), try_local_date(to_ms, tz))
            else {
                return Vec::new();
            };
            let max_end_day =
                day_from_epoch_clamped(epoch_days(from_day).saturating_add(i64::from(MAX_WINDOW_CALENDAR_DAYS)));
            let end_day = to_day.min(max_end_day);
            walk_phased_bounded(
                reminder,
                anchor_date,
                phases,
                from_day,
                Some(epoch_days(end_day)),
                from_ms,
                Some(to_ms),
                MAX_WINDOW_OCCURRENCES,
                tz,
            )
        }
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
    let zone = effective_zone(reminder, tz);
    let mut base: Vec<ScheduledOccurrence> =
        scheduled_occurrences_in_window(reminder, from_ms, to_ms, &zone)
            .into_iter()
            .filter(|o| !is_paused_at(&reminder.pauses, o.fire_at))
            .collect();
    let moved = live_overrides(reminder, from_ms.saturating_sub(1), &zone);
    if moved.is_empty() {
        base.sort_by_key(|o| o.fire_at);
        return base;
    }
    merge_overrides(base, reminder, &moved, Some(to_ms))
}

/// Whether a finite `Phased` schedule still has any base scheduled occurrence strictly after `now`
/// (ignoring pauses, evaluated directly against phase boundaries without horizon truncation).
pub(crate) fn has_base_phased_occurrence_after(
    reminder: &Reminder,
    now: i64,
    tz: &TimeZone,
) -> bool {
    let ScheduleTimes::Phased {
        anchor_date,
        phases,
    } = &reminder.schedule
    else {
        return false;
    };
    let Some((_, ranges)) = validate_phased(anchor_date, phases) else {
        return false;
    };
    let zone = effective_zone(reminder, tz);
    let max_date_epoch = epoch_days(Date::MAX);
    for phase in ranges.into_iter().rev() {
        let times = sorted_times(&phase.rule.times);
        if times.is_empty() {
            continue;
        }
        let last_epoch = (phase.end - 1).min(max_date_epoch);
        if last_epoch < phase.start {
            continue;
        }
        for candidate_epoch in [last_epoch, last_epoch - 1] {
            if candidate_epoch < phase.start {
                continue;
            }
            let Some(day) = day_from_epoch(candidate_epoch) else {
                continue;
            };
            if times
                .iter()
                .any(|&(h, m)| instant_at(day, h, m, 0, 0, &zone) > now)
            {
                return true;
            }
        }
    }
    false
}

/// Whether `reminder` has any live `OccurrenceOverride` targeting an instant strictly after `now`.
pub(crate) fn has_live_override_after(reminder: &Reminder, now: i64, tz: &TimeZone) -> bool {
    let zone = effective_zone(reminder, tz);
    !live_overrides(reminder, now, &zone).is_empty()
}

/// Whether `moment` is a genuine base occurrence produced by `reminder.schedule` (ignoring pauses
/// and overrides), evaluated in `reminder`'s effective timezone.
pub(crate) fn is_base_scheduled_moment(reminder: &Reminder, moment: i64, tz: &TimeZone) -> bool {
    let zone = effective_zone(reminder, tz);
    scheduled_moment_at(reminder, moment, &zone).is_some()
}

/// Resolves the exact `dose_units` for a medication at `scheduled_time` (checking overrides and
/// scheduled occurrences at `scheduled_time`, falling back to `reminder.pills_per_dose` for
/// unscheduled or as-needed doses; `None` for tasks).
pub fn scheduled_dose_units_at(
    reminder: &Reminder,
    scheduled_time: i64,
    tz: &TimeZone,
) -> Option<f64> {
    if reminder.kind != ReminderKind::Medication {
        return None;
    }
    let zone = effective_zone(reminder, tz);
    let fallback = reminder
        .pills_per_dose
        .filter(|p| p.is_finite() && *p > 0.0);

    if let Some(ov) = reminder.overrides.iter().find(|o| {
        o.to == scheduled_time
            && !is_paused_at(&reminder.pauses, o.from)
            && !is_paused_at(&reminder.pauses, o.to)
    }) && let Some(src) = scheduled_moment_at(reminder, ov.from, &zone)
    {
        return src.dose_units.or(fallback);
    }

    if let Some(occ) = scheduled_moment_at(reminder, scheduled_time, &zone) {
        return occ.dose_units.or(fallback);
    }

    fallback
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
            profile_id: crate::domain::default_profile_id(),
            kind,
            name: "Sample".into(),
            dosage: Some("10mg".into()),
            instructions: None,
            schedule,
            timezone_policy: TimezonePolicy::FollowLocalClock,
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

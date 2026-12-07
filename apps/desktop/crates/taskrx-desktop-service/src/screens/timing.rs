//! Giving a Backlog item a time: the phone's "Give it a time" picker as typed fields. Mirrors
//! the phone's `ScheduleEditing.kt` (the variants offered, where each starts) and its
//! `canMoveToTimeline`: what is savable is core's `is_well_formed_schedule`, and the Backlog's
//! own "no time" is not a time to move to.
//!
//! As needed is offered for a medication, which the phone's Backlog does not do (its
//! `SchedulePicker` leaves it out there and offers it on the edit screen): the desktop has no
//! edit screen for a schedule yet, and a medication kept in the Backlog is often one taken when
//! needed. Its fields are the phone's `AsNeededPicker`: the least time between doses, and an
//! optional most in 24 hours.

use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan, Zoned};
use taskrx_core::domain::{PhaseRule, ScheduleTimes, parse_civil_date};
use taskrx_core::parser::is_well_formed_schedule;

/// The variants offered, in the phone's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimingKind {
    Daily,
    Weekly,
    Monthly,
    Interval,
    Cycle,
    Phased,
    Once,
    None,
    AsNeeded,
}

impl TimingKind {
    pub const ALL: [TimingKind; 9] = [
        TimingKind::Daily,
        TimingKind::Weekly,
        TimingKind::Monthly,
        TimingKind::Interval,
        TimingKind::Cycle,
        TimingKind::Phased,
        TimingKind::Once,
        TimingKind::None,
        TimingKind::AsNeeded,
    ];

    /// The variants offered when giving a Backlog item a time (so "No time" is omitted):
    /// As needed is a way to take a medication, and a task has no doses to space out.
    pub fn offered(medication: bool) -> impl Iterator<Item = TimingKind> {
        Self::offered_for(medication, false)
    }

    /// The variants offered for an item on Add or Edit (`allow_none = true`) or Backlog
    /// (`allow_none = false`).
    pub fn offered_for(medication: bool, allow_none: bool) -> impl Iterator<Item = TimingKind> {
        Self::ALL.into_iter().filter(move |k| {
            (allow_none || *k != TimingKind::None) && (medication || *k != TimingKind::AsNeeded)
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            TimingKind::Daily => "Daily",
            TimingKind::Weekly => "Weekly",
            TimingKind::Monthly => "Monthly",
            TimingKind::Interval => "Interval",
            TimingKind::Cycle => "Cycle",
            TimingKind::Phased => "Phased",
            TimingKind::Once => "Once",
            TimingKind::None => "No time",
            TimingKind::AsNeeded => "As needed",
        }
    }
}

/// What the least time between as-needed doses is counted in. The schedule keeps minutes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapUnit {
    Minutes,
    Hours,
}

impl GapUnit {
    pub const ALL: [GapUnit; 2] = [GapUnit::Minutes, GapUnit::Hours];

    pub fn label(self) -> &'static str {
        match self {
            GapUnit::Minutes => "Minutes",
            GapUnit::Hours => "Hours",
        }
    }

    fn minutes(self) -> i32 {
        match self {
            GapUnit::Minutes => 1,
            GapUnit::Hours => 60,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntervalUnit {
    Hours,
    Days,
    Weeks,
}

impl IntervalUnit {
    pub const ALL: [IntervalUnit; 3] =
        [IntervalUnit::Hours, IntervalUnit::Days, IntervalUnit::Weeks];

    pub fn label(self) -> &'static str {
        match self {
            IntervalUnit::Hours => "Hours",
            IntervalUnit::Days => "Days",
            IntervalUnit::Weeks => "Weeks",
        }
    }

    fn hours(self) -> i32 {
        match self {
            IntervalUnit::Hours => 1,
            IntervalUnit::Days => 24,
            IntervalUnit::Weeks => 168,
        }
    }
}

/// One editable stage in a Phased regimen form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhaseDraft {
    pub duration_days: String,
    pub times: String,
    pub dose_units: String,
}

impl PhaseDraft {
    pub fn default_stage() -> Self {
        Self {
            duration_days: "5".to_string(),
            times: "9:00 AM".to_string(),
            dose_units: String::new(),
        }
    }
}

/// The picker's fields as typed. Only the ones the kind uses are read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimingForm {
    pub kind: TimingKind,
    /// Daily, Weekly, Monthly, Cycle: "9:00 AM, 9 pm".
    pub times: String,
    /// Weekly: Sunday is 0.
    pub days_of_week: Vec<i32>,
    /// Monthly: "1, 15".
    pub days_of_month: String,
    /// Interval: how many units apart.
    pub every: String,
    pub unit: IntervalUnit,
    /// Once, and an Interval's first: "today", "tomorrow", "Friday", "Nov 20", "2026-11-20".
    pub date: String,
    /// Once, and an Interval's first: "3 pm".
    pub at: String,
    /// As needed: at least this many units between doses.
    pub gap: String,
    pub gap_unit: GapUnit,
    /// As needed: no more than this many doses in 24 hours; blank is no limit.
    pub limit: String,
    /// Cycle / Phased: civil anchor date ("YYYY-MM-DD").
    pub start_date: String,
    /// Cycle: active days per cycle (whole number >= 1).
    pub active_days: String,
    /// Cycle: off days per cycle (whole number >= 1).
    pub off_days: String,
    /// Cycle: optional per-dose units override (blank = pills_per_dose).
    pub cycle_dose_units: String,
    /// Phased: ordered finite stages.
    pub phases: Vec<PhaseDraft>,
}

/// Where a variant starts the person off, as the phone's `defaultSchedule`: daily at 9, weekdays
/// at 9, the first of the month at 9, every 8 hours from now, once an hour from now, as needed
/// four hours apart with no daily limit. Moments are
/// rounded up to the quarter hour, so they read as a person would type them.
pub fn form_for(kind: TimingKind, now: i64, zone: &TimeZone) -> TimingForm {
    let quarter = 15 * 60_000;
    let start = |from: i64| {
        let at = (from + quarter - 1) / quarter * quarter;
        Timestamp::from_millisecond(at)
            .map(|t| t.to_zoned(zone.clone()))
            .ok()
    };
    let today_date = today(now, zone);
    let (date, at) = match start(if kind == TimingKind::Once {
        now + 3_600_000
    } else {
        now
    }) {
        Some(z) => (
            if z.date() == today_date {
                "today".to_string()
            } else {
                "tomorrow".to_string()
            },
            z.strftime("%-I:%M %p").to_string(),
        ),
        None => ("today".to_string(), String::new()),
    };
    TimingForm {
        kind,
        times: "9:00 AM".to_string(),
        days_of_week: vec![1, 2, 3, 4, 5],
        days_of_month: "1".to_string(),
        every: "8".to_string(),
        unit: IntervalUnit::Hours,
        date,
        at,
        gap: "4".to_string(),
        gap_unit: GapUnit::Hours,
        limit: String::new(),
        start_date: today_date.to_string(),
        active_days: "21".to_string(),
        off_days: "7".to_string(),
        cycle_dose_units: String::new(),
        phases: vec![PhaseDraft::default_stage()],
    }
}

/// Formats `"08:30"` as `"8:30 AM"`; leaves anything unrecognized as-is.
fn format_wall_time(hhmm: &str) -> String {
    let Some((h, m)) = hhmm.split_once(':') else {
        return hhmm.to_string();
    };
    match (h.parse::<u32>(), m.parse::<u32>()) {
        (Ok(h), Ok(m)) if h < 24 && m < 60 => {
            let (h12, half) = match h {
                0 => (12, "AM"),
                1..=11 => (h, "AM"),
                12 => (12, "PM"),
                _ => (h - 12, "PM"),
            };
            format!("{h12}:{m:02} {half}")
        }
        _ => hhmm.to_string(),
    }
}

fn format_times(times: &[String]) -> String {
    times
        .iter()
        .map(|t| format_wall_time(t))
        .collect::<Vec<_>>()
        .join(", ")
}

fn format_moment(ms: i64, now: i64, zone: &TimeZone) -> (String, String) {
    let Ok(ts) = Timestamp::from_millisecond(ms) else {
        return ("today".to_string(), String::new());
    };
    let z = ts.to_zoned(zone.clone());
    let today_date = today(now, zone);
    let date = if z.date() == today_date {
        "today".to_string()
    } else if today_date.checked_add(1.day()).ok() == Some(z.date()) {
        "tomorrow".to_string()
    } else {
        z.strftime("%b %-d, %Y").to_string()
    };
    let at = z.strftime("%-I:%M %p").to_string();
    (date, at)
}

fn best_interval_unit(hours: i32) -> IntervalUnit {
    if hours > 0 && hours % IntervalUnit::Weeks.hours() == 0 {
        IntervalUnit::Weeks
    } else if hours > 0 && hours % IntervalUnit::Days.hours() == 0 {
        IntervalUnit::Days
    } else {
        IntervalUnit::Hours
    }
}

fn best_gap_unit(minutes: i32) -> GapUnit {
    if minutes > 0 && minutes % GapUnit::Hours.minutes() == 0 {
        GapUnit::Hours
    } else {
        GapUnit::Minutes
    }
}

fn format_dose_units(d: f64) -> String {
    let clean = if d == 0.0 { 0.0 } else { d };
    format!("{clean}")
}

/// Populates a [`TimingForm`] from an existing [`ScheduleTimes`], so the Add screen's phrase
/// parser and the Reminders edit form both open on the exact schedule they carry.
pub fn form_from_schedule(schedule: &ScheduleTimes, now: i64, zone: &TimeZone) -> TimingForm {
    TimingForm::from_schedule(schedule, now, zone)
}

/// A day switched on or off, the list kept in order (the phone's `toggleDay`).
pub fn toggle_day(days: &[i32], day: i32) -> Vec<i32> {
    let mut out: Vec<i32> = days.iter().copied().filter(|d| *d != day).collect();
    if out.len() == days.len() {
        out.push(day);
    }
    out.sort_unstable();
    out
}

/// Which field stops the schedule from being read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimingProblem {
    Times,
    DaysOfWeek,
    DaysOfMonth,
    Every,
    Date,
    At,
    Gap,
    Limit,
    StartDate,
    ActiveDays,
    OffDays,
    DoseUnits,
    Phases,
    PhaseDays,
    PhaseTimes,
    PhaseDoseUnits,
}

impl TimingProblem {
    pub fn words(self) -> &'static str {
        match self {
            TimingProblem::Times => "Type one or more times, like 9:00 AM, 9 pm",
            TimingProblem::DaysOfWeek => "Choose at least one day",
            TimingProblem::DaysOfMonth => "Type days of the month from 1 to 31, like 1, 15",
            TimingProblem::Every => "Type how many, a whole number from 1",
            TimingProblem::Date => "Type a day: today, tomorrow, Friday, Nov 20 or 2026-11-20",
            TimingProblem::At => "Type a time, like 3 pm or 15:00",
            TimingProblem::Gap => "Type how long between doses, a whole number from 1",
            TimingProblem::Limit => {
                "Type the most doses in 24 hours, a whole number from 1, or leave it blank"
            }
            TimingProblem::StartDate => "Type a start date as YYYY-MM-DD, like 2026-12-07",
            TimingProblem::ActiveDays => "Type active days, a whole number from 1",
            TimingProblem::OffDays => "Type off days, a whole number from 1",
            TimingProblem::DoseUnits => {
                "Type dose units as a positive number, like 1 or 0.5, or leave blank"
            }
            TimingProblem::Phases => "Add at least one stage with times",
            TimingProblem::PhaseDays => "Type stage days, a whole number from 1",
            TimingProblem::PhaseTimes => {
                "Type stage times, like 9:00 AM, or leave blank for a rest stage"
            }
            TimingProblem::PhaseDoseUnits => {
                "Type stage dose units as a positive number, like 2 or 0.5, or leave blank"
            }
        }
    }
}

impl TimingForm {
    /// Populates a [`TimingForm`] from an existing [`ScheduleTimes`].
    pub fn from_schedule(schedule: &ScheduleTimes, now: i64, zone: &TimeZone) -> TimingForm {
        match schedule {
            ScheduleTimes::Daily { times } => {
                let mut f = form_for(TimingKind::Daily, now, zone);
                f.times = format_times(times);
                f
            }
            ScheduleTimes::Weekly {
                days_of_week,
                times,
            } => {
                let mut f = form_for(TimingKind::Weekly, now, zone);
                f.days_of_week = days_of_week.clone();
                f.times = format_times(times);
                f
            }
            ScheduleTimes::Monthly {
                days_of_month,
                times,
            } => {
                let mut f = form_for(TimingKind::Monthly, now, zone);
                f.days_of_month = days_of_month
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                f.times = format_times(times);
                f
            }
            ScheduleTimes::Interval { hours, start_at } => {
                let mut f = form_for(TimingKind::Interval, now, zone);
                let unit = best_interval_unit(*hours);
                f.unit = unit;
                f.every = (*hours / unit.hours()).to_string();
                let (date, at) = format_moment(*start_at, now, zone);
                f.date = date;
                f.at = at;
                f
            }
            ScheduleTimes::Cycle {
                anchor_date,
                active_days,
                off_days,
                times,
                dose_units,
            } => {
                let mut f = form_for(TimingKind::Cycle, now, zone);
                f.start_date = anchor_date.clone();
                f.active_days = active_days.to_string();
                f.off_days = off_days.to_string();
                f.times = format_times(times);
                f.cycle_dose_units = dose_units.map(format_dose_units).unwrap_or_default();
                f
            }
            ScheduleTimes::Phased {
                anchor_date,
                phases,
            } => {
                let mut f = form_for(TimingKind::Phased, now, zone);
                f.start_date = anchor_date.clone();
                f.phases = if phases.is_empty() {
                    vec![PhaseDraft::default_stage()]
                } else {
                    phases
                        .iter()
                        .map(|p| PhaseDraft {
                            duration_days: p.duration_days.to_string(),
                            times: format_times(&p.times),
                            dose_units: p.dose_units.map(format_dose_units).unwrap_or_default(),
                        })
                        .collect()
                };
                f
            }
            ScheduleTimes::Once { at } => {
                let mut f = form_for(TimingKind::Once, now, zone);
                let (date, time) = format_moment(*at, now, zone);
                f.date = date;
                f.at = time;
                f
            }
            ScheduleTimes::None => form_for(TimingKind::None, now, zone),
            ScheduleTimes::AsNeeded {
                min_gap_minutes,
                max_per_24h,
            } => {
                let mut f = form_for(TimingKind::AsNeeded, now, zone);
                let unit = best_gap_unit(*min_gap_minutes);
                f.gap_unit = unit;
                f.gap = (*min_gap_minutes / unit.minutes()).to_string();
                f.limit = max_per_24h.map(|m| m.to_string()).unwrap_or_default();
                f
            }
        }
    }

    /// Parses and validates this form into a [`ScheduleTimes`] checked by `is_well_formed_schedule`.
    pub fn to_schedule(&self, now: i64, zone: &TimeZone) -> Result<ScheduleTimes, TimingProblem> {
        let schedule = match self.kind {
            TimingKind::Daily => ScheduleTimes::Daily {
                times: read_times(&self.times)?,
            },
            TimingKind::Weekly => {
                let times = read_times(&self.times)?;
                if self.days_of_week.is_empty() {
                    return Err(TimingProblem::DaysOfWeek);
                }
                ScheduleTimes::Weekly {
                    days_of_week: self.days_of_week.clone(),
                    times,
                }
            }
            TimingKind::Monthly => {
                let days =
                    read_days_of_month(&self.days_of_month).ok_or(TimingProblem::DaysOfMonth)?;
                ScheduleTimes::Monthly {
                    days_of_month: days,
                    times: read_times(&self.times)?,
                }
            }
            TimingKind::Interval => {
                let every: i32 = self
                    .every
                    .trim()
                    .parse()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or(TimingProblem::Every)?;
                let hours = every
                    .checked_mul(self.unit.hours())
                    .ok_or(TimingProblem::Every)?;
                ScheduleTimes::Interval {
                    hours,
                    start_at: read_moment(&self.date, &self.at, now, zone)?,
                }
            }
            TimingKind::Cycle => {
                let anchor_date =
                    read_civil_date(&self.start_date).ok_or(TimingProblem::StartDate)?;
                let active_days =
                    read_count(&self.active_days).ok_or(TimingProblem::ActiveDays)?;
                let off_days = read_count(&self.off_days).ok_or(TimingProblem::OffDays)?;
                active_days
                    .checked_add(off_days)
                    .ok_or(TimingProblem::OffDays)?;
                let times = read_times(&self.times)?;
                let dose_units =
                    read_opt_dose_units(&self.cycle_dose_units, TimingProblem::DoseUnits)?;
                ScheduleTimes::Cycle {
                    anchor_date,
                    active_days,
                    off_days,
                    times,
                    dose_units,
                }
            }
            TimingKind::Phased => {
                let anchor_date =
                    read_civil_date(&self.start_date).ok_or(TimingProblem::StartDate)?;
                if self.phases.is_empty() {
                    return Err(TimingProblem::Phases);
                }
                let mut phases = Vec::with_capacity(self.phases.len());
                let mut total_days: i32 = 0;
                for draft in &self.phases {
                    let duration_days =
                        read_count(&draft.duration_days).ok_or(TimingProblem::PhaseDays)?;
                    total_days = total_days
                        .checked_add(duration_days)
                        .ok_or(TimingProblem::PhaseDays)?;
                    let times = if draft.times.trim().is_empty() {
                        Vec::new()
                    } else {
                        read_times(&draft.times).map_err(|_| TimingProblem::PhaseTimes)?
                    };
                    let dose_units =
                        read_opt_dose_units(&draft.dose_units, TimingProblem::PhaseDoseUnits)?;
                    phases.push(PhaseRule {
                        duration_days,
                        times,
                        dose_units,
                    });
                }
                if !phases.iter().any(|p| !p.times.is_empty()) {
                    return Err(TimingProblem::Phases);
                }
                ScheduleTimes::Phased {
                    anchor_date,
                    phases,
                }
            }
            TimingKind::Once => ScheduleTimes::Once {
                at: read_moment(&self.date, &self.at, now, zone)?,
            },
            TimingKind::None => ScheduleTimes::None,
            TimingKind::AsNeeded => {
                let gap = read_count(&self.gap)
                    .and_then(|n| n.checked_mul(self.gap_unit.minutes()))
                    .ok_or(TimingProblem::Gap)?;
                let limit = match self.limit.trim() {
                    "" => None,
                    text => Some(read_count(text).ok_or(TimingProblem::Limit)?),
                };
                ScheduleTimes::AsNeeded {
                    min_gap_minutes: gap,
                    max_per_24h: limit,
                }
            }
        };
        if is_well_formed_schedule(&schedule) {
            Ok(schedule)
        } else {
            Err(match self.kind {
                TimingKind::Interval => TimingProblem::Every,
                TimingKind::Once => TimingProblem::Date,
                TimingKind::AsNeeded => TimingProblem::Gap,
                TimingKind::Phased => TimingProblem::Phases,
                _ => TimingProblem::Times,
            })
        }
    }
}

/// The schedule the form describes, or the field that is not readable.
pub fn read_form(
    form: &TimingForm,
    now: i64,
    zone: &TimeZone,
) -> Result<ScheduleTimes, TimingProblem> {
    form.to_schedule(now, zone)
}

/// The moment a Once fires, or an Interval first does, when it is already past: the phone
/// warns "nothing will fire for it" and lets it be saved.
pub fn in_the_past(schedule: &ScheduleTimes, now: i64) -> bool {
    match schedule {
        ScheduleTimes::Once { at } => *at <= now,
        ScheduleTimes::Interval { start_at, .. } => *start_at <= now,
        _ => false,
    }
}

/// A whole number from 1.
fn read_count(text: &str) -> Option<i32> {
    text.trim().parse().ok().filter(|n| *n > 0)
}

fn read_civil_date(text: &str) -> Option<String> {
    let trimmed = text.trim();
    parse_civil_date(trimmed).map(|_| trimmed.to_string())
}

fn read_opt_dose_units(text: &str, problem: TimingProblem) -> Result<Option<f64>, TimingProblem> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let parsed: f64 = trimmed.parse().map_err(|_| problem)?;
    if parsed.is_finite() && parsed > 0.0 {
        Ok(Some(parsed))
    } else {
        Err(problem)
    }
}

fn today(now: i64, zone: &TimeZone) -> Date {
    Timestamp::from_millisecond(now)
        .map(|t| t.to_zoned(zone.clone()).date())
        .unwrap_or_default()
}

/// "9", "9am", "9:30 pm", "21:00", "noon", "midnight" as "HH:MM".
pub fn read_clock(text: &str) -> Option<String> {
    let t = text.trim().to_lowercase().replace('.', "");
    match t.as_str() {
        "noon" => return Some("12:00".into()),
        "midnight" => return Some("00:00".into()),
        _ => {}
    }
    let (digits, half) = if let Some(d) = t.strip_suffix("am").or_else(|| t.strip_suffix('a')) {
        (d.trim(), Some(false))
    } else if let Some(d) = t.strip_suffix("pm").or_else(|| t.strip_suffix('p')) {
        (d.trim(), Some(true))
    } else {
        (t.as_str(), None)
    };
    let (h, m) = match digits.split_once(':') {
        Some((h, m)) if m.len() == 2 => (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?),
        Some(_) => return None,
        None => (digits.parse::<u32>().ok()?, 0),
    };
    if m > 59 {
        return None;
    }
    let h = match half {
        None if h < 24 => h,
        Some(pm) if (1..=12).contains(&h) => (h % 12) + if pm { 12 } else { 0 },
        _ => return None,
    };
    Some(format!("{h:02}:{m:02}"))
}

fn read_times(text: &str) -> Result<Vec<String>, TimingProblem> {
    let mut times = Vec::new();
    for part in text.split([',', ';']).flat_map(|p| p.split(" and ")) {
        if part.trim().is_empty() {
            continue;
        }
        times.push(read_clock(part).ok_or(TimingProblem::Times)?);
    }
    times.sort();
    times.dedup();
    if times.is_empty() {
        return Err(TimingProblem::Times);
    }
    Ok(times)
}

fn read_days_of_month(text: &str) -> Option<Vec<i32>> {
    let mut days = Vec::new();
    for part in text.split([',', ' ', ';']).filter(|p| !p.trim().is_empty()) {
        let digits = part
            .trim()
            .trim_end_matches(|c: char| c.is_ascii_alphabetic());
        let d: i32 = digits.parse().ok()?;
        if !(1..=31).contains(&d) {
            return None;
        }
        days.push(d);
    }
    days.sort_unstable();
    days.dedup();
    (!days.is_empty()).then_some(days)
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

/// "today", "tomorrow", a weekday (the next one, today included), "Nov 20", "20 Nov", "11/20",
/// "11/20/2026", "2026-11-20". A month and day with no year is the next such day.
pub fn read_date(text: &str, now: i64, zone: &TimeZone) -> Option<Date> {
    let today = today(now, zone);
    let t = text.trim().to_lowercase().replace(',', " ");
    let words: Vec<&str> = t.split_whitespace().collect();
    match words.as_slice() {
        ["today"] => return Some(today),
        ["tomorrow"] => return today.checked_add(1.day()).ok(),
        [w] if w.len() >= 3 && WEEKDAYS.iter().any(|d| w.starts_with(d)) => {
            let want = WEEKDAYS.iter().position(|d| w.starts_with(d))? as i32;
            let have = i32::from(today.weekday().to_sunday_zero_offset());
            return today.checked_add(((want - have).rem_euclid(7)).days()).ok();
        }
        _ => {}
    }
    if let Ok(d) = t.parse::<Date>() {
        return Some(d);
    }
    let month_of = |w: &str| {
        MONTHS
            .iter()
            .position(|m| w.starts_with(m))
            .map(|i| i as i8 + 1)
    };
    let (month, day, year) = match words.as_slice() {
        [m, d] if month_of(m).is_some() => (
            month_of(m)?,
            d.trim_end_matches(char::is_alphabetic).parse().ok()?,
            None,
        ),
        [d, m] if month_of(m).is_some() => (
            month_of(m)?,
            d.trim_end_matches(char::is_alphabetic).parse().ok()?,
            None,
        ),
        [m, d, y] if month_of(m).is_some() => (
            month_of(m)?,
            d.trim_end_matches(char::is_alphabetic).parse().ok()?,
            Some(y.parse().ok()?),
        ),
        [d, m, y] if month_of(m).is_some() => (
            month_of(m)?,
            d.trim_end_matches(char::is_alphabetic).parse().ok()?,
            Some(y.parse().ok()?),
        ),
        [slashed] if slashed.contains('/') => {
            let parts: Vec<&str> = slashed.split('/').collect();
            match parts.as_slice() {
                [m, d] => (m.parse().ok()?, d.parse().ok()?, None),
                [m, d, y] => (m.parse().ok()?, d.parse().ok()?, Some(y.parse().ok()?)),
                _ => return None,
            }
        }
        _ => return None,
    };
    match year {
        Some(y) => Date::new(y, month, day).ok(),
        None => {
            let this = Date::new(today.year(), month, day).ok()?;
            if this >= today {
                Some(this)
            } else {
                Date::new(today.year() + 1, month, day).ok()
            }
        }
    }
}

fn read_moment(date: &str, at: &str, now: i64, zone: &TimeZone) -> Result<i64, TimingProblem> {
    let day = read_date(date, now, zone).ok_or(TimingProblem::Date)?;
    let clock = read_clock(at).ok_or(TimingProblem::At)?;
    let (h, m) = clock.split_once(':').ok_or(TimingProblem::At)?;
    let time = Time::new(
        h.parse().map_err(|_| TimingProblem::At)?,
        m.parse().map_err(|_| TimingProblem::At)?,
        0,
        0,
    )
    .map_err(|_| TimingProblem::At)?;
    let zoned: Zoned = day
        .to_datetime(time)
        .to_zoned(zone.clone())
        .map_err(|_| TimingProblem::Date)?;
    Ok(zoned.timestamp().as_millisecond())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone() -> TimeZone {
        TimeZone::get("America/New_York").unwrap()
    }

    /// Thursday 2026-11-19 17:31 in New York.
    fn now() -> i64 {
        "2026-11-19T17:31[America/New_York]"
            .parse::<Zoned>()
            .unwrap()
            .timestamp()
            .as_millisecond()
    }

    fn at(s: &str) -> i64 {
        format!("{s}[America/New_York]")
            .parse::<Zoned>()
            .unwrap()
            .timestamp()
            .as_millisecond()
    }

    #[test]
    fn clocks_are_read_as_people_type_them() {
        for (typed, read) in [
            ("9", "09:00"),
            ("9am", "09:00"),
            ("9 AM", "09:00"),
            ("9:30 pm", "21:30"),
            ("12 am", "00:00"),
            ("12pm", "12:00"),
            ("21:00", "21:00"),
            ("noon", "12:00"),
            ("9 p.m.", "21:00"),
        ] {
            assert_eq!(read_clock(typed).as_deref(), Some(read), "{typed}");
        }
        for typed in ["13 pm", "9:5", "25:00", "9:60", "nine", ""] {
            assert_eq!(read_clock(typed), None, "{typed}");
        }
    }

    #[test]
    fn days_are_read_from_today() {
        let (n, z) = (now(), zone());
        let d = |y, m, day| Date::new(y, m, day).unwrap();
        assert_eq!(read_date("today", n, &z), Some(d(2026, 11, 19)));
        assert_eq!(read_date("Tomorrow", n, &z), Some(d(2026, 11, 20)));
        assert_eq!(read_date("thursday", n, &z), Some(d(2026, 11, 19)));
        assert_eq!(read_date("Mon", n, &z), Some(d(2026, 11, 23)));
        assert_eq!(read_date("Nov 20", n, &z), Some(d(2026, 11, 20)));
        assert_eq!(read_date("20 November", n, &z), Some(d(2026, 11, 20)));
        assert_eq!(read_date("Jan 3", n, &z), Some(d(2027, 1, 3)));
        assert_eq!(read_date("11/20", n, &z), Some(d(2026, 11, 20)));
        assert_eq!(read_date("2027-02-01", n, &z), Some(d(2027, 2, 1)));
        assert_eq!(read_date("Feb 30", n, &z), None);
        assert_eq!(read_date("someday", n, &z), None);
    }

    #[test]
    fn each_kind_starts_where_the_phone_starts_it() {
        let (n, z) = (now(), zone());
        assert_eq!(
            read_form(&form_for(TimingKind::Daily, n, &z), n, &z),
            Ok(ScheduleTimes::Daily {
                times: vec!["09:00".into()]
            })
        );
        assert_eq!(
            read_form(&form_for(TimingKind::Weekly, n, &z), n, &z),
            Ok(ScheduleTimes::Weekly {
                days_of_week: vec![1, 2, 3, 4, 5],
                times: vec!["09:00".into()]
            })
        );
        assert_eq!(
            read_form(&form_for(TimingKind::Monthly, n, &z), n, &z),
            Ok(ScheduleTimes::Monthly {
                days_of_month: vec![1],
                times: vec!["09:00".into()]
            })
        );
        assert_eq!(
            read_form(&form_for(TimingKind::Interval, n, &z), n, &z),
            Ok(ScheduleTimes::Interval {
                hours: 8,
                start_at: at("2026-11-19T17:45")
            })
        );
        // An hour out, on the quarter hour: 18:31 rounds to 18:45.
        assert_eq!(
            read_form(&form_for(TimingKind::Once, n, &z), n, &z),
            Ok(ScheduleTimes::Once {
                at: at("2026-11-19T18:45")
            })
        );
    }

    #[test]
    fn typed_fields_make_the_schedule() {
        let (n, z) = (now(), zone());
        let mut f = form_for(TimingKind::Daily, n, &z);
        f.times = "9 pm, 8am and 9pm".into();
        assert_eq!(
            read_form(&f, n, &z),
            Ok(ScheduleTimes::Daily {
                times: vec!["08:00".into(), "21:00".into()]
            })
        );
        f.kind = TimingKind::Once;
        f.date = "tomorrow".into();
        f.at = "3 pm".into();
        assert_eq!(
            read_form(&f, n, &z),
            Ok(ScheduleTimes::Once {
                at: at("2026-11-20T15:00")
            })
        );
        f.kind = TimingKind::Interval;
        f.every = "2".into();
        f.unit = IntervalUnit::Days;
        assert_eq!(
            read_form(&f, n, &z),
            Ok(ScheduleTimes::Interval {
                hours: 48,
                start_at: at("2026-11-20T15:00")
            })
        );
        f.kind = TimingKind::Monthly;
        f.days_of_month = "15th, 1".into();
        f.times = "8".into();
        assert_eq!(
            read_form(&f, n, &z),
            Ok(ScheduleTimes::Monthly {
                days_of_month: vec![1, 15],
                times: vec!["08:00".into()]
            })
        );
    }

    #[test]
    fn an_unreadable_field_is_named() {
        let (n, z) = (now(), zone());
        let mut f = form_for(TimingKind::Daily, n, &z);
        f.times = "nine".into();
        assert_eq!(read_form(&f, n, &z), Err(TimingProblem::Times));
        f.times = " ".into();
        assert_eq!(read_form(&f, n, &z), Err(TimingProblem::Times));
        f.kind = TimingKind::Weekly;
        f.times = "9".into();
        f.days_of_week.clear();
        assert_eq!(read_form(&f, n, &z), Err(TimingProblem::DaysOfWeek));
        f.kind = TimingKind::Monthly;
        f.days_of_month = "32".into();
        assert_eq!(read_form(&f, n, &z), Err(TimingProblem::DaysOfMonth));
        f.kind = TimingKind::Interval;
        f.every = "0".into();
        assert_eq!(read_form(&f, n, &z), Err(TimingProblem::Every));
        f.kind = TimingKind::Once;
        f.date = "someday".into();
        assert_eq!(read_form(&f, n, &z), Err(TimingProblem::Date));
        f.date = "today".into();
        f.at = "later".into();
        assert_eq!(read_form(&f, n, &z), Err(TimingProblem::At));
    }

    #[test]
    fn a_moment_already_gone_is_flagged_not_refused() {
        let (n, z) = (now(), zone());
        let mut f = form_for(TimingKind::Once, n, &z);
        f.at = "9 am".into();
        let schedule = read_form(&f, n, &z).unwrap();
        assert!(in_the_past(&schedule, n));
        assert!(!in_the_past(
            &ScheduleTimes::Daily {
                times: vec!["09:00".into()]
            },
            n
        ));
    }

    #[test]
    fn days_toggle_in_order() {
        assert_eq!(toggle_day(&[1, 5], 3), vec![1, 3, 5]);
        assert_eq!(toggle_day(&[1, 3, 5], 3), vec![1, 5]);
    }

    #[test]
    fn as_needed_is_read_as_a_gap_and_an_optional_limit() {
        let (n, z) = (now(), zone());
        let mut f = form_for(TimingKind::AsNeeded, n, &z);
        assert_eq!(
            read_form(&f, n, &z),
            Ok(ScheduleTimes::AsNeeded {
                min_gap_minutes: 240,
                max_per_24h: None
            })
        );
        f.gap = "90".into();
        f.gap_unit = GapUnit::Minutes;
        f.limit = " 3 ".into();
        assert_eq!(
            read_form(&f, n, &z),
            Ok(ScheduleTimes::AsNeeded {
                min_gap_minutes: 90,
                max_per_24h: Some(3)
            })
        );
        f.limit = "0".into();
        assert_eq!(read_form(&f, n, &z), Err(TimingProblem::Limit));
        f.limit = String::new();
        for gap in ["0", "", "four", "-2"] {
            f.gap = gap.into();
            assert_eq!(read_form(&f, n, &z), Err(TimingProblem::Gap), "{gap}");
        }
        f.gap = i32::MAX.to_string();
        f.gap_unit = GapUnit::Hours;
        assert_eq!(read_form(&f, n, &z), Err(TimingProblem::Gap));
    }

    #[test]
    fn as_needed_is_offered_for_a_medication_only() {
        assert!(TimingKind::offered(true).any(|k| k == TimingKind::AsNeeded));
        assert!(!TimingKind::offered(false).any(|k| k == TimingKind::AsNeeded));
        assert_eq!(TimingKind::offered(false).count(), 7);
        assert!(!TimingKind::offered(true).any(|k| k == TimingKind::None));
        assert!(TimingKind::offered_for(true, true).any(|k| k == TimingKind::None));
        assert!(TimingKind::offered_for(false, true).any(|k| k == TimingKind::None));
        assert_eq!(TimingKind::offered_for(true, true).count(), 9);
        assert_eq!(TimingKind::offered_for(false, true).count(), 8);
    }

    #[test]
    fn form_from_schedule_round_trips_every_variant() {
        let (n, z) = (now(), zone());
        let cases = vec![
            ScheduleTimes::Daily {
                times: vec!["08:00".into(), "20:30".into()],
            },
            ScheduleTimes::Weekly {
                days_of_week: vec![1, 3, 5],
                times: vec!["09:00".into()],
            },
            ScheduleTimes::Monthly {
                days_of_month: vec![1, 15],
                times: vec!["07:30".into()],
            },
            ScheduleTimes::Interval {
                hours: 336,
                start_at: at("2026-12-05T19:00"),
            },
            ScheduleTimes::Once {
                at: at("2026-12-05T19:00"),
            },
            ScheduleTimes::None,
            ScheduleTimes::AsNeeded {
                min_gap_minutes: 240,
                max_per_24h: Some(4),
            },
            ScheduleTimes::AsNeeded {
                min_gap_minutes: 90,
                max_per_24h: None,
            },
        ];
        for schedule in cases {
            let form = form_from_schedule(&schedule, n, &z);
            assert_eq!(read_form(&form, n, &z), Ok(schedule));
        }

        // Check unit selection matches mobile: 336h -> 2 weeks, 240m -> 4 hours, 90m -> 90 minutes.
        let weeks = form_from_schedule(
            &ScheduleTimes::Interval {
                hours: 336,
                start_at: at("2026-12-05T19:00"),
            },
            n,
            &z,
        );
        assert_eq!(weeks.every, "2");
        assert_eq!(weeks.unit, IntervalUnit::Weeks);
        assert_eq!(weeks.date, "Dec 5, 2026");
        assert_eq!(weeks.at, "7:00 PM");

        let prn_h = form_from_schedule(
            &ScheduleTimes::AsNeeded {
                min_gap_minutes: 240,
                max_per_24h: Some(4),
            },
            n,
            &z,
        );
        assert_eq!(prn_h.gap, "4");
        assert_eq!(prn_h.gap_unit, GapUnit::Hours);
        assert_eq!(prn_h.limit, "4");

        let prn_m = form_from_schedule(
            &ScheduleTimes::AsNeeded {
                min_gap_minutes: 90,
                max_per_24h: None,
            },
            n,
            &z,
        );
        assert_eq!(prn_m.gap, "90");
        assert_eq!(prn_m.gap_unit, GapUnit::Minutes);
        assert_eq!(prn_m.limit, "");
    }

    #[test]
    fn cycle_and_phased_round_trip_and_validate_every_field() {
        let (n, z) = (now(), zone());

        // Defaults for Cycle and Phased are immediately well-formed.
        for kind in [TimingKind::Cycle, TimingKind::Phased] {
            let sched = read_form(&form_for(kind, n, &z), n, &z).unwrap();
            assert!(is_well_formed_schedule(&sched));
        }

        let cycle = ScheduleTimes::Cycle {
            anchor_date: "2026-12-07".into(),
            active_days: 21,
            off_days: 7,
            times: vec!["08:00".into(), "20:00".into()],
            dose_units: Some(1.5),
        };
        let cycle_form = TimingForm::from_schedule(&cycle, n, &z);
        assert_eq!(cycle_form.kind, TimingKind::Cycle);
        assert_eq!(cycle_form.start_date, "2026-12-07");
        assert_eq!(cycle_form.active_days, "21");
        assert_eq!(cycle_form.off_days, "7");
        assert_eq!(cycle_form.cycle_dose_units, "1.5");
        assert_eq!(cycle_form.to_schedule(n, &z), Ok(cycle));

        let phased = ScheduleTimes::Phased {
            anchor_date: "2026-12-07".into(),
            phases: vec![
                PhaseRule {
                    duration_days: 5,
                    times: vec!["08:00".into(), "20:00".into()],
                    dose_units: Some(3.0),
                },
                PhaseRule {
                    duration_days: 2,
                    times: Vec::new(),
                    dose_units: None,
                },
                PhaseRule {
                    duration_days: 5,
                    times: vec!["08:00".into()],
                    dose_units: Some(1.0),
                },
            ],
        };
        let phased_form = TimingForm::from_schedule(&phased, n, &z);
        assert_eq!(phased_form.kind, TimingKind::Phased);
        assert_eq!(phased_form.phases.len(), 3);
        assert_eq!(phased_form.phases[1].times, "");
        assert_eq!(phased_form.to_schedule(n, &z), Ok(phased));

        // Cycle validation cases
        let mut bad_cycle = cycle_form.clone();
        bad_cycle.start_date = "today".into();
        assert_eq!(bad_cycle.to_schedule(n, &z), Err(TimingProblem::StartDate));
        bad_cycle.start_date = "2026-02-30".into();
        assert_eq!(bad_cycle.to_schedule(n, &z), Err(TimingProblem::StartDate));
        bad_cycle.start_date = "2026-12-07".into();

        bad_cycle.active_days = "0".into();
        assert_eq!(bad_cycle.to_schedule(n, &z), Err(TimingProblem::ActiveDays));
        bad_cycle.active_days = "21".into();

        bad_cycle.off_days = "0".into();
        assert_eq!(bad_cycle.to_schedule(n, &z), Err(TimingProblem::OffDays));
        bad_cycle.off_days = i32::MAX.to_string();
        assert_eq!(bad_cycle.to_schedule(n, &z), Err(TimingProblem::OffDays));
        bad_cycle.off_days = "7".into();

        for bad_dose in ["0", "-1", "NaN", "inf", "two"] {
            bad_cycle.cycle_dose_units = bad_dose.into();
            assert_eq!(
                bad_cycle.to_schedule(n, &z),
                Err(TimingProblem::DoseUnits),
                "{bad_dose}"
            );
        }

        // Phased validation cases
        let mut bad_phased = phased_form.clone();
        bad_phased.phases.clear();
        assert_eq!(bad_phased.to_schedule(n, &z), Err(TimingProblem::Phases));

        // All rest stages -> invalid (no active stage)
        let mut all_rest = phased_form.clone();
        all_rest.phases[0].times = "   ".into();
        all_rest.phases[2].times = "".into();
        assert_eq!(all_rest.to_schedule(n, &z), Err(TimingProblem::Phases));

        let mut bad_stage_days = phased_form.clone();
        bad_stage_days.phases[0].duration_days = "0".into();
        assert_eq!(bad_stage_days.to_schedule(n, &z), Err(TimingProblem::PhaseDays));

        let mut bad_stage_time = phased_form.clone();
        bad_stage_time.phases[0].times = "bogus".into();
        assert_eq!(bad_stage_time.to_schedule(n, &z), Err(TimingProblem::PhaseTimes));

        let mut bad_stage_dose = phased_form;
        bad_stage_dose.phases[0].dose_units = "0".into();
        assert_eq!(
            bad_stage_dose.to_schedule(n, &z),
            Err(TimingProblem::PhaseDoseUnits)
        );
    }
}

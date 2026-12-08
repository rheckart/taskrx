//! Anchored Plans generating human-approved Proposals (ADR 0024).
//!
//! A `Plan` holds a named, profile-scoped anchor moment `T0` and steps tying coordinated
//! Reminders to offsets from `T0`. Creating a `Plan` or shifting `T0` never mutates Reminders by
//! itself: `plan_proposals` produces explicit `PlanProposal`s that the person reviews and
//! approves before ordinary Reminder schedule updates or `OccurrenceOverride`s (ADR 0013) are
//! written. `next_occurrences` remains strictly single-Reminder pure, and ADR 0014's ban on
//! external `Notice`s moving medications remains untouched.

use std::collections::{HashMap, HashSet};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Span, ToSpan};

use crate::domain::{
    InstanceStatus, MAX_MOMENT_MS, MoveRefusal, OccurrenceOverride, Plan, PlanStepAction,
    PlanStepOffset, Reminder, ReminderInstance, ReminderKind, ScheduleTimes, is_paused_at,
    move_refusal, normalize_profile_id, parse_civil_date,
};
use crate::schedule::{effective_zone, is_base_scheduled_moment, next_occurrences};
use crate::sweep::GRACE_PERIOD_MS;

const MINUTE_MS: i64 = 60_000;
const OVERRIDE_WINDOW_MS: i64 = 35 * 24 * 60 * 60_000;
const OVERRIDE_WINDOW_COUNT: i64 = 4096;

/// Concrete Reminder mutation proposed by one step of an anchored [`Plan`].
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum PlanProposedChange {
    /// Update the Reminder's concrete Schedule (allowed for both Medications and Tasks upon user approval).
    UpdateSchedule { schedule: ScheduleTimes },
    /// Move one occurrence via `OccurrenceOverride` (ADR 0013; Tasks only, validated by `move_refusal`).
    AddOverride {
        occurrence_override: OccurrenceOverride,
    },
}

/// Why a [`PlanProposal`] cannot currently be applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PlanProposalRefusal {
    ReminderNotFound,
    ReminderStopped,
    ProfileMismatch,
    InvalidOffset,
    UnsupportedSchedule,
    NoChange,
    InThePast,
    NoOccurrence,
    Move { reason: MoveRefusal },
}

impl PlanProposalRefusal {
    pub fn wire(self) -> &'static str {
        match self {
            Self::ReminderNotFound => "reminderNotFound",
            Self::ReminderStopped => "reminderStopped",
            Self::ProfileMismatch => "profileMismatch",
            Self::InvalidOffset => "invalidOffset",
            Self::UnsupportedSchedule => "unsupportedSchedule",
            Self::NoChange => "noChange",
            Self::InThePast => "inThePast",
            Self::NoOccurrence => "noOccurrence",
            Self::Move { reason } => reason.wire(),
        }
    }
}

/// One human-reviewed change proposed by an anchored [`Plan`] step.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PlanProposal {
    pub plan_id: String,
    pub profile_id: String,
    pub step_id: String,
    pub reminder_id: String,
    pub reminder_name: Option<String>,
    pub reminder_kind: Option<ReminderKind>,
    pub label: Option<String>,
    pub proposed_at: Option<i64>,
    pub proposed_date: Option<String>,
    pub change: Option<PlanProposedChange>,
    pub refusal: Option<PlanProposalRefusal>,
}

impl PlanProposal {
    /// Whether this proposal has a concrete change and no refusal preventing application.
    pub fn applies(&self) -> bool {
        self.change.is_some() && self.refusal.is_none()
    }
}

fn parse_hh_mm(raw: &str) -> Option<(i8, i8)> {
    let (h, m) = raw.trim().split_once(':')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !(1..=2).contains(&h.len()) || m.len() != 2 || !digits(h) || !digits(m) {
        return None;
    }
    let hour: i8 = h.parse().ok()?;
    let minute: i8 = m.parse().ok()?;
    (hour <= 23 && minute <= 59).then_some((hour, minute))
}

fn format_civil_date(date: Date) -> String {
    format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())
}

fn format_hh_mm(hour: i8, minute: i8) -> String {
    format!("{hour:02}:{minute:02}")
}

/// Validates a [`Plan`] before persisting it to `EventStore`.
pub fn validate_plan(plan: &Plan) -> Result<(), String> {
    if plan.id.trim().is_empty() {
        return Err("Plan id cannot be empty".to_string());
    }
    if plan.user_id.trim().is_empty() {
        return Err("Plan user_id cannot be empty".to_string());
    }
    if plan.name.trim().is_empty() {
        return Err("Plan name cannot be empty".to_string());
    }
    if !(-MAX_MOMENT_MS..=MAX_MOMENT_MS).contains(&plan.anchor_at) {
        return Err("Plan anchor_at is out of valid timestamp range".to_string());
    }
    if let Some(date) = &plan.anchor_date
        && parse_civil_date(date.trim()).is_none()
    {
        return Err(format!(
            "Plan anchor_date '{date}' must be a valid YYYY-MM-DD civil date"
        ));
    }
    let mut seen_steps = HashSet::new();
    for step in &plan.steps {
        let step_id = step.id.trim();
        if step_id.is_empty() {
            return Err("Plan step id cannot be empty".to_string());
        }
        if !seen_steps.insert(step_id.to_string()) {
            return Err(format!("Duplicate plan step id '{step_id}'"));
        }
        if step.reminder_id.trim().is_empty() {
            return Err(format!("Plan step '{step_id}' reminder_id cannot be empty"));
        }
        if let PlanStepOffset::CivilDayTime { time, .. } = &step.offset
            && parse_hh_mm(time).is_none()
        {
            return Err(format!(
                "Plan step '{step_id}' time '{time}' must be valid HH:MM"
            ));
        }
    }
    Ok(())
}

fn resolve_step_target(
    plan: &Plan,
    offset: &PlanStepOffset,
    tz: &TimeZone,
) -> Option<(i64, Date, String)> {
    match offset {
        PlanStepOffset::MinutesFromAnchor { offset_minutes } => {
            let delta_ms = offset_minutes.checked_mul(MINUTE_MS)?;
            let target_ms = plan.anchor_at.checked_add(delta_ms)?;
            if !(-MAX_MOMENT_MS..=MAX_MOMENT_MS).contains(&target_ms) {
                return None;
            }
            let zoned = jiff::Timestamp::from_millisecond(target_ms)
                .ok()?
                .to_zoned(tz.clone());
            let day = zoned.date();
            let t = zoned.time();
            Some((target_ms, day, format_hh_mm(t.hour(), t.minute())))
        }
        PlanStepOffset::CivilDayTime { offset_days, time } => {
            let (hour, minute) = parse_hh_mm(time)?;
            let base_day = match &plan.anchor_date {
                Some(raw) => parse_civil_date(raw.trim())?,
                None => {
                    if !(-MAX_MOMENT_MS..=MAX_MOMENT_MS).contains(&plan.anchor_at) {
                        return None;
                    }
                    jiff::Timestamp::from_millisecond(plan.anchor_at)
                        .ok()?
                        .to_zoned(tz.clone())
                        .date()
                }
            };
            let span = Span::new().try_days(*offset_days).ok()?;
            let target_day = base_day.checked_add(span).ok()?;
            let target_ms = target_day
                .at(hour, minute, 0, 0)
                .to_zoned(tz.clone())
                .ok()?
                .timestamp()
                .as_millisecond();
            if !(-MAX_MOMENT_MS..=MAX_MOMENT_MS).contains(&target_ms) {
                return None;
            }
            Some((target_ms, target_day, format_hh_mm(hour, minute)))
        }
    }
}

fn start_of_day(date: Date, tz: &TimeZone) -> Option<i64> {
    Some(date.to_zoned(tz.clone()).ok()?.timestamp().as_millisecond())
}

fn end_of_day(date: Date, tz: &TimeZone) -> Option<i64> {
    let next = date.checked_add(1.days()).ok()?;
    let next_start = next.to_zoned(tz.clone()).ok()?.timestamp().as_millisecond();
    Some(next_start - 1)
}

fn settled(reminder_id: &str, moment: i64, now: i64, instances: &[ReminderInstance]) -> bool {
    now - moment > GRACE_PERIOD_MS
        || instances.iter().any(|i| {
            i.reminder_id == reminder_id
                && i.scheduled_time == moment
                && matches!(
                    i.status,
                    InstanceStatus::Completed | InstanceStatus::Skipped | InstanceStatus::Missed
                )
        })
}

fn choose_override_source(
    reminder: &Reminder,
    target_day: Date,
    pivot: i64,
    now: i64,
    instances: &[ReminderInstance],
    tz: &TimeZone,
) -> Option<i64> {
    let window_occs: Vec<i64> =
        next_occurrences(reminder, pivot - OVERRIDE_WINDOW_MS, OVERRIDE_WINDOW_COUNT, tz)
            .unwrap_or_default()
            .into_iter()
            .map(|o| o.fire_at)
            .filter(|m| *m <= pivot)
            .collect();

    // Prefer an occurrence on `target_day` itself: unsettled first, else settled (so an already
    // answered occurrence on `target_day` surfaces `AlreadyAnswered` rather than silently moving
    // an earlier day's occurrence).
    if let Some(day_start) = start_of_day(target_day, tz) {
        let on_day: Vec<i64> = window_occs
            .iter()
            .copied()
            .filter(|m| *m >= day_start && *m <= pivot)
            .collect();
        if let Some(last_open) = on_day
            .iter()
            .copied()
            .rev()
            .find(|m| !settled(&reminder.id, *m, now, instances))
        {
            return Some(last_open);
        }
        if let Some(&last_day) = on_day.last() {
            return Some(last_day);
        }
    }

    if let Some(last_open) = window_occs
        .iter()
        .copied()
        .rev()
        .find(|m| !settled(&reminder.id, *m, now, instances))
    {
        return Some(last_open);
    }
    next_occurrences(reminder, pivot, 1, tz)
        .ok()?
        .first()
        .map(|o| o.fire_at)
}

/// Pure planner: given an anchored `Plan`, current `reminders`, `instances`, `now`, and device
/// `tz`, derives human-reviewed [`PlanProposal`]s for each step in the Plan without mutating any
/// Reminder.
pub fn plan_proposals(
    plan: &Plan,
    reminders: &[Reminder],
    instances: &[ReminderInstance],
    now: i64,
    tz: &TimeZone,
) -> Vec<PlanProposal> {
    if !plan.active {
        return Vec::new();
    }
    let plan_profile = normalize_profile_id(Some(&plan.profile_id));
    let by_id: HashMap<&str, &Reminder> = reminders.iter().map(|r| (r.id.as_str(), r)).collect();

    let mut out = Vec::with_capacity(plan.steps.len());
    for step in &plan.steps {
        let trimmed_step_id = step.id.trim().to_string();
        let trimmed_reminder_id = step.reminder_id.trim().to_string();
        let trimmed_label = step
            .label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let base = |reminder: Option<&Reminder>,
                    proposed_at: Option<i64>,
                    proposed_date: Option<String>,
                    change: Option<PlanProposedChange>,
                    refusal: Option<PlanProposalRefusal>| PlanProposal {
            plan_id: plan.id.trim().to_string(),
            profile_id: plan_profile.clone(),
            step_id: trimmed_step_id.clone(),
            reminder_id: reminder
                .map(|r| r.id.clone())
                .unwrap_or_else(|| trimmed_reminder_id.clone()),
            reminder_name: reminder.map(|r| r.name.clone()),
            reminder_kind: reminder.map(|r| r.kind),
            label: trimmed_label.clone(),
            proposed_at,
            proposed_date,
            change,
            refusal,
        };

        let Some(&reminder) = by_id.get(trimmed_reminder_id.as_str()) else {
            out.push(base(
                None,
                None,
                None,
                None,
                Some(PlanProposalRefusal::ReminderNotFound),
            ));
            continue;
        };
        if !reminder.active {
            out.push(base(
                Some(reminder),
                None,
                None,
                None,
                Some(PlanProposalRefusal::ReminderStopped),
            ));
            continue;
        }
        if normalize_profile_id(Some(&reminder.profile_id)) != plan_profile {
            out.push(base(
                Some(reminder),
                None,
                None,
                None,
                Some(PlanProposalRefusal::ProfileMismatch),
            ));
            continue;
        }

        let eff_tz = effective_zone(reminder, tz);
        let Some((proposed_at, target_day, hh_mm)) = resolve_step_target(plan, &step.offset, &eff_tz)
        else {
            out.push(base(
                Some(reminder),
                None,
                None,
                None,
                Some(PlanProposalRefusal::InvalidOffset),
            ));
            continue;
        };
        let proposed_date = format_civil_date(target_day);

        match step.action {
            PlanStepAction::UpdateSchedule => {
                let proposed_schedule = match &reminder.schedule {
                    ScheduleTimes::Once { .. } | ScheduleTimes::None => {
                        if proposed_at <= now {
                            out.push(base(
                                Some(reminder),
                                Some(proposed_at),
                                Some(proposed_date),
                                None,
                                Some(PlanProposalRefusal::InThePast),
                            ));
                            continue;
                        }
                        ScheduleTimes::Once { at: proposed_at }
                    }
                    ScheduleTimes::Interval { hours, .. } => {
                        if *hours <= 0 {
                            out.push(base(
                                Some(reminder),
                                Some(proposed_at),
                                Some(proposed_date),
                                None,
                                Some(PlanProposalRefusal::UnsupportedSchedule),
                            ));
                            continue;
                        }
                        ScheduleTimes::Interval {
                            hours: *hours,
                            start_at: proposed_at,
                        }
                    }
                    ScheduleTimes::Cycle {
                        active_days,
                        off_days,
                        times,
                        dose_units,
                        ..
                    } => ScheduleTimes::Cycle {
                        anchor_date: proposed_date.clone(),
                        active_days: *active_days,
                        off_days: *off_days,
                        times: times.clone(),
                        dose_units: *dose_units,
                    },
                    ScheduleTimes::Phased { phases, .. } => ScheduleTimes::Phased {
                        anchor_date: proposed_date.clone(),
                        phases: phases.clone(),
                    },
                    ScheduleTimes::Daily { .. } => ScheduleTimes::Daily {
                        times: vec![hh_mm],
                    },
                    ScheduleTimes::Weekly { .. } => ScheduleTimes::Weekly {
                        days_of_week: vec![i32::from(
                            target_day.weekday().to_sunday_zero_offset(),
                        )],
                        times: vec![hh_mm],
                    },
                    ScheduleTimes::Monthly { .. } => ScheduleTimes::Monthly {
                        days_of_month: vec![i32::from(target_day.day())],
                        times: vec![hh_mm],
                    },
                    ScheduleTimes::AsNeeded { .. } => {
                        out.push(base(
                            Some(reminder),
                            Some(proposed_at),
                            Some(proposed_date),
                            None,
                            Some(PlanProposalRefusal::UnsupportedSchedule),
                        ));
                        continue;
                    }
                };

                if !crate::parser::is_well_formed_schedule(&proposed_schedule) {
                    out.push(base(
                        Some(reminder),
                        Some(proposed_at),
                        Some(proposed_date),
                        None,
                        Some(PlanProposalRefusal::UnsupportedSchedule),
                    ));
                } else if proposed_schedule == reminder.schedule {
                    out.push(base(
                        Some(reminder),
                        Some(proposed_at),
                        Some(proposed_date),
                        None,
                        Some(PlanProposalRefusal::NoChange),
                    ));
                } else {
                    out.push(base(
                        Some(reminder),
                        Some(proposed_at),
                        Some(proposed_date),
                        Some(PlanProposedChange::UpdateSchedule {
                            schedule: proposed_schedule,
                        }),
                        None,
                    ));
                }
            }
            PlanStepAction::OverrideOccurrence => {
                if reminder.kind != ReminderKind::Task {
                    out.push(base(
                        Some(reminder),
                        Some(proposed_at),
                        Some(proposed_date),
                        None,
                        Some(PlanProposalRefusal::Move {
                            reason: MoveRefusal::NotATask,
                        }),
                    ));
                    continue;
                }
                let is_live_override = |o: &OccurrenceOverride| {
                    o.to > o.from
                        && !is_paused_at(&reminder.pauses, o.from)
                        && !is_paused_at(&reminder.pauses, o.to)
                        && is_base_scheduled_moment(reminder, o.from, &eff_tz)
                };
                // Already aligned via an existing live (non-orphaned) override targeting `proposed_at`.
                if reminder
                    .overrides
                    .iter()
                    .any(|o| o.to == proposed_at && is_live_override(o))
                {
                    out.push(base(
                        Some(reminder),
                        Some(proposed_at),
                        Some(proposed_date),
                        None,
                        Some(PlanProposalRefusal::NoChange),
                    ));
                    continue;
                }
                let Some(pivot) = end_of_day(target_day, &eff_tz) else {
                    out.push(base(
                        Some(reminder),
                        Some(proposed_at),
                        Some(proposed_date),
                        None,
                        Some(PlanProposalRefusal::InvalidOffset),
                    ));
                    continue;
                };
                let chosen =
                    choose_override_source(reminder, target_day, pivot, now, instances, &eff_tz);
                let Some(chosen_moment) = chosen else {
                    out.push(base(
                        Some(reminder),
                        Some(proposed_at),
                        Some(proposed_date),
                        None,
                        Some(PlanProposalRefusal::NoOccurrence),
                    ));
                    continue;
                };
                if chosen_moment == proposed_at {
                    out.push(base(
                        Some(reminder),
                        Some(proposed_at),
                        Some(proposed_date),
                        None,
                        Some(PlanProposalRefusal::NoChange),
                    ));
                    continue;
                }
                // If `chosen_moment` is already the target of a live (non-orphaned) override,
                // unwrap back to the underlying base scheduled moment so shifting a Plan replaces
                // the override cleanly without creating an inert override.
                let from = reminder
                    .overrides
                    .iter()
                    .find(|o| o.to == chosen_moment && is_live_override(o))
                    .map_or(chosen_moment, |o| o.from);
                if proposed_at <= now {
                    out.push(base(
                        Some(reminder),
                        Some(proposed_at),
                        Some(proposed_date),
                        None,
                        Some(PlanProposalRefusal::Move {
                            reason: MoveRefusal::InThePast,
                        }),
                    ));
                    continue;
                }
                let at_moment: Vec<ReminderInstance> = instances
                    .iter()
                    .filter(|i| {
                        i.reminder_id == reminder.id
                            && (i.scheduled_time == from || i.scheduled_time == chosen_moment)
                    })
                    .cloned()
                    .collect();
                if let Some(reason) = move_refusal(reminder, from, proposed_at, now, &at_moment) {
                    out.push(base(
                        Some(reminder),
                        Some(proposed_at),
                        Some(proposed_date),
                        None,
                        Some(PlanProposalRefusal::Move { reason }),
                    ));
                    continue;
                }
                let ov = OccurrenceOverride {
                    from,
                    to: proposed_at,
                    notice_id: None,
                };
                out.push(base(
                    Some(reminder),
                    Some(proposed_at),
                    Some(proposed_date),
                    Some(PlanProposedChange::AddOverride {
                        occurrence_override: ov,
                    }),
                    None,
                ));
            }
        }
    }
    out
}

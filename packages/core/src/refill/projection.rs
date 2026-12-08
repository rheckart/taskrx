//! When a medication's supply runs out, and whether to refill. Kotlin:
//! `core/refill/Projection.kt` (the projection the screens show; the server spends supply).

use jiff::tz::TimeZone;

use crate::domain::{Reminder, ReminderKind, ScheduleTimes};
use crate::refill::supply::{DEFAULT_PILLS_PER_DOSE, clean_non_negative_supply};
use crate::schedule::{ScheduledOccurrence, next_occurrences, occurrences_in_window};
use crate::time::local_calendar_days_between;

pub const DEFAULT_REFILL_REMINDER_DAYS: i32 = 7;
/// How far ahead the schedule is walked for the moment the supply runs out.
pub const REFILL_PROJECTION_MAX_OCCURRENCES: i64 = 512;
const REFILL_FLOAT_TOLERANCE: f64 = 1e-9;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum UnprojectableReason {
    NotAMedication,
    Stopped,
    NoSupply,
    NoDoseSize,
}

impl UnprojectableReason {
    pub fn wire(self) -> &'static str {
        match self {
            Self::NotAMedication => "not-a-medication",
            Self::Stopped => "stopped",
            Self::NoSupply => "no-supply",
            Self::NoDoseSize => "no-dose-size",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefillProjection {
    Unprojectable(UnprojectableReason),
    Outlook {
        occurrences_remaining: i64,
        /// The first moment nothing is left for; `None` past what the schedule can be walked for.
        runs_out_at: Option<i64>,
        days_remaining: Option<i32>,
        warning_window_days: i32,
        needs_refill: bool,
    },
}

/// How much supply is needed for one scheduled medication over a given time window.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SupplyNeed {
    pub reminder_id: String,
    pub profile_id: String,
    pub name: String,
    pub dosage: Option<String>,
    pub occurrence_count: i64,
    pub units_needed: f64,
    pub pills_remaining: Option<f64>,
    pub shortfall_units: Option<f64>,
}

fn dose_cost(occ: &ScheduledOccurrence, fallback_per_dose: f64) -> f64 {
    occ.dose_units
        .filter(|u| u.is_finite() && *u > 0.0)
        .unwrap_or(fallback_per_dose)
}

fn can_cover_dose(remaining: f64, cost: f64) -> bool {
    if remaining <= 0.0 || !remaining.is_finite() {
        return false;
    }
    let tol = (remaining * 1e-12).clamp(cost * REFILL_FLOAT_TOLERANCE, cost * 1e-6);
    remaining + tol >= cost
}

fn whole_doses_remaining(remaining: f64, per_dose: f64) -> i64 {
    if remaining <= 0.0 || !remaining.is_finite() {
        return 0;
    }
    let ratio = remaining / per_dose;
    if !ratio.is_finite() {
        return i64::MAX;
    }
    let tol = (ratio * 1e-12).clamp(REFILL_FLOAT_TOLERANCE, 1e-6);
    ((ratio + tol).floor() as i64).max(0)
}

fn step_fallback_dose_units(schedule: &ScheduleTimes) -> Option<f64> {
    if !crate::parser::is_well_formed_schedule(schedule) {
        return None;
    }
    match schedule {
        ScheduleTimes::Cycle { dose_units, .. } => dose_units.filter(|u| u.is_finite() && *u > 0.0),
        ScheduleTimes::Phased { phases, .. } => {
            let mut first: Option<f64> = None;
            for phase in phases {
                if phase.times.is_empty() {
                    continue;
                }
                let units = phase.dose_units.filter(|u| u.is_finite() && *u > 0.0)?;
                if first.is_none() {
                    first = Some(units);
                }
            }
            first
        }
        _ => None,
    }
}

fn validated_refill_inputs(medication: &Reminder) -> Result<(f64, f64), UnprojectableReason> {
    if medication.kind != ReminderKind::Medication {
        return Err(UnprojectableReason::NotAMedication);
    }
    if !medication.active {
        return Err(UnprojectableReason::Stopped);
    }
    let pills_remaining = medication
        .pills_remaining
        .ok_or(UnprojectableReason::NoSupply)?;
    let pills_per_dose = match medication.pills_per_dose {
        Some(p) => Some(p).filter(|p| p.is_finite() && *p > 0.0),
        None => step_fallback_dose_units(&medication.schedule),
    }
    .ok_or(UnprojectableReason::NoDoseSize)?;
    Ok((pills_remaining, pills_per_dose))
}

/// Walks a caller-supplied slice of occurrences to compute when `medication`'s supply runs out.
///
/// When `occurrences` ends before the supply is exhausted (e.g., horizon cap, `Once`, `AsNeeded`,
/// `None`, or an open pause), `runs_out_at` is `None` and the remaining supply is converted into
/// estimated whole doses using `medication.pills_per_dose`.
pub fn project_refill_over_occurrences(
    medication: &Reminder,
    occurrences: &[ScheduledOccurrence],
    now: i64,
    tz: &TimeZone,
) -> RefillProjection {
    let (pills_remaining, pills_per_dose) = match validated_refill_inputs(medication) {
        Ok(pair) => pair,
        Err(reason) => return RefillProjection::Unprojectable(reason),
    };
    let warning_window_days = medication
        .refill_reminder_days
        .unwrap_or(DEFAULT_REFILL_REMINDER_DAYS);

    let mut remaining = if pills_remaining.is_nan() {
        0.0
    } else {
        pills_remaining.max(0.0)
    };
    let mut covered: i64 = 0;
    let mut runs_out_at: Option<i64> = None;

    for occ in occurrences {
        let cost = dose_cost(occ, pills_per_dose);
        if can_cover_dose(remaining, cost) {
            let scale = cost.min(remaining);
            remaining = clean_non_negative_supply(remaining - cost, scale);
            covered += 1;
        } else {
            runs_out_at = Some(occ.fire_at);
            break;
        }
    }

    let occurrences_remaining = if runs_out_at.is_some() {
        covered
    } else {
        covered.saturating_add(whole_doses_remaining(remaining, pills_per_dose))
    };
    let days_remaining = runs_out_at.map(|at| local_calendar_days_between(now, at, tz));
    RefillProjection::Outlook {
        occurrences_remaining,
        runs_out_at,
        days_remaining,
        warning_window_days,
        needs_refill: days_remaining.is_some_and(|d| d <= warning_window_days),
    }
}

pub fn project_refill(medication: &Reminder, now: i64, tz: &TimeZone) -> RefillProjection {
    if let Err(reason) = validated_refill_inputs(medication) {
        return RefillProjection::Unprojectable(reason);
    }
    let occurrences = next_occurrences(
        medication,
        now,
        REFILL_PROJECTION_MAX_OCCURRENCES + 1,
        tz,
    )
    .unwrap_or_default();
    project_refill_over_occurrences(medication, &occurrences, now, tz)
}

/// Computes how much supply is needed over `[from_ms, to_ms]` (both bounds inclusive) for every
/// active scheduled medication with at least one occurrence in the window, sorted deterministically.
pub fn project_supply_needed(
    reminders: &[Reminder],
    from_ms: i64,
    to_ms: i64,
    tz: &TimeZone,
) -> Vec<SupplyNeed> {
    if to_ms < from_ms {
        return Vec::new();
    }
    let mut needs = Vec::new();
    for reminder in reminders {
        if reminder.kind != ReminderKind::Medication || !reminder.active {
            continue;
        }
        if matches!(
            reminder.schedule,
            ScheduleTimes::None | ScheduleTimes::AsNeeded { .. }
        ) {
            continue;
        }
        let occurrences = occurrences_in_window(reminder, from_ms, to_ms, tz);
        if occurrences.is_empty() {
            continue;
        }
        let fallback_dose = reminder
            .pills_per_dose
            .filter(|p| p.is_finite() && *p > 0.0)
            .unwrap_or(DEFAULT_PILLS_PER_DOSE);
        let mut raw_units = 0.0_f64;
        let mut min_scale = f64::INFINITY;
        for occ in &occurrences {
            let cost = dose_cost(occ, fallback_dose);
            raw_units += cost;
            if cost < min_scale {
                min_scale = cost;
            }
        }
        let units_needed = clean_non_negative_supply(raw_units, min_scale);
        let shortfall_units = reminder
            .pills_remaining
            .filter(|rem| rem.is_finite())
            .map(|rem| {
                let available = rem.max(0.0);
                if units_needed <= available + units_needed * REFILL_FLOAT_TOLERANCE {
                    0.0
                } else {
                    let scale = if available > 0.0 && available < min_scale {
                        available
                    } else {
                        min_scale
                    };
                    clean_non_negative_supply(units_needed - available, scale)
                }
            });
        needs.push(SupplyNeed {
            reminder_id: reminder.id.clone(),
            profile_id: reminder.profile_id.clone(),
            name: reminder.name.clone(),
            dosage: reminder.dosage.clone(),
            occurrence_count: occurrences.len() as i64,
            units_needed,
            pills_remaining: reminder.pills_remaining,
            shortfall_units,
        });
    }
    needs.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.reminder_id.cmp(&b.reminder_id))
    });
    needs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{OccurrenceOverride, PauseWindow, Priority, TimezonePolicy};

    fn utc() -> TimeZone {
        TimeZone::UTC
    }

    fn ny() -> TimeZone {
        TimeZone::get("America/New_York").unwrap()
    }

    fn ms(year: i16, month: i8, day: i8, hour: i8, minute: i8, tz: &TimeZone) -> i64 {
        jiff::civil::date(year, month, day)
            .at(hour, minute, 0, 0)
            .to_zoned(tz.clone())
            .unwrap()
            .timestamp()
            .as_millisecond()
    }

    fn med(
        id: &str,
        name: &str,
        schedule: ScheduleTimes,
        pills_remaining: Option<f64>,
        pills_per_dose: Option<f64>,
    ) -> Reminder {
        Reminder {
            id: id.into(),
            user_id: "u1".into(),
            profile_id: crate::domain::default_profile_id(),
            kind: ReminderKind::Medication,
            name: name.into(),
            dosage: Some("10mg".into()),
            instructions: None,
            schedule,
            timezone_policy: TimezonePolicy::FollowLocalClock,
            priority: Priority::Normal,
            tags: Vec::new(),
            pills_remaining,
            pills_per_dose,
            refill_reminder_days: Some(7),
            caregiver_ids: Vec::new(),
            active: true,
            created_at: 0,
            updated_at: 0,
            pauses: Vec::new(),
            overrides: Vec::new(),
            notice_rules: Vec::new(),
        }
    }

    fn occ(fire_at: i64, dose_units: Option<f64>) -> ScheduledOccurrence {
        ScheduledOccurrence {
            occurrence_id: format!("m1:{fire_at}"),
            reminder_id: "m1".into(),
            profile_id: crate::domain::default_profile_id(),
            name: "Prednisone".into(),
            dosage: Some("10mg".into()),
            fire_at,
            dose_units,
        }
    }

    #[test]
    fn walk_refill_handles_variable_doses_and_float_dust() {
        let tz = utc();
        let now = ms(2026, 8, 1, 8, 0, &tz);
        let m = med(
            "m1",
            "Prednisone",
            ScheduleTimes::Daily {
                times: vec!["09:00".into()],
            },
            Some(2.0),
            Some(2.0),
        );

        // Variable doses smaller than pills_per_dose cover MORE occurrences than supply / pills_per_dose
        let slice = vec![
            occ(ms(2026, 8, 1, 9, 0, &tz), Some(0.5)),
            occ(ms(2026, 8, 2, 9, 0, &tz), Some(0.5)),
            occ(ms(2026, 8, 3, 9, 0, &tz), Some(0.5)),
            occ(ms(2026, 8, 4, 9, 0, &tz), Some(0.5)),
            occ(ms(2026, 8, 5, 9, 0, &tz), Some(1.0)),
        ];
        assert_eq!(
            project_refill_over_occurrences(&m, &slice, now, &tz),
            RefillProjection::Outlook {
                occurrences_remaining: 4,
                runs_out_at: Some(ms(2026, 8, 5, 9, 0, &tz)),
                days_remaining: Some(4),
                warning_window_days: 7,
                needs_refill: true,
            }
        );

        // Taper: 0.5 + 1.0 covered (1.5 <= 2.0), third dose of 2.0 is not covered
        let taper = vec![
            occ(ms(2026, 8, 1, 9, 0, &tz), Some(0.5)),
            occ(ms(2026, 8, 2, 9, 0, &tz), Some(1.0)),
            occ(ms(2026, 8, 3, 9, 0, &tz), Some(2.0)),
        ];
        assert_eq!(
            project_refill_over_occurrences(&m, &taper, now, &tz),
            RefillProjection::Outlook {
                occurrences_remaining: 2,
                runs_out_at: Some(ms(2026, 8, 3, 9, 0, &tz)),
                days_remaining: Some(2),
                warning_window_days: 7,
                needs_refill: true,
            }
        );

        // Float dust: 0.3 supply with 0.1 doses covers 3 doses (naive 0.3/0.1 = 2.9999999999999996 -> 2!)
        let dusty = med(
            "m1",
            "Dusty",
            ScheduleTimes::Daily {
                times: vec!["09:00".into()],
            },
            Some(0.3),
            Some(0.1),
        );
        assert_eq!(
            project_refill(&dusty, now, &tz),
            RefillProjection::Outlook {
                occurrences_remaining: 3,
                runs_out_at: Some(ms(2026, 8, 4, 9, 0, &tz)),
                days_remaining: Some(3),
                warning_window_days: 7,
                needs_refill: true,
            }
        );

        // Empty bottle (0.0) with tiny dose (1e-10) must NOT falsely cover due to flat tolerance
        let empty_tiny = med(
            "m1",
            "Tiny",
            ScheduleTimes::Daily {
                times: vec!["09:00".into()],
            },
            Some(0.0),
            Some(1e-10),
        );
        assert_eq!(
            project_refill(&empty_tiny, now, &tz),
            RefillProjection::Outlook {
                occurrences_remaining: 0,
                runs_out_at: Some(ms(2026, 8, 1, 9, 0, &tz)),
                days_remaining: Some(0),
                warning_window_days: 7,
                needs_refill: true,
            }
        );

        // 512 vs 513 boundary on endless interval schedule
        let int_512 = med(
            "m1",
            "Hourly",
            ScheduleTimes::Interval {
                hours: 1,
                start_at: now + 3_600_000,
            },
            Some(512.0),
            Some(1.0),
        );
        let RefillProjection::Outlook {
            occurrences_remaining,
            runs_out_at,
            ..
        } = project_refill(&int_512, now, &tz)
        else {
            panic!("expected Outlook");
        };
        assert_eq!(occurrences_remaining, 512);
        assert_eq!(runs_out_at, Some(now + 513 * 3_600_000));

        let int_513 = med(
            "m1",
            "Hourly",
            ScheduleTimes::Interval {
                hours: 1,
                start_at: now + 3_600_000,
            },
            Some(513.0),
            Some(1.0),
        );
        let RefillProjection::Outlook {
            occurrences_remaining,
            runs_out_at,
            ..
        } = project_refill(&int_513, now, &tz)
        else {
            panic!("expected Outlook");
        };
        assert_eq!(occurrences_remaining, 513);
        assert_eq!(runs_out_at, None);
    }

    #[test]
    fn project_supply_needed_covers_pauses_dst_shortfall_exclusions_and_sorting() {
        let ny_tz = ny();
        // Spring forward weekend in New York (2027-03-14 is 23h day)
        let from_dst = ms(2027, 3, 13, 9, 0, &ny_tz);
        let to_dst = ms(2027, 3, 15, 9, 0, &ny_tz);

        let mut med_b = med(
            "b",
            "Beta",
            ScheduleTimes::Daily {
                times: vec!["09:00".into()],
            },
            Some(0.1),
            Some(0.1),
        );
        med_b.dosage = Some("5mg".into());

        let mut med_a = med(
            "a",
            "alpha",
            ScheduleTimes::Daily {
                times: vec!["09:00".into()],
            },
            Some(10.0),
            Some(1.5),
        );
        // Pause excludes middle day (2027-03-14)
        med_a.pauses = vec![PauseWindow {
            from: ms(2027, 3, 14, 0, 0, &ny_tz),
            until: Some(ms(2027, 3, 15, 0, 0, &ny_tz)),
        }];

        let mut med_untracked = med(
            "c",
            "Gamma",
            ScheduleTimes::Daily {
                times: vec!["09:00".into()],
            },
            None,
            None, // defaults to 1.0
        );
        med_untracked.overrides = vec![OccurrenceOverride {
            from: ms(2027, 3, 14, 9, 0, &ny_tz),
            to: ms(2027, 3, 20, 9, 0, &ny_tz),
            notice_id: None,
        }];

        let mut inactive = med_a.clone();
        inactive.id = "inactive".into();
        inactive.active = false;

        let mut task = med_a.clone();
        task.id = "task".into();
        task.kind = ReminderKind::Task;

        let as_needed = med(
            "prn",
            "Tylenol",
            ScheduleTimes::AsNeeded {
                min_gap_minutes: 240,
                max_per_24h: None,
            },
            Some(20.0),
            Some(1.0),
        );
        let fully_paused = {
            let mut m = med(
                "paused",
                "PausedAll",
                ScheduleTimes::Daily {
                    times: vec!["09:00".into()],
                },
                Some(5.0),
                Some(1.0),
            );
            m.pauses = vec![PauseWindow {
                from: from_dst - 1,
                until: None,
            }];
            m
        };

        let input = vec![
            med_untracked,
            med_b,
            inactive,
            task,
            as_needed,
            fully_paused,
            med_a,
        ];
        let needs = project_supply_needed(&input, from_dst, to_dst, &ny_tz);
        assert_eq!(
            needs.iter().map(|n| n.reminder_id.as_str()).collect::<Vec<_>>(),
            vec!["a", "b", "c"]
        );

        // "a" ("alpha"): 2 unpaused doses (13th, 15th) * 1.5 = 3.0; 10.0 remaining -> shortfall Some(0.0)
        assert_eq!(needs[0].occurrence_count, 2);
        assert_eq!(needs[0].units_needed, 3.0);
        assert_eq!(needs[0].shortfall_units, Some(0.0));

        // "b" ("Beta"): 3 doses across DST * 0.1 = 0.3 (clean!), 0.1 remaining -> shortfall Some(0.2)
        assert_eq!(needs[1].occurrence_count, 3);
        assert_eq!(needs[1].units_needed, 0.3);
        assert_eq!(needs[1].shortfall_units, Some(0.2));

        // "c" ("Gamma"): 14th moved out -> 2 doses * default 1.0 = 2.0, untracked -> shortfall None
        assert_eq!(needs[2].occurrence_count, 2);
        assert_eq!(needs[2].units_needed, 2.0);
        assert_eq!(needs[2].pills_remaining, None);
        assert_eq!(needs[2].shortfall_units, None);

        // Inverted window -> empty
        assert!(project_supply_needed(&input, to_dst, from_dst, &ny_tz).is_empty());

        // Dust snap on shortfall: 0.3 needed, 0.29999999999 available -> Some(0.0)
        let dust_snap = med(
            "snap",
            "Snap",
            ScheduleTimes::Daily {
                times: vec!["09:00".into()],
            },
            Some(0.3 - 1e-11),
            Some(0.1),
        );
        let snap_needs = project_supply_needed(&[dust_snap], from_dst, to_dst, &ny_tz);
        assert_eq!(snap_needs[0].shortfall_units, Some(0.0));
    }

    #[test]
    fn walk_refill_preserves_non_scheduled_and_horizon_exhausted_parity() {
        let tz = utc();
        let now = ms(2026, 8, 1, 8, 0, &tz);

        // Once with enough supply -> runs_out_at None, occurrences_remaining = 3
        let once_enough = med(
            "once1",
            "Once",
            ScheduleTimes::Once {
                at: ms(2026, 8, 2, 9, 0, &tz),
            },
            Some(3.0),
            Some(1.0),
        );
        assert_eq!(
            project_refill(&once_enough, now, &tz),
            RefillProjection::Outlook {
                occurrences_remaining: 3,
                runs_out_at: None,
                days_remaining: None,
                warning_window_days: 7,
                needs_refill: false,
            }
        );

        // Once with 0 supply -> runs_out_at = Some(at)
        let once_empty = med(
            "once0",
            "Once",
            ScheduleTimes::Once {
                at: ms(2026, 8, 2, 9, 0, &tz),
            },
            Some(0.0),
            Some(1.0),
        );
        assert_eq!(
            project_refill(&once_empty, now, &tz),
            RefillProjection::Outlook {
                occurrences_remaining: 0,
                runs_out_at: Some(ms(2026, 8, 2, 9, 0, &tz)),
                days_remaining: Some(1),
                warning_window_days: 7,
                needs_refill: true,
            }
        );

        // Open pause -> runs_out_at None, occurrences_remaining preserved
        let mut paused = med(
            "p1",
            "Paused",
            ScheduleTimes::Daily {
                times: vec!["09:00".into()],
            },
            Some(10.0),
            Some(2.0),
        );
        paused.pauses = vec![PauseWindow {
            from: now - 1000,
            until: None,
        }];
        assert_eq!(
            project_refill(&paused, now, &tz),
            RefillProjection::Outlook {
                occurrences_remaining: 5,
                runs_out_at: None,
                days_remaining: None,
                warning_window_days: 7,
                needs_refill: false,
            }
        );

        // Daily >60d horizon (200 pills) -> runs_out_at None, occurrences_remaining = 200
        let long_daily = med(
            "d200",
            "Daily",
            ScheduleTimes::Daily {
                times: vec!["09:00".into()],
            },
            Some(200.0),
            Some(1.0),
        );
        assert_eq!(
            project_refill(&long_daily, now, &tz),
            RefillProjection::Outlook {
                occurrences_remaining: 200,
                runs_out_at: None,
                days_remaining: None,
                warning_window_days: 7,
                needs_refill: false,
            }
        );
    }
}

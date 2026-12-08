//! Catch up: the week's missed doses and tasks, to answer late. Mirrors the phone's
//! `CatchUpViewModel` and `CatchUpReader`.
//!
//! The phone runs its sweep first, so the rows it reads are already Missed. The desktop records
//! no verdict (ADR 0016): it projects the same window and reads as Missed the moments the sweep
//! would mark, which gives the rows the phone shows after its sweep.

use jiff::tz::TimeZone;
use taskrx_core::catchup::{CATCH_UP_WINDOW_MS, catch_up_days, needs_catch_up};
use taskrx_core::domain::{InstanceStatus, Reminder, ReminderInstance, is_answerable};
use taskrx_core::timeline::{
    DEFAULT_MAX_OCCURRENCES_PER_REMINDER, ProjectTimelineInput, TimelineRow, TimelineWindow,
    project_timeline, timeline_row_key,
};

use super::today::shown_missed;
use crate::data::Data;

#[derive(Debug, Clone, PartialEq)]
pub struct CatchUpDay {
    pub day_start: i64,
    pub rows: Vec<TimelineRow>,
}

/// The days with something to answer, newest first. A row's `status` is Missed whether the
/// server holds it so or the sweep would; `instance_id` is what the server holds, if anything.
pub fn catch_up(data: &Data, profile_id: &str, now: i64, zone: &TimeZone) -> Vec<CatchUpDay> {
    let window = TimelineWindow {
        start: now - CATCH_UP_WINDOW_MS,
        end: now,
    };
    let reminders: Vec<Reminder> = data
        .reminders_for_profile(profile_id)
        .into_iter()
        .cloned()
        .collect();
    let profile_instances: Vec<ReminderInstance> = data
        .instances_for_profile(profile_id)
        .into_iter()
        .cloned()
        .collect();
    let stored: Vec<_> = profile_instances
        .iter()
        .filter(|i| i.scheduled_time >= window.start && i.scheduled_time <= window.end)
        .cloned()
        .collect();
    let missed = shown_missed(&reminders, &profile_instances, now, zone);
    let rows: Vec<TimelineRow> = project_timeline(&ProjectTimelineInput {
        reminders: &reminders,
        instances: &stored,
        window,
        now,
        zone,
        max_occurrences_per_reminder: DEFAULT_MAX_OCCURRENCES_PER_REMINDER,
    })
    .into_iter()
    .map(|mut r| {
        // Only an unanswered row reads as Missed: a moment can hold an answered row beside a
        // stale pending one, and the sweep's verdict on the stale one is not this row's.
        if is_answerable(r.status)
            && missed.contains(&timeline_row_key(&r.reminder_id, r.scheduled_time))
        {
            r.status = InstanceStatus::Missed;
        }
        r
    })
    .collect();
    catch_up_days(&needs_catch_up(&rows), zone)
        .into_iter()
        .map(|d| CatchUpDay {
            day_start: d.day_start,
            rows: d.rows,
        })
        .collect()
}

pub fn total(days: &[CatchUpDay]) -> usize {
    days.iter().map(|d| d.rows.len()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use taskrx_core::domain::{Priority, ReminderKind, ScheduleTimes, default_profile_id};
    use taskrx_core::events::{LegacyInstance, LegacyReminder, LegacySnapshot};

    fn at(local: &str) -> i64 {
        format!("{local}[America/New_York]")
            .parse::<jiff::Zoned>()
            .unwrap()
            .timestamp()
            .as_millisecond()
    }

    fn reminder(created_at: i64) -> LegacyReminder {
        LegacyReminder {
            id: "r1".into(),
            user_id: "u".into(),
            profile_id: default_profile_id(),
            kind: ReminderKind::Medication,
            name: "Zinc".into(),
            rxcui: None,
            dosage: None,
            instructions: None,
            schedule: ScheduleTimes::Daily {
                times: vec!["09:00".into()],
            },
            timezone_policy: taskrx_core::domain::TimezonePolicy::default(),
            priority: Priority::Normal,
            tags: Vec::new(),
            pills_remaining: None,
            pills_per_dose: None,
            refill_reminder_days: None,
            caregiver_ids: Vec::new(),
            active: true,
            created_at,
            updated_at: 1,
            pauses: Vec::new(),
            overrides: Vec::new(),
            notice_rules: Vec::new(),
        }
    }

    #[test]
    fn the_moments_past_grace_and_unanswered_are_listed_by_day_newest_first() {
        let data = Data::from_legacy_snapshot(
            &LegacySnapshot {
                reminders: vec![reminder(at("2026-11-16T00:00"))],
                instances: vec![LegacyInstance {
                    id: "i1".into(),
                    reminder_id: "r1".into(),
                    user_id: "u".into(),
                    reminder_kind: ReminderKind::Medication,
                    scheduled_time: at("2026-11-17T09:00"),
                    status: InstanceStatus::Completed,
                    completed_at: Some(at("2026-11-17T09:00")),
                    snoozed_until: None,
                    snooze_count: 0,
                    notes: None,
                    units_consumed: None,
                    created_at: 1,
                    updated_at: 2,
                }],
                ..LegacySnapshot::default()
            },
            "u",
            at("2026-11-18T10:30"),
        )
        .unwrap();
        let zone = TimeZone::get("America/New_York").unwrap();
        // 10:30 on the 18th: today's 09:00 is inside its grace, the 17th's is answered, and
        // the 16th's was never answered.
        let days = catch_up(&data, "self", at("2026-11-18T10:30"), &zone);
        assert_eq!(days.len(), 1);
        assert_eq!(days[0].day_start, at("2026-11-16T00:00"));
        assert_eq!(days[0].rows[0].status, InstanceStatus::Missed);
        assert_eq!(days[0].rows[0].instance_id, None);
        assert_eq!(total(&days), 1);
        // Past today's grace, it joins, on a newer day first.
        let later = catch_up(&data, "self", at("2026-11-18T11:30"), &zone);
        assert_eq!(later[0].day_start, at("2026-11-18T00:00"));
        assert_eq!(total(&later), 2);
    }

    #[test]
    fn an_answered_moment_is_not_listed_beside_a_stale_pending_row() {
        let moment = at("2026-11-16T09:00");
        let instance = |id: &str, status: InstanceStatus, updated: i64| LegacyInstance {
            id: id.into(),
            reminder_id: "r1".into(),
            user_id: "u".into(),
            reminder_kind: ReminderKind::Medication,
            scheduled_time: moment,
            status,
            completed_at: (status == InstanceStatus::Completed).then_some(moment),
            snoozed_until: None,
            snooze_count: 0,
            notes: None,
            units_consumed: None,
            created_at: 1,
            updated_at: updated,
        };
        let data = Data::from_legacy_snapshot(
            &LegacySnapshot {
                reminders: vec![reminder(at("2026-11-16T00:00"))],
                instances: vec![
                    instance("old", InstanceStatus::Pending, 1),
                    instance("taken", InstanceStatus::Completed, 2),
                ],
                ..LegacySnapshot::default()
            },
            "u",
            at("2026-11-16T12:00"),
        )
        .unwrap();
        let zone = TimeZone::get("America/New_York").unwrap();
        let days = catch_up(&data, "self", at("2026-11-16T12:00"), &zone);
        assert_eq!(total(&days), 0, "{days:?}");
    }

    #[test]
    fn catch_up_is_scoped_per_profile() {
        let mut mom = reminder(at("2026-11-16T00:00"));
        mom.id = "r_mom".into();
        mom.profile_id = "mom".into();
        mom.name = "Aspirin".into();
        let data = Data::from_legacy_snapshot(
            &LegacySnapshot {
                reminders: vec![reminder(at("2026-11-17T00:00")), mom],
                ..LegacySnapshot::default()
            },
            "u",
            at("2026-11-17T12:00"),
        )
        .unwrap();
        let zone = TimeZone::get("America/New_York").unwrap();
        let self_days = catch_up(&data, "self", at("2026-11-17T12:00"), &zone);
        assert_eq!(total(&self_days), 1);
        assert_eq!(self_days[0].rows[0].reminder_id, "r1");

        let mom_days = catch_up(&data, "mom", at("2026-11-17T12:00"), &zone);
        assert_eq!(total(&mom_days), 2);
        assert!(mom_days.iter().all(|d| d.rows.iter().all(|r| r.reminder_id == "r_mom")));
    }
}

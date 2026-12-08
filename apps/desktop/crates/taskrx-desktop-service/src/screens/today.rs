//! Today: the day's medications and the Tasks tab. Mirrors the phone's `TodayViewModel.load`.
//!
//! One difference, by ADR 0016: the phone runs the missed sweep and records its verdicts, and the
//! desktop never records one. It runs the same planner and shows a past-grace moment as Missed,
//! while the row underneath stays what the server holds, so answering it is still allowed.

use std::collections::{BTreeSet, HashMap, HashSet};

use jiff::tz::TimeZone;
use taskrx_core::asneeded::{AsNeededStatus, as_needed_of, as_needed_status, takings};
use taskrx_core::domain::{
    InstanceStatus, Reminder, ReminderInstance, ReminderKind, ScheduleTimes, is_answerable,
};
use taskrx_core::spacing::{SpacingStatus, spacing_statuses_for_profile};
use taskrx_core::sweep::{
    GRACE_PERIOD_MS, PlanMissedSweepInput, SWEEP_LOOKBACK_MS, plan_missed_sweep,
};
use taskrx_core::tasks::{TasksTabInput, assemble_tasks_tab, task_window};
use taskrx_core::time::local_day_bounds;
use taskrx_core::timeline::{
    DEFAULT_MAX_OCCURRENCES_PER_REMINDER, ProjectTimelineInput, TimelineRow, TimelineWindow,
    project_timeline, timeline_row_key,
};
use taskrx_core::undo::undoable_instance_ids;

use crate::data::Data;

const DAY_MS: i64 = 86_400_000;

/// One row as drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub row: TimelineRow,
    /// What the row reads as: Missed for a moment past its grace with no answer, else its status.
    pub shown: InstanceStatus,
    /// The answer on it can be taken back from the row.
    pub undoable: bool,
    /// Active user-declared spacing wait on this row's Reminder at `now` (ADR 0024).
    /// Strictly arithmetic of user-declared gaps; zero clinical adjudication.
    pub spacing_status: Option<SpacingStatus>,
}

impl Row {
    pub fn is_answerable(&self) -> bool {
        is_answerable(self.row.status)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskDay {
    pub day_start: i64,
    pub rows: Vec<Row>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsNeeded {
    pub reminder_id: String,
    pub name: String,
    pub dosage: Option<String>,
    pub status: AsNeededStatus,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Today {
    /// 0 is today, -1 yesterday. Medications never look ahead of today.
    pub day_offset: i32,
    /// Local midnight of the day shown.
    pub day_start: i64,
    /// The day's medication rows, in order.
    pub medications: Vec<Row>,
    pub overdue: Vec<Row>,
    pub due_today: Vec<Row>,
    pub upcoming: Vec<TaskDay>,
    /// Active as-needed medications, by name.
    pub as_needed: Vec<AsNeeded>,
    /// Active user-declared spacing waits for this Profile at `now` (ADR 0024).
    pub spacing_statuses: Vec<SpacingStatus>,
    /// The tab to open on when the person has not picked one: Tasks for someone with no
    /// medication to take.
    pub opens_on: ReminderKind,
    pub open_notices: usize,
}

impl Today {
    /// Rows still wanting an answer, for each tab's badge: the day's medications, and the Tasks
    /// tab's Overdue with today's answerable rows.
    pub fn to_do(&self, kind: ReminderKind) -> usize {
        match kind {
            ReminderKind::Medication => self
                .medications
                .iter()
                .filter(|r| r.is_answerable())
                .count(),
            ReminderKind::Task => {
                self.overdue.len() + self.due_today.iter().filter(|r| r.is_answerable()).count()
            }
        }
    }
}

pub struct TodayInput<'a> {
    pub data: &'a Data,
    pub profile_id: &'a str,
    pub now: i64,
    pub zone: &'a TimeZone,
    pub day_offset: i32,
}

pub fn today(input: &TodayInput) -> Today {
    let TodayInput {
        data,
        profile_id,
        now,
        zone,
        ..
    } = *input;
    let offset = input.day_offset.min(0);
    let day = local_day_bounds(now, offset, zone);
    let reminders: Vec<Reminder> = data
        .reminders_for_profile(profile_id)
        .into_iter()
        .cloned()
        .collect();
    let instances: Vec<ReminderInstance> = data
        .instances_for_profile(profile_id)
        .into_iter()
        .cloned()
        .collect();

    let projected = project_timeline(&ProjectTimelineInput {
        reminders: &reminders,
        instances: &instances,
        window: TimelineWindow {
            start: day.start,
            end: day.end,
        },
        now,
        zone,
        max_occurrences_per_reminder: DEFAULT_MAX_OCCURRENCES_PER_REMINDER,
    });

    // The phone's two reads: the Instances inside the fortnight, and the task rows before it.
    let window = task_window(now, zone);
    let inside: Vec<_> = instances
        .iter()
        .filter(|i| i.scheduled_time >= window.start && i.scheduled_time <= window.end)
        .cloned()
        .collect();
    let older: Vec<_> = instances
        .iter()
        .filter(|i| i.reminder_kind == ReminderKind::Task && i.scheduled_time < window.start)
        .cloned()
        .collect();
    let sections = assemble_tasks_tab(&TasksTabInput {
        reminders: &reminders,
        instances: &inside,
        older_instances: &older,
        now,
        zone,
    });

    let undoable = undoable_instance_ids(
        projected
            .iter()
            .chain(&sections.overdue)
            .chain(&sections.due_today)
            .chain(sections.upcoming.iter().flat_map(|d| &d.rows)),
        &reminders,
        zone,
    );
    let missed = shown_missed(&reminders, &instances, now, zone);
    let spacing_rules = data.active_spacing_rules_for_profile(profile_id);
    let spacing_statuses =
        spacing_statuses_for_profile(&reminders, profile_id, &spacing_rules, &instances, now);
    let spacing_by_reminder: HashMap<&str, &SpacingStatus> = if offset == 0 {
        spacing_statuses
            .iter()
            .map(|s| (s.reminder_id.as_str(), s))
            .collect()
    } else {
        HashMap::new()
    };
    let row = |r: &TimelineRow| draw(r, &missed, &undoable, &spacing_by_reminder);

    let medications: Vec<Row> = projected
        .iter()
        .filter(|r| r.kind == ReminderKind::Medication)
        .map(row)
        .collect();
    let no_medications = !reminders
        .iter()
        .any(|r| r.kind == ReminderKind::Medication && r.active)
        && !medications.iter().any(Row::is_answerable);

    Today {
        day_offset: offset,
        day_start: day.start,
        overdue: sections.overdue.iter().map(row).collect(),
        due_today: sections.due_today.iter().map(row).collect(),
        upcoming: sections
            .upcoming
            .iter()
            .map(|d| TaskDay {
                day_start: d.day_start,
                rows: d.rows.iter().map(row).collect(),
            })
            .collect(),
        medications,
        as_needed: as_needed(&reminders, &instances, now),
        spacing_statuses,
        opens_on: if no_medications {
            ReminderKind::Task
        } else {
            ReminderKind::Medication
        },
        open_notices: data.open_notices(),
    }
}

fn draw(
    r: &TimelineRow,
    missed: &HashSet<String>,
    undoable: &BTreeSet<String>,
    spacing_by_reminder: &HashMap<&str, &SpacingStatus>,
) -> Row {
    let past_grace = missed.contains(&timeline_row_key(&r.reminder_id, r.scheduled_time));
    let spacing_status = if is_answerable(r.status) {
        spacing_by_reminder
            .get(r.reminder_id.as_str())
            .copied()
            .cloned()
    } else {
        None
    };
    Row {
        shown: if past_grace && is_answerable(r.status) {
            InstanceStatus::Missed
        } else {
            r.status
        },
        undoable: r
            .instance_id
            .as_ref()
            .is_some_and(|id| undoable.contains(id)),
        spacing_status,
        row: r.clone(),
    }
}

/// The moments the phone's sweep would record as Missed, read and never written.
pub(crate) fn shown_missed(
    reminders: &[Reminder],
    instances: &[ReminderInstance],
    now: i64,
    zone: &TimeZone,
) -> HashSet<String> {
    let recent: Vec<_> = instances
        .iter()
        .filter(|i| i.scheduled_time >= now - SWEEP_LOOKBACK_MS && i.scheduled_time <= now)
        .cloned()
        .collect();
    plan_missed_sweep(&PlanMissedSweepInput {
        reminders,
        instances: &recent,
        now,
        grace_period_ms: GRACE_PERIOD_MS,
        lookback_ms: SWEEP_LOOKBACK_MS,
        zone,
    })
    .into_iter()
    .map(|v| timeline_row_key(&v.reminder_id, v.scheduled_time))
    .collect()
}

fn as_needed(reminders: &[Reminder], instances: &[ReminderInstance], now: i64) -> Vec<AsNeeded> {
    // Two days back by the Instance's own moment, as on the phone: room for a time moved later.
    let recent: Vec<_> = instances
        .iter()
        .filter(|i| i.scheduled_time >= now - 2 * DAY_MS)
        .cloned()
        .collect();
    let mut list: Vec<AsNeeded> = reminders
        .iter()
        .filter(|r| r.active && r.kind == ReminderKind::Medication)
        .filter(|r| matches!(r.schedule, ScheduleTimes::AsNeeded { .. }))
        .filter_map(|r| {
            let (gap, max) = as_needed_of(r)?;
            Some(AsNeeded {
                reminder_id: r.id.clone(),
                name: r.name.clone(),
                dosage: r.dosage.clone(),
                status: as_needed_status(gap, max, &takings(&recent, &r.id), now),
            })
        })
        .collect();
    list.sort_by_cached_key(|a| a.name.to_lowercase());
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use taskrx_core::domain::{Priority, SpacingRule, TimezonePolicy, default_profile_id};
    use taskrx_core::events::{EventStore, LegacyInstance, LegacyReminder, LegacySnapshot, MasterKey};

    fn at(local: &str) -> i64 {
        format!("{local}[America/New_York]")
            .parse::<jiff::Zoned>()
            .unwrap()
            .timestamp()
            .as_millisecond()
    }

    fn reminder(local_id: &str, kind: ReminderKind, name: &str, schedule: ScheduleTimes) -> LegacyReminder {
        LegacyReminder {
            id: local_id.into(),
            user_id: "user_1".into(),
            profile_id: default_profile_id(),
            kind,
            name: name.into(),
            rxcui: None,
            dosage: None,
            instructions: None,
            schedule,
            timezone_policy: TimezonePolicy::default(),
            priority: Priority::Normal,
            tags: Vec::new(),
            pills_remaining: None,
            pills_per_dose: None,
            refill_reminder_days: None,
            caregiver_ids: Vec::new(),
            active: true,
            created_at: at("2026-11-01T00:00"),
            updated_at: 1,
            pauses: Vec::new(),
            overrides: Vec::new(),
            notice_rules: Vec::new(),
        }
    }

    fn instance(
        local_id: &str,
        parent: &str,
        scheduled: i64,
        status: InstanceStatus,
        completed: Option<i64>,
    ) -> LegacyInstance {
        LegacyInstance {
            id: local_id.into(),
            reminder_id: parent.into(),
            user_id: "user_1".into(),
            reminder_kind: ReminderKind::Medication,
            scheduled_time: scheduled,
            status,
            completed_at: completed,
            snoozed_until: None,
            snooze_count: 0,
            notes: None,
            units_consumed: None,
            created_at: 1,
            updated_at: 2,
        }
    }

    fn data() -> Data {
        Data::from_legacy_snapshot(
            &LegacySnapshot {
                reminders: vec![
                    reminder(
                        "r1",
                        ReminderKind::Medication,
                        "Flonase",
                        ScheduleTimes::Daily {
                            times: vec!["09:00".into(), "21:00".into()],
                        },
                    ),
                    reminder(
                        "r2",
                        ReminderKind::Medication,
                        "advil",
                        ScheduleTimes::AsNeeded {
                            min_gap_minutes: 240,
                            max_per_24h: None,
                        },
                    ),
                    reminder(
                        "r3",
                        ReminderKind::Medication,
                        "Zinc",
                        ScheduleTimes::Daily {
                            times: vec!["13:00".into()],
                        },
                    ),
                ],
                instances: vec![
                    instance(
                        "i1",
                        "r3",
                        at("2026-11-18T13:00"),
                        InstanceStatus::Completed,
                        Some(at("2026-11-18T13:05")),
                    ),
                    instance(
                        "i2",
                        "r2",
                        at("2026-11-18T20:00"),
                        InstanceStatus::Completed,
                        Some(at("2026-11-18T20:00")),
                    ),
                ],
                ..LegacySnapshot::default()
            },
            "user_1",
            at("2026-11-18T22:00"),
        )
        .unwrap()
    }

    fn view(now: i64, day_offset: i32) -> Today {
        let zone = TimeZone::get("America/New_York").unwrap();
        today(&TodayInput {
            data: &data(),
            profile_id: "self",
            now,
            zone: &zone,
            day_offset,
        })
    }

    #[test]
    fn the_day_reads_past_grace_as_missed_without_changing_the_row() {
        let t = view(at("2026-11-18T22:00"), 0);
        let rows: Vec<_> = t
            .medications
            .iter()
            .map(|r| (r.row.name.as_str(), r.row.status, r.shown, r.undoable))
            .collect();
        assert_eq!(
            rows,
            vec![
                (
                    "Flonase",
                    InstanceStatus::Pending,
                    InstanceStatus::Missed,
                    false
                ),
                (
                    "Zinc",
                    InstanceStatus::Completed,
                    InstanceStatus::Completed,
                    true
                ),
                // A taking of an as-needed medication is a recorded row of the day, as on the
                // phone, and not one to take back from the row: it was never a scheduled moment.
                (
                    "advil",
                    InstanceStatus::Completed,
                    InstanceStatus::Completed,
                    false
                ),
                (
                    "Flonase",
                    InstanceStatus::Pending,
                    InstanceStatus::Pending,
                    false
                ),
            ]
        );
        assert_eq!(t.to_do(ReminderKind::Medication), 2);
        assert_eq!(t.opens_on, ReminderKind::Medication);
    }

    #[test]
    fn the_next_row_is_the_soonest_unanswered_ahead() {
        let t = view(at("2026-11-18T12:00"), 0);
        let next: Vec<_> = t
            .medications
            .iter()
            .filter(|r| r.row.is_next)
            .map(|r| (r.row.name.as_str(), r.row.scheduled_time))
            .collect();
        // Zinc at 13:00 is already answered, so the next is the evening Flonase.
        assert_eq!(next, vec![("Flonase", at("2026-11-18T21:00"))]);
    }

    #[test]
    fn as_needed_counts_from_the_last_taking() {
        let t = view(at("2026-11-18T22:00"), 0);
        assert_eq!(t.as_needed.len(), 1);
        assert_eq!(t.as_needed[0].name, "advil");
        assert_eq!(t.as_needed[0].status.ready_at, Some(at("2026-11-19T00:00")));
    }

    #[test]
    fn medications_never_look_ahead_of_today() {
        let t = view(at("2026-11-18T22:00"), 2);
        assert_eq!(t.day_offset, 0);
        let yesterday = view(at("2026-11-18T22:00"), -1);
        assert_eq!(yesterday.day_start, at("2026-11-17T00:00"));
        assert!(
            yesterday
                .medications
                .iter()
                .all(|r| r.shown == InstanceStatus::Missed
                    || r.row.status != InstanceStatus::Pending)
        );
    }

    #[test]
    fn today_projects_each_profile_independently() {
        let mut mom_task = reminder(
            "r_mom_task",
            ReminderKind::Task,
            "Book PT",
            ScheduleTimes::Daily {
                times: vec!["11:00".into()],
            },
        );
        mom_task.profile_id = "mom".into();
        let mut mom_prn = reminder(
            "r_mom_prn",
            ReminderKind::Medication,
            "Tylenol",
            ScheduleTimes::AsNeeded {
                min_gap_minutes: 240,
                max_per_24h: None,
            },
        );
        mom_prn.profile_id = "mom".into();
        mom_prn.active = false;

        let d = Data::from_legacy_snapshot(
            &LegacySnapshot {
                reminders: vec![
                    reminder(
                        "r_self",
                        ReminderKind::Medication,
                        "Flonase",
                        ScheduleTimes::Daily {
                            times: vec!["09:00".into()],
                        },
                    ),
                    mom_task,
                    mom_prn,
                ],
                ..LegacySnapshot::default()
            },
            "user_1",
            at("2026-11-18T10:00"),
        )
        .unwrap();

        let zone = TimeZone::get("America/New_York").unwrap();
        let now = at("2026-11-18T10:00");
        let self_today = today(&TodayInput {
            data: &d,
            profile_id: "self",
            now,
            zone: &zone,
            day_offset: 0,
        });
        assert_eq!(self_today.medications.len(), 1);
        assert_eq!(self_today.medications[0].row.name, "Flonase");
        assert!(self_today.due_today.is_empty());
        assert_eq!(self_today.opens_on, ReminderKind::Medication);

        let mom_today = today(&TodayInput {
            data: &d,
            profile_id: "mom",
            now,
            zone: &zone,
            day_offset: 0,
        });
        assert!(mom_today.medications.is_empty());
        assert_eq!(mom_today.due_today.len(), 1);
        assert_eq!(mom_today.due_today[0].row.name, "Book PT");
        assert_eq!(mom_today.opens_on, ReminderKind::Task);
    }

    #[test]
    fn today_attaches_spacing_status_to_waiting_partner_rows() {
        let store = EventStore::open_in_memory(MasterKey::generate(), "dev_test").unwrap();
        let now = at("2026-11-18T09:00");
        store
            .import_legacy_snapshot(
                &LegacySnapshot {
                    reminders: vec![
                        reminder(
                            "r_thyroid",
                            ReminderKind::Medication,
                            "Levothyroxine",
                            ScheduleTimes::Daily {
                                times: vec!["08:00".into()],
                            },
                        ),
                        reminder(
                            "r_calcium",
                            ReminderKind::Medication,
                            "Calcium",
                            ScheduleTimes::Daily {
                                times: vec!["10:00".into()],
                            },
                        ),
                    ],
                    instances: vec![instance(
                        "i_thyroid",
                        "r_thyroid",
                        at("2026-11-18T08:00"),
                        InstanceStatus::Completed,
                        Some(at("2026-11-18T08:00")),
                    )],
                    ..LegacySnapshot::default()
                },
                now,
            )
            .unwrap();
        store
            .upsert_spacing_rule(
                &SpacingRule {
                    id: "sr1".into(),
                    user_id: "user_1".into(),
                    profile_id: "self".into(),
                    reminder_a_id: "r_thyroid".into(),
                    reminder_b_id: "r_calcium".into(),
                    min_gap_minutes: 240,
                    label: Some("4 hours apart".into()),
                    active: true,
                    created_at: now,
                    updated_at: now,
                },
                now,
            )
            .unwrap();

        let data = Data::from_store(&store, "user_1").unwrap();
        let zone = TimeZone::get("America/New_York").unwrap();
        let t = today(&TodayInput {
            data: &data,
            profile_id: "self",
            now,
            zone: &zone,
            day_offset: 0,
        });
        assert_eq!(t.spacing_statuses.len(), 1);
        let calcium_row = t
            .medications
            .iter()
            .find(|r| r.row.reminder_id == "r_calcium")
            .unwrap();
        let status = calcium_row.spacing_status.as_ref().unwrap();
        assert_eq!(status.ready_at, Some(at("2026-11-18T12:00")));

        // After 12:00, wait has elapsed and clears.
        let t_later = today(&TodayInput {
            data: &data,
            profile_id: "self",
            now: at("2026-11-18T12:00"),
            zone: &zone,
            day_offset: 0,
        });
        assert!(t_later.spacing_statuses.is_empty());
        assert!(
            t_later
                .medications
                .iter()
                .find(|r| r.row.reminder_id == "r_calcium")
                .unwrap()
                .spacing_status
                .is_none()
        );
    }
}

//! The Tasks tab: Overdue, Due today and Upcoming, and the rows they are made from.
//! Kotlin: `core/tasks/TaskSections.kt`, `TasksTab.kt`.

use std::collections::{BTreeMap, HashMap, HashSet};

use jiff::tz::TimeZone;

use crate::domain::{InstanceStatus, Reminder, ReminderInstance, ReminderKind};
use crate::schedule::latest_occurrence_before;
use crate::sweep::{GRACE_PERIOD_MS, snooze_ran_out};
use crate::time::local_day_bounds;
use crate::timeline::{
    ProjectTimelineInput, TimelineRow, TimelineWindow, project_timeline, timeline_row_key,
};

/// One local day of Upcoming rows.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct UpcomingDay {
    pub day_start: i64,
    pub rows: Vec<TimelineRow>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TaskSections {
    pub overdue: Vec<TimelineRow>,
    pub due_today: Vec<TimelineRow>,
    pub upcoming: Vec<UpcomingDay>,
}

fn not_next(row: &TimelineRow) -> TimelineRow {
    TimelineRow {
        is_next: false,
        ..row.clone()
    }
}

fn task_moment(row: &TimelineRow) -> i64 {
    if row.status == InstanceStatus::Snoozed {
        row.snoozed_until.unwrap_or(row.scheduled_time)
    } else {
        row.scheduled_time
    }
}

fn by_task_moment(a: &TimelineRow, b: &TimelineRow) -> std::cmp::Ordering {
    task_moment(a)
        .cmp(&task_moment(b))
        .then_with(|| a.scheduled_time.cmp(&b.scheduled_time))
        .then_with(|| a.reminder_id.cmp(&b.reminder_id))
}

fn settle_expired_snooze(instance: &ReminderInstance, now: i64) -> InstanceStatus {
    if instance.status == InstanceStatus::Snoozed && snooze_ran_out(instance, now, GRACE_PERIOD_MS)
    {
        InstanceStatus::Missed
    } else {
        instance.status
    }
}

/// The three sections from the task rows of a wide window. Medication rows are ignored. Overdue
/// is one row per task (its latest past-due pending or missed moment), most overdue first, with
/// no lookback of its own; no row carries NEXT.
pub fn section_tasks(rows: &[TimelineRow], now: i64, tz: &TimeZone) -> TaskSections {
    let tasks: Vec<&TimelineRow> = rows
        .iter()
        .filter(|r| r.kind == ReminderKind::Task)
        .collect();
    let today = local_day_bounds(now, 0, tz);
    let horizon_end = local_day_bounds(now, 7, tz).end;

    // Grouped in first-seen order; within a group the first of equal latest moments wins.
    let mut groups: Vec<(&str, &TimelineRow)> = Vec::new();
    for row in tasks.iter().filter(|r| {
        r.scheduled_time < now
            && matches!(r.status, InstanceStatus::Missed | InstanceStatus::Pending)
    }) {
        match groups.iter_mut().find(|(id, _)| *id == row.reminder_id) {
            Some((_, latest)) => {
                if row.scheduled_time > latest.scheduled_time {
                    *latest = row;
                }
            }
            None => groups.push((&row.reminder_id, row)),
        }
    }
    let mut overdue: Vec<TimelineRow> = groups.iter().map(|(_, r)| not_next(r)).collect();
    overdue.sort_by_key(|r| r.scheduled_time);

    let taken: HashSet<String> = overdue
        .iter()
        .map(|r| timeline_row_key(&r.reminder_id, r.scheduled_time))
        .collect();
    let mut due_today: Vec<TimelineRow> = tasks
        .iter()
        .filter(|r| {
            let m = task_moment(r);
            m >= today.start && m <= today.end
        })
        .filter(|r| !taken.contains(&timeline_row_key(&r.reminder_id, r.scheduled_time)))
        .map(|r| not_next(r))
        .collect();
    due_today.sort_by(by_task_moment);

    let mut days: BTreeMap<i64, Vec<TimelineRow>> = BTreeMap::new();
    for row in tasks.iter().filter(|r| {
        let m = task_moment(r);
        m > today.end && m <= horizon_end
    }) {
        days.entry(local_day_bounds(task_moment(row), 0, tz).start)
            .or_default()
            .push(not_next(row));
    }
    let upcoming = days
        .into_iter()
        .map(|(day_start, mut rows)| {
            rows.sort_by(by_task_moment);
            UpcomingDay { day_start, rows }
        })
        .collect();

    TaskSections {
        overdue,
        due_today,
        upcoming,
    }
}

/// The most moments one Reminder may contribute to the Tasks tab's fortnight.
pub const TASK_WINDOW_MAX_OCCURRENCES: i64 = 512;

/// The window the Tasks tab projects: seven local days back through the end of day seven ahead.
pub fn task_window(now: i64, tz: &TimeZone) -> TimelineWindow {
    TimelineWindow {
        start: local_day_bounds(now, -7, tz).start,
        end: local_day_bounds(now, 7, tz).end,
    }
}

pub struct TasksTabInput<'a> {
    /// Every Reminder, of either Kind, active or not.
    pub reminders: &'a [Reminder],
    /// The Instances inside [`task_window`]. Medication rows are ignored.
    pub instances: &'a [ReminderInstance],
    /// The task Instances scheduled before [`task_window`].
    pub older_instances: &'a [ReminderInstance],
    pub now: i64,
    pub zone: &'a TimeZone,
}

/// The Tasks tab's sections: the fortnight's projection, the stored task rows from before it
/// (an old snooze nobody came back to read as missed), and one invented row at the latest
/// moment of an active task that has no row there at all.
pub fn assemble_tasks_tab(input: &TasksTabInput) -> TaskSections {
    let window = task_window(input.now, input.zone);
    let tasks: Vec<Reminder> = input
        .reminders
        .iter()
        .filter(|r| r.kind == ReminderKind::Task)
        .cloned()
        .collect();
    let by_id: HashMap<&str, &Reminder> = tasks.iter().map(|r| (r.id.as_str(), r)).collect();
    let inside: Vec<ReminderInstance> = input
        .instances
        .iter()
        .filter(|i| i.reminder_kind == ReminderKind::Task)
        .map(|instance| {
            let settled = settle_expired_snooze(instance, input.now);
            if settled == instance.status {
                instance.clone()
            } else {
                ReminderInstance {
                    status: settled,
                    ..instance.clone()
                }
            }
        })
        .collect();

    let projected = project_timeline(&ProjectTimelineInput {
        reminders: &tasks,
        instances: &inside,
        window,
        now: input.now,
        zone: input.zone,
        max_occurrences_per_reminder: TASK_WINDOW_MAX_OCCURRENCES,
    });

    let older: Vec<TimelineRow> = input
        .older_instances
        .iter()
        .filter(|i| i.reminder_kind == ReminderKind::Task && i.scheduled_time < window.start)
        .filter_map(|instance| {
            let reminder = by_id.get(instance.reminder_id.as_str())?;
            let status = settle_expired_snooze(instance, input.now);
            Some(TimelineRow {
                reminder_id: reminder.id.clone(),
                instance_id: Some(instance.id.clone()),
                profile_id: reminder.profile_id.clone(),
                name: reminder.name.clone(),
                dosage: reminder.dosage.clone(),
                kind: reminder.kind,
                scheduled_time: instance.scheduled_time,
                status,
                snoozed_until: instance.snoozed_until,
                is_next: false,
                completed_at: instance
                    .completed_at
                    .filter(|_| status == InstanceStatus::Completed),
                dose_units: None,
            })
        })
        .collect();

    let older_keys: HashSet<String> = older
        .iter()
        .map(|r| timeline_row_key(&r.reminder_id, r.scheduled_time))
        .collect();
    let invented: Vec<TimelineRow> = tasks
        .iter()
        .filter(|r| r.active)
        .filter_map(|reminder| {
            let latest = latest_occurrence_before(reminder, input.now, input.zone)?;
            if latest.fire_at < reminder.created_at || latest.fire_at >= window.start {
                return None;
            }
            // Any stored row at that moment already says what became of it.
            if older_keys.contains(&timeline_row_key(&reminder.id, latest.fire_at)) {
                return None;
            }
            Some(TimelineRow {
                reminder_id: reminder.id.clone(),
                instance_id: None,
                profile_id: reminder.profile_id.clone(),
                name: reminder.name.clone(),
                dosage: reminder.dosage.clone(),
                kind: reminder.kind,
                scheduled_time: latest.fire_at,
                status: InstanceStatus::Pending,
                snoozed_until: None,
                is_next: false,
                completed_at: None,
                dose_units: None,
            })
        })
        .collect();

    let keep_row = |row: &TimelineRow| {
        let is_inactive = by_id
            .get(row.reminder_id.as_str())
            .is_some_and(|r| !r.active);
        !is_inactive || matches!(row.status, InstanceStatus::Completed | InstanceStatus::Skipped)
    };

    let all: Vec<TimelineRow> = projected
        .into_iter()
        .filter(keep_row)
        .chain(older.into_iter().filter(keep_row))
        .chain(invented)
        .collect();
    section_tasks(&all, input.now, input.zone)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Priority, ScheduleTimes, TimezonePolicy};

    fn task(id: &str, active: bool, scheduled_at: i64) -> Reminder {
        Reminder {
            id: id.to_string(),
            user_id: "u1".to_string(),
            profile_id: crate::domain::default_profile_id(),
            kind: ReminderKind::Task,
            name: id.to_string(),
            dosage: None,
            instructions: None,
            schedule: ScheduleTimes::Once { at: scheduled_at },
            timezone_policy: TimezonePolicy::FollowLocalClock,
            priority: Priority::Normal,
            tags: Vec::new(),
            pills_remaining: None,
            pills_per_dose: None,
            refill_reminder_days: None,
            caregiver_ids: Vec::new(),
            active,
            created_at: scheduled_at - 86_400_000,
            updated_at: scheduled_at,
            pauses: Vec::new(),
            overrides: Vec::new(),
            notice_rules: Vec::new(),
        }
    }

    fn inst(
        id: &str,
        reminder_id: &str,
        scheduled_time: i64,
        status: InstanceStatus,
        snoozed_until: Option<i64>,
    ) -> ReminderInstance {
        ReminderInstance {
            id: id.to_string(),
            reminder_id: reminder_id.to_string(),
            user_id: "u1".to_string(),
            reminder_kind: ReminderKind::Task,
            scheduled_time,
            status,
            completed_at: (status == InstanceStatus::Completed).then_some(scheduled_time + 1_000),
            snoozed_until,
            snooze_count: i32::from(status == InstanceStatus::Snoozed),
            notes: None,
            units_consumed: None,
            created_at: scheduled_time,
            updated_at: scheduled_time + 1_000,
        }
    }

    #[test]
    fn inactive_tasks_drop_open_instances_across_older_and_in_window() {
        let tz = TimeZone::UTC;
        let day = 1_787_140_800_000_i64; // 2026-08-20T12:00:00Z
        let old = day - 30 * 86_400_000;
        let today_morn = day - 3_600_000;
        let today_eve = day + 3_600_000;
        let tomorrow = day + 86_400_000;

        let reminders = vec![
            task("del-old-pending", false, old),
            task("del-old-snoozed", false, old),
            task("del-old-missed", false, old),
            task("del-win-pending", false, today_morn),
            task("del-win-snoozed", false, tomorrow),
        ];
        let older = vec![
            inst("i1", "del-old-pending", old, InstanceStatus::Pending, None),
            inst(
                "i2",
                "del-old-snoozed",
                old,
                InstanceStatus::Snoozed,
                Some(today_eve),
            ),
            inst("i3", "del-old-missed", old, InstanceStatus::Missed, None),
        ];
        let inside = vec![
            inst(
                "i4",
                "del-win-pending",
                today_morn,
                InstanceStatus::Pending,
                None,
            ),
            inst(
                "i5",
                "del-win-snoozed",
                today_morn,
                InstanceStatus::Snoozed,
                Some(tomorrow),
            ),
        ];

        let sections = assemble_tasks_tab(&TasksTabInput {
            reminders: &reminders,
            instances: &inside,
            older_instances: &older,
            now: day,
            zone: &tz,
        });

        assert!(sections.overdue.is_empty());
        assert!(sections.due_today.is_empty());
        assert!(sections.upcoming.is_empty());
    }

    #[test]
    fn inactive_tasks_preserve_completed_and_skipped_history() {
        let tz = TimeZone::UTC;
        let day = 1_787_140_800_000_i64;
        let today_morn = day - 3_600_000;
        let today_noon = day;

        let reminders = vec![
            task("del-done", false, today_morn),
            task("del-skip", false, today_noon),
        ];
        let inside = vec![
            inst(
                "i1",
                "del-done",
                today_morn,
                InstanceStatus::Completed,
                None,
            ),
            inst("i2", "del-skip", today_noon, InstanceStatus::Skipped, None),
        ];

        let sections = assemble_tasks_tab(&TasksTabInput {
            reminders: &reminders,
            instances: &inside,
            older_instances: &[],
            now: day,
            zone: &tz,
        });

        assert!(sections.overdue.is_empty());
        assert!(sections.upcoming.is_empty());
        let ids: Vec<&str> = sections
            .due_today
            .iter()
            .map(|r| r.reminder_id.as_str())
            .collect();
        assert_eq!(ids, vec!["del-done", "del-skip"]);
    }
}

//! The Backlog: active commitments with no moment (ADR 0002). Mirrors the phone's
//! `BacklogViewModel`: both Kinds, stopped ones left out, each with when it was last done.
//!
//! Two things the phone does not have yet, because a press here records at once and the item
//! stays put: a record made in the last few minutes is said on the row with a way to take it
//! back, and recording it again asks first (see [`RECORD_AGAIN_MS`]). Today's as-needed Take
//! now works the same way, from the same [`last_record`].

use taskrx_core::backlog::is_backlog;
use taskrx_core::domain::{InstanceStatus, Reminder};

use crate::data::Data;

/// How long a record stays "just recorded" on its row: Undo is offered, and recording the same
/// item again takes a second press. Three presses seconds apart once made three doses. The
/// Backlog's Taken or Done and Today's as-needed Take now both use it.
pub const RECORD_AGAIN_MS: i64 = 5 * 60_000;

#[derive(Debug, Clone, PartialEq)]
pub struct BacklogEntry {
    pub reminder: Reminder,
    /// When it was last completed, if ever.
    pub last_done: Option<i64>,
    /// The Instance that completion is.
    pub last_instance: Option<String>,
}

impl BacklogEntry {
    /// The last record, while it is recent enough to take back: its Instance and when.
    pub fn just_recorded(&self, now: i64) -> Option<(&str, i64)> {
        let at = self.last_done?;
        let id = self.last_instance.as_deref()?;
        (now - at < RECORD_AGAIN_MS).then_some((id, at))
    }
}

/// A reminder's latest completed Instance, from any device: when, and which. Ties go to the
/// larger id, so the time shown and the record Undo takes back are always the same one.
pub fn last_record(data: &Data, reminder_id: &str) -> Option<(i64, String)> {
    data.instances
        .iter()
        .filter(|i| i.reminder_id == reminder_id && i.status == InstanceStatus::Completed)
        .filter_map(|i| i.completed_at.map(|at| (at, i.id.clone())))
        .max()
}

/// [`last_record`] while it is recent enough to take back: its Instance and when.
pub fn just_recorded(data: &Data, reminder_id: &str, now: i64) -> Option<(String, i64)> {
    let (at, id) = last_record(data, reminder_id)?;
    (now - at < RECORD_AGAIN_MS).then_some((id, at))
}

pub fn backlog(data: &Data, profile_id: &str) -> Vec<BacklogEntry> {
    data.reminders_for_profile(profile_id)
        .into_iter()
        .filter(|r| r.active && is_backlog(r))
        .map(|r| {
            let last = last_record(data, &r.id);
            BacklogEntry {
                reminder: r.clone(),
                last_done: last.as_ref().map(|(at, _)| *at),
                last_instance: last.map(|(_, id)| id),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use taskrx_core::domain::{
        Priority, ReminderKind, ScheduleTimes, TimezonePolicy, default_profile_id,
    };
    use taskrx_core::events::{LegacyInstance, LegacyReminder, LegacySnapshot};

    fn reminder(
        id: &str,
        kind: ReminderKind,
        schedule: ScheduleTimes,
        active: bool,
    ) -> LegacyReminder {
        LegacyReminder {
            id: id.into(),
            user_id: "u".into(),
            profile_id: default_profile_id(),
            kind,
            name: id.into(),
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
            active,
            created_at: 1,
            updated_at: 1,
            pauses: Vec::new(),
            overrides: Vec::new(),
            notice_rules: Vec::new(),
        }
    }

    fn done(id: &str, parent: &str, at: i64) -> LegacyInstance {
        LegacyInstance {
            id: id.into(),
            reminder_id: parent.into(),
            user_id: "u".into(),
            reminder_kind: ReminderKind::Task,
            scheduled_time: at,
            status: InstanceStatus::Completed,
            completed_at: Some(at),
            snoozed_until: None,
            snooze_count: 0,
            notes: None,
            units_consumed: None,
            created_at: at,
            updated_at: at,
        }
    }

    #[test]
    fn active_unscheduled_reminders_with_their_last_completion() {
        let data = Data::from_legacy_snapshot(
            &LegacySnapshot {
                reminders: vec![
                    reminder("loose", ReminderKind::Task, ScheduleTimes::None, true),
                    reminder("stopped", ReminderKind::Task, ScheduleTimes::None, false),
                    reminder(
                        "daily",
                        ReminderKind::Task,
                        ScheduleTimes::Daily {
                            times: vec!["09:00".into()],
                        },
                        true,
                    ),
                ],
                instances: vec![done("i1", "loose", 5), done("i2", "loose", 9)],
                ..LegacySnapshot::default()
            },
            "u",
            10,
        )
        .unwrap();
        let entries = backlog(&data, "self");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].reminder.id, "loose");
        assert_eq!(entries[0].last_done, Some(9));
        assert_eq!(entries[0].last_instance.as_deref(), Some("i2"));
    }

    #[test]
    fn a_record_is_just_recorded_for_five_minutes() {
        let data = Data::from_legacy_snapshot(
            &LegacySnapshot {
                reminders: vec![reminder(
                    "loose",
                    ReminderKind::Task,
                    ScheduleTimes::None,
                    true,
                )],
                instances: vec![done("i1", "loose", 1_000_000)],
                ..LegacySnapshot::default()
            },
            "u",
            1_000_001,
        )
        .unwrap();
        let entry = &backlog(&data, "self")[0];
        assert_eq!(
            entry.just_recorded(1_000_000 + 60_000),
            Some(("i1", 1_000_000))
        );
        assert_eq!(entry.just_recorded(1_000_000 + RECORD_AGAIN_MS), None);
    }

    #[test]
    fn backlog_is_isolated_per_profile() {
        let mut mom_loose = reminder("mom_loose", ReminderKind::Medication, ScheduleTimes::None, true);
        mom_loose.profile_id = "mom".into();
        let data = Data::from_legacy_snapshot(
            &LegacySnapshot {
                reminders: vec![
                    reminder("self_loose", ReminderKind::Task, ScheduleTimes::None, true),
                    mom_loose,
                ],
                ..LegacySnapshot::default()
            },
            "u",
            10,
        )
        .unwrap();
        let self_entries = backlog(&data, "self");
        assert_eq!(self_entries.len(), 1);
        assert_eq!(self_entries[0].reminder.id, "self_loose");

        let mom_entries = backlog(&data, "mom");
        assert_eq!(mom_entries.len(), 1);
        assert_eq!(mom_entries[0].reminder.id, "mom_loose");
    }
}

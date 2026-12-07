//! The desktop Companion's projected state, built directly from the local encrypted
//! `taskrx_core::events::EventStore` (offline-first).

use std::collections::HashMap;

use jiff::tz::TimeZone;
use taskrx_core::domain::{Notice, NoticeResolution, Reminder, ReminderInstance};
use taskrx_core::events::{EventStore, LegacySnapshot, MasterKey};
pub use taskrx_core::refill::{SupplyNeed, project_supply_needed};

#[derive(Debug, Clone, Default)]
pub struct Data {
    /// Every Reminder, stopped ones included: their recorded Instances are still history.
    pub reminders: Vec<Reminder>,
    /// Projected Instances; `reminder_id` is the parent's local id.
    pub instances: Vec<ReminderInstance>,
    pub notices: Vec<Notice>,
    reminder_rxcuis: HashMap<String, String>,
}

impl Data {
    /// Projects all Reminders, Instances, Notices, and RxCUIs for `user_id` from `EventStore`.
    pub fn from_store(store: &EventStore, user_id: &str) -> Result<Data, String> {
        let reminders = store
            .list_reminders(user_id, None, true)
            .map_err(|e| format!("reminders: {e}"))?;
        let instances = store
            .list_instances(user_id, None, None, None, None, None)
            .map_err(|e| format!("instances: {e}"))?;
        let notices = store
            .list_notices(user_id, None)
            .map_err(|e| format!("notices: {e}"))?;

        let mut reminder_rxcuis = HashMap::new();
        for reminder in &reminders {
            if let Some(rxcui) = store
                .get_reminder_rxcui(&reminder.id)
                .map_err(|e| format!("rxcui: {e}"))?
            {
                reminder_rxcuis.insert(reminder.id.clone(), rxcui);
            }
        }

        Ok(Data {
            reminders,
            instances,
            notices,
            reminder_rxcuis,
        })
    }

    /// Projects a `LegacySnapshot` through an ephemeral in-memory `EventStore`.
    /// Used by tests and deterministic headless scenes.
    pub fn from_legacy_snapshot(
        snapshot: &LegacySnapshot,
        user_id: &str,
        now_ms: i64,
    ) -> Result<Data, String> {
        let store = EventStore::open_in_memory(MasterKey::generate(), "desktop-scene")
            .map_err(|e| format!("open_in_memory: {e}"))?;
        store
            .import_legacy_snapshot(snapshot, now_ms)
            .map_err(|e| format!("import_legacy_snapshot: {e}"))?;
        Data::from_store(&store, user_id)
    }

    pub fn reminder(&self, local_id: &str) -> Option<&Reminder> {
        self.reminders.iter().find(|r| r.id == local_id)
    }

    pub fn instance(&self, local_id: &str) -> Option<&ReminderInstance> {
        self.instances.iter().find(|i| i.id == local_id)
    }

    pub fn reminder_rxcui(&self, local_id: &str) -> Option<&str> {
        self.reminder_rxcuis.get(local_id).map(String::as_str)
    }

    pub fn notice(&self, local_id: &str) -> Option<&Notice> {
        self.notices.iter().find(|n| n.id == local_id)
    }

    /// Notices still waiting for a decision.
    pub fn open_notices(&self) -> usize {
        self.notices
            .iter()
            .filter(|n| n.resolution == NoticeResolution::None)
            .count()
    }

    /// Projects how much supply is needed over `[from_ms, to_ms]` for active scheduled medications.
    pub fn supply_needed(&self, from_ms: i64, to_ms: i64, tz: &TimeZone) -> Vec<SupplyNeed> {
        project_supply_needed(&self.reminders, from_ms, to_ms, tz)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taskrx_core::domain::{Priority, ReminderKind, ScheduleTimes};
    use taskrx_core::events::{LegacyReminder, LegacySnapshot};

    fn at(local: &str) -> i64 {
        format!("{local}[America/New_York]")
            .parse::<jiff::Zoned>()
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
        active: bool,
    ) -> LegacyReminder {
        LegacyReminder {
            id: id.into(),
            user_id: "u1".into(),
            kind: ReminderKind::Medication,
            name: name.into(),
            rxcui: None,
            dosage: Some("10mg".into()),
            instructions: None,
            schedule,
            priority: Priority::Normal,
            tags: Vec::new(),
            pills_remaining,
            pills_per_dose,
            refill_reminder_days: Some(7),
            caregiver_ids: Vec::new(),
            active,
            created_at: at("2026-11-01T00:00"),
            updated_at: at("2026-11-01T00:00"),
            pauses: Vec::new(),
            overrides: Vec::new(),
            notice_rules: Vec::new(),
        }
    }

    #[test]
    fn supply_needed_projects_active_scheduled_medications_and_shortfalls() {
        let mut task = med(
            "t1",
            "Order refills",
            ScheduleTimes::Daily {
                times: vec!["09:00".into()],
            },
            None,
            None,
            true,
        );
        task.kind = ReminderKind::Task;
        task.dosage = None;

        let data = Data::from_legacy_snapshot(
            &LegacySnapshot {
                reminders: vec![
                    med(
                        "m_short",
                        "Metformin",
                        ScheduleTimes::Daily {
                            times: vec!["08:00".into(), "20:00".into()],
                        },
                        Some(5.0),
                        Some(1.5),
                        true,
                    ),
                    med(
                        "m_enough",
                        "Aspirin",
                        ScheduleTimes::Daily {
                            times: vec!["09:00".into()],
                        },
                        Some(10.0),
                        Some(0.5),
                        true,
                    ),
                    med(
                        "m_untracked",
                        "Lisinopril",
                        ScheduleTimes::Daily {
                            times: vec!["08:00".into()],
                        },
                        None,
                        Some(2.0),
                        true,
                    ),
                    med(
                        "m_prn",
                        "Ibuprofen",
                        ScheduleTimes::AsNeeded {
                            min_gap_minutes: 240,
                            max_per_24h: Some(4),
                        },
                        Some(10.0),
                        Some(1.0),
                        true,
                    ),
                    med("m_backlog", "Meclizine", ScheduleTimes::None, Some(4.0), Some(1.0), true),
                    med(
                        "m_stopped",
                        "StoppedMed",
                        ScheduleTimes::Daily {
                            times: vec!["08:00".into()],
                        },
                        Some(1.0),
                        Some(1.0),
                        false,
                    ),
                    task,
                ],
                ..LegacySnapshot::default()
            },
            "u1",
            at("2026-11-18T00:00"),
        )
        .unwrap();

        let tz = TimeZone::get("America/New_York").unwrap();
        let from_ms = at("2026-11-18T00:00");
        let to_ms = at("2026-11-20T23:59:59");
        let needs = data.supply_needed(from_ms, to_ms, &tz);

        // Sorted deterministically by lowercase name: Aspirin, Lisinopril, Metformin.
        let ids: Vec<&str> = needs.iter().map(|n| n.reminder_id.as_str()).collect();
        assert_eq!(ids, vec!["m_enough", "m_untracked", "m_short"]);

        assert_eq!(needs[0].occurrence_count, 3);
        assert_eq!(needs[0].units_needed, 1.5);
        assert_eq!(needs[0].pills_remaining, Some(10.0));
        assert_eq!(needs[0].shortfall_units, Some(0.0));

        assert_eq!(needs[1].occurrence_count, 3);
        assert_eq!(needs[1].units_needed, 6.0);
        assert_eq!(needs[1].pills_remaining, None);
        assert_eq!(needs[1].shortfall_units, None);

        assert_eq!(needs[2].occurrence_count, 6);
        assert_eq!(needs[2].units_needed, 9.0);
        assert_eq!(needs[2].pills_remaining, Some(5.0));
        assert_eq!(needs[2].shortfall_units, Some(4.0));

        // Inverted window returns empty.
        assert!(data.supply_needed(to_ms, from_ms, &tz).is_empty());

        // Occurrences carry dose_units for medications (None for tasks).
        let med_occs = taskrx_core::schedule::next_occurrences(
            data.reminder("m_short").unwrap(),
            from_ms,
            2,
            &tz,
        )
        .unwrap();
        assert_eq!(med_occs.len(), 2);
        assert!(med_occs.iter().all(|o| o.dose_units == Some(1.5)));

        let task_occs = taskrx_core::schedule::next_occurrences(
            data.reminder("t1").unwrap(),
            from_ms,
            2,
            &tz,
        )
        .unwrap();
        assert_eq!(task_occs.len(), 2);
        assert!(task_occs.iter().all(|o| o.dose_units.is_none()));
    }
}

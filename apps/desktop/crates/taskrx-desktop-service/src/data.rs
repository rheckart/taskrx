//! The desktop Companion's projected state, built directly from the local encrypted
//! `taskrx_core::events::EventStore` (offline-first).

use std::collections::{HashMap, HashSet};

use jiff::tz::TimeZone;
use taskrx_core::domain::{
    DEFAULT_PROFILE_NAME, Notice, NoticeResolution, Profile, Reminder, ReminderInstance,
    default_profile_id, normalize_profile_id,
};
use taskrx_core::events::{EventStore, LegacySnapshot, MasterKey};
pub use taskrx_core::refill::{SupplyNeed, project_supply_needed};

#[derive(Debug, Clone, Default)]
pub struct Data {
    /// Active and archived Profiles for `user_id` (ordered with `"self"` first).
    pub profiles: Vec<Profile>,
    /// Every Reminder, stopped ones included: their recorded Instances are still history.
    pub reminders: Vec<Reminder>,
    /// Projected Instances; `reminder_id` is the parent's local id.
    pub instances: Vec<ReminderInstance>,
    pub notices: Vec<Notice>,
    reminder_rxcuis: HashMap<String, String>,
}

impl Data {
    /// Projects all Profiles, Reminders, Instances, Notices, and RxCUIs for `user_id` from `EventStore`.
    pub fn from_store(store: &EventStore, user_id: &str) -> Result<Data, String> {
        let profiles = store
            .list_profiles(user_id, true)
            .map_err(|e| format!("profiles: {e}"))?;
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
            profiles,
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

    pub fn active_profiles(&self) -> Vec<&Profile> {
        self.profiles.iter().filter(|p| p.active).collect()
    }

    pub fn profile(&self, profile_id: &str) -> Option<&Profile> {
        let trimmed = profile_id.trim();
        if trimmed.is_empty() {
            return None;
        }
        self.profiles.iter().find(|p| p.id == trimmed)
    }

    /// Resolves `profile_id` to an active profile in `self.profiles`, falling back to `"self"`.
    pub fn resolve_active_profile_id(&self, profile_id: &str) -> String {
        let trimmed = profile_id.trim();
        if !trimmed.is_empty() && self.profiles.iter().any(|p| p.active && p.id == trimmed) {
            trimmed.to_string()
        } else {
            default_profile_id()
        }
    }

    pub fn active_profile_name(&self, profile_id: &str) -> String {
        let resolved = self.resolve_active_profile_id(profile_id);
        self.profile(&resolved)
            .map_or_else(|| DEFAULT_PROFILE_NAME.to_string(), |p| p.name.clone())
    }

    pub fn reminders_for_profile(&self, profile_id: &str) -> Vec<&Reminder> {
        let target = normalize_profile_id(Some(profile_id));
        self.reminders
            .iter()
            .filter(|r| normalize_profile_id(Some(&r.profile_id)) == target)
            .collect()
    }

    pub fn instances_for_profile(&self, profile_id: &str) -> Vec<&ReminderInstance> {
        let reminder_ids: HashSet<&str> = self
            .reminders_for_profile(profile_id)
            .into_iter()
            .map(|r| r.id.as_str())
            .collect();
        self.instances
            .iter()
            .filter(|i| reminder_ids.contains(i.reminder_id.as_str()))
            .collect()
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

    /// Projects how much supply is needed over `[from_ms, to_ms]` for one Profile's active scheduled medications.
    pub fn supply_needed_for_profile(
        &self,
        profile_id: &str,
        from_ms: i64,
        to_ms: i64,
        tz: &TimeZone,
    ) -> Vec<SupplyNeed> {
        let scoped: Vec<Reminder> = self
            .reminders_for_profile(profile_id)
            .into_iter()
            .cloned()
            .collect();
        project_supply_needed(&scoped, from_ms, to_ms, tz)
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
            profile_id: default_profile_id(),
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

    #[test]
    fn profiles_and_supply_needed_are_isolated_per_profile() {
        let store = EventStore::open_in_memory(MasterKey::generate(), "dev_test").unwrap();
        let now = at("2026-11-18T00:00");
        store
            .upsert_profile(
                &Profile {
                    id: "mom".into(),
                    user_id: "u1".into(),
                    name: "Mom".into(),
                    active: true,
                    created_at: now,
                    updated_at: now,
                },
                now,
            )
            .unwrap();
        store
            .upsert_profile(
                &Profile {
                    id: "leo".into(),
                    user_id: "u1".into(),
                    name: "Leo".into(),
                    active: true,
                    created_at: now,
                    updated_at: now,
                },
                now,
            )
            .unwrap();
        store.archive_profile("leo", now + 10, now + 10).unwrap();

        let mut self_med = med(
            "m_self",
            "Metformin",
            ScheduleTimes::Daily {
                times: vec!["08:00".into()],
            },
            Some(10.0),
            Some(1.0),
            true,
        );
        self_med.profile_id = "self".into();
        let mut mom_med = med(
            "m_mom",
            "Metformin",
            ScheduleTimes::Daily {
                times: vec!["08:00".into(), "20:00".into()],
            },
            Some(2.0),
            Some(2.0),
            true,
        );
        mom_med.profile_id = "mom".into();
        store
            .import_legacy_snapshot(
                &LegacySnapshot {
                    reminders: vec![self_med, mom_med],
                    ..LegacySnapshot::default()
                },
                now + 20,
            )
            .unwrap();

        let data = Data::from_store(&store, "u1").unwrap();
        assert_eq!(data.profiles.len(), 3);
        let active_ids: Vec<&str> = data.active_profiles().iter().map(|p| p.id.as_str()).collect();
        assert_eq!(active_ids, vec!["self", "mom"]);
        assert_eq!(data.resolve_active_profile_id("mom"), "mom");
        assert_eq!(data.resolve_active_profile_id("leo"), "self");
        assert_eq!(data.resolve_active_profile_id("missing"), "self");

        assert_eq!(
            data.reminders_for_profile("self")
                .iter()
                .map(|r| r.id.as_str())
                .collect::<Vec<_>>(),
            vec!["m_self"]
        );
        assert_eq!(
            data.reminders_for_profile("mom")
                .iter()
                .map(|r| r.id.as_str())
                .collect::<Vec<_>>(),
            vec!["m_mom"]
        );

        let tz = TimeZone::get("America/New_York").unwrap();
        let from_ms = at("2026-11-18T00:00");
        let to_ms = at("2026-11-19T23:59:59");
        let self_needs = data.supply_needed_for_profile("self", from_ms, to_ms, &tz);
        assert_eq!(self_needs.len(), 1);
        assert_eq!(self_needs[0].reminder_id, "m_self");
        assert_eq!(self_needs[0].units_needed, 2.0);
        assert_eq!(self_needs[0].shortfall_units, Some(0.0));

        let mom_needs = data.supply_needed_for_profile("mom", from_ms, to_ms, &tz);
        assert_eq!(mom_needs.len(), 1);
        assert_eq!(mom_needs[0].reminder_id, "m_mom");
        assert_eq!(mom_needs[0].units_needed, 8.0);
        assert_eq!(mom_needs[0].shortfall_units, Some(6.0));
    }
}

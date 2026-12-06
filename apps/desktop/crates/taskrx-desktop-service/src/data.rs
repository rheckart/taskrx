//! The desktop Companion's projected state, built directly from the local encrypted
//! `taskrx_core::events::EventStore` (offline-first).

use std::collections::HashMap;

use taskrx_core::domain::{Notice, NoticeResolution, Reminder, ReminderInstance};
use taskrx_core::events::{EventStore, LegacySnapshot, MasterKey};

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
}

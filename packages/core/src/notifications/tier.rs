//! Tier — the delivery guarantee a Reminder's notifications get (ADR 0003).
//! Kotlin: `core/notifications/Tier.kt`.

use crate::domain::{Reminder, ReminderKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, uniffi::Enum)]
pub enum Tier {
    Medication,
    Task,
}

impl Tier {
    pub const ALL: &'static [Tier] = &[Tier::Medication, Tier::Task];

    pub fn wire(self) -> &'static str {
        match self {
            Tier::Medication => "medication",
            Tier::Task => "task",
        }
    }
}

pub const TIERS: [Tier; 2] = [Tier::Medication, Tier::Task];

/// The Tier a Reminder of `kind` is delivered on.
pub fn tier_for(kind: ReminderKind) -> Tier {
    match kind {
        ReminderKind::Medication => Tier::Medication,
        ReminderKind::Task => Tier::Task,
    }
}

/// Whether a Reminder is eligible for the bounded medication Horizon.
pub fn enters_medication_horizon(reminder: &Reminder) -> bool {
    tier_for(reminder.kind) == Tier::Medication
}

/// Whether a Reminder is eligible for the task Horizon.
pub fn enters_task_horizon(reminder: &Reminder) -> bool {
    tier_for(reminder.kind) == Tier::Task
}

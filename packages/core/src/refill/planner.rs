//! The Refill Reminder: what to raise, and when. Kotlin: `core/refill/Planner.kt`.

use jiff::tz::TimeZone;

use crate::domain::{Priority, Reminder, ReminderKind, ScheduleTimes, TimezonePolicy};
use crate::refill::projection::{RefillProjection, project_refill};

pub struct PlanRefillOptions<'a> {
    pub refill_reminder_id: String,
    pub now: i64,
    pub zone: &'a TimeZone,
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum RefillDecision {
    NoRefill,
    Needed { refill_reminder: Reminder },
}

/// What a Refill Reminder for `medication` is called.
pub fn refill_reminder_name(medication: &Reminder) -> String {
    format!("Refill {}", medication.name)
}

/// The Refill Reminder to raise for `medication`, if one is due.
pub fn plan_refill(medication: &Reminder, options: &PlanRefillOptions<'_>) -> RefillDecision {
    let projection = project_refill(medication, options.now, options.zone);
    let RefillProjection::Outlook { needs_refill, .. } = projection else {
        return RefillDecision::NoRefill;
    };
    if !needs_refill {
        return RefillDecision::NoRefill;
    }

    RefillDecision::Needed {
        refill_reminder: Reminder {
            id: options.refill_reminder_id.clone(),
            user_id: medication.user_id.clone(),
            profile_id: medication.profile_id.clone(),
            kind: ReminderKind::Task,
            name: refill_reminder_name(medication),
            dosage: None,
            instructions: None,
            schedule: ScheduleTimes::None,
            timezone_policy: TimezonePolicy::FollowLocalClock,
            priority: Priority::High,
            tags: Vec::new(),
            pills_remaining: None,
            pills_per_dose: None,
            refill_reminder_days: None,
            caregiver_ids: Vec::new(),
            active: true,
            created_at: options.now,
            updated_at: options.now,
            pauses: Vec::new(),
            overrides: Vec::new(),
            notice_rules: Vec::new(),
        },
    }
}

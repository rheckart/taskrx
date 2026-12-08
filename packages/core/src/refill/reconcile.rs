//! Reconciling the Backlog with the refill projections. Kotlin: `core/refill/Reconcile.kt`.

use std::collections::HashMap;

use jiff::tz::TimeZone;

use crate::domain::Reminder;
use crate::refill::planner::{PlanRefillOptions, RefillDecision, plan_refill, refill_reminder_name};
use crate::refill::projection::{RefillProjection, UnprojectableReason, project_refill};

pub struct ReconcileRefillsInput<'a, F: FnMut() -> String> {
    pub medications: &'a [Reminder],
    pub standing: &'a [Reminder],
    pub now: i64,
    pub mint_id: F,
    pub zone: &'a TimeZone,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RefillReconciliation {
    pub raise: Vec<Reminder>,
    pub retire: Vec<Reminder>,
}

/// What the Backlog should gain and lose for it to agree with the projections.
pub fn reconcile_refills<F: FnMut() -> String>(
    mut input: ReconcileRefillsInput<'_, F>,
) -> RefillReconciliation {
    let mut standing_by_name: HashMap<(String, String), Reminder> = HashMap::new();
    for task in input.standing {
        standing_by_name.insert((task.profile_id.clone(), task.name.clone()), task.clone());
    }
    let mut raise = Vec::new();
    let mut retire = Vec::new();

    for medication in input.medications {
        let name = refill_reminder_name(medication);
        let key = (medication.profile_id.clone(), name);
        let already_standing = standing_by_name.get(&key).cloned();
        let options = PlanRefillOptions {
            refill_reminder_id: (input.mint_id)(),
            now: input.now,
            zone: input.zone,
        };
        let decision = plan_refill(medication, &options);

        if let RefillDecision::Needed { refill_reminder } = decision {
            if already_standing.is_some() {
                continue;
            }
            raise.push(refill_reminder.clone());
            standing_by_name.insert(key, refill_reminder);
            continue;
        }

        let Some(standing_task) = already_standing else {
            continue;
        };

        let projection = project_refill(medication, input.now, input.zone);
        let withdrawable = !matches!(
            projection,
            RefillProjection::Unprojectable(reason) if reason != UnprojectableReason::Stopped
        );
        if withdrawable {
            retire.push(standing_task);
            standing_by_name.remove(&key);
        }
    }

    RefillReconciliation { raise, retire }
}

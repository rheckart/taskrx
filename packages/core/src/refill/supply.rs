//! What recording a dose does to the supply. Kotlin: `core/refill/Supply.kt`.

use crate::domain::{InstanceStatus, ReminderKind};

/// The doses a bottle is drawn down by when `pills_per_dose` is not set.
pub const DEFAULT_PILLS_PER_DOSE: f64 = 1.0;

/// The new `pills_remaining` after an Instance moves `from` a status (`None` for a row created
/// already settled) `to` another, or `None` when the supply is not touched.
pub fn supply_after_dose(
    kind: ReminderKind,
    from: Option<InstanceStatus>,
    to: InstanceStatus,
    pills_remaining: Option<f64>,
    pills_per_dose: Option<f64>,
) -> Option<f64> {
    if kind != ReminderKind::Medication {
        return None;
    }
    let remaining = pills_remaining?;
    let per_dose = pills_per_dose
        .filter(|p| *p > 0.0)
        .unwrap_or(DEFAULT_PILLS_PER_DOSE);
    if to == InstanceStatus::Completed && from != Some(InstanceStatus::Completed) {
        Some((remaining - per_dose).max(0.0))
    } else if from == Some(InstanceStatus::Completed) && to != InstanceStatus::Completed {
        Some(remaining + per_dose)
    } else {
        None
    }
}

//! What recording a dose does to the supply. Kotlin: `core/refill/Supply.kt`.

use crate::domain::{InstanceStatus, ReminderKind};

/// The doses a bottle is drawn down by when `pills_per_dose` is not set.
pub const DEFAULT_PILLS_PER_DOSE: f64 = 1.0;

/// Trims binary floating-point dust (e.g. `0.1 + 0.2`, `0.3 - 0.1`, `2.4 + 10.2`) for normal
/// human dose/supply counts without overflowing huge values or zeroing tiny positive inputs.
pub(crate) fn clean_supply_float(val: f64, min_positive_scale: f64) -> f64 {
    if !val.is_finite() {
        return val;
    }
    let cleaned = if val.abs() < 1e6 && min_positive_scale >= 1e-9 {
        (val * 1_000_000_000.0).round() / 1_000_000_000.0
    } else if val.abs() < 1e9 && min_positive_scale >= 1e-6 {
        (val * 1_000_000.0).round() / 1_000_000.0
    } else {
        val
    };
    if cleaned == 0.0 { 0.0 } else { cleaned }
}

/// Cleans floating-point dust and clamps at `>= 0.0` (converting `-0.0` and `NaN` to `0.0`).
pub(crate) fn clean_non_negative_supply(val: f64, min_positive_scale: f64) -> f64 {
    if !val.is_finite() {
        return 0.0;
    }
    let cleaned = clean_supply_float(val, min_positive_scale).max(0.0);
    if cleaned == 0.0 { 0.0 } else { cleaned }
}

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

/// The new `pills_remaining` after collecting a refill of `added` pills/units, or `None` when
/// `added` is not a finite positive number or the reminder is not a medication.
///
/// An unrecorded supply (`None`) or a negative stored count starts from zero before adding,
/// so collecting 30 into an empty or untracked bottle yields 30.
pub fn supply_after_refill(
    kind: ReminderKind,
    pills_remaining: Option<f64>,
    added: f64,
) -> Option<f64> {
    if kind != ReminderKind::Medication || !added.is_finite() || added <= 0.0 {
        return None;
    }
    let current = pills_remaining
        .filter(|p| p.is_finite() && *p > 0.0)
        .unwrap_or(0.0);
    let total = current + added;
    if !total.is_finite() {
        return None;
    }
    // Trim binary floating-point dust (e.g. 2.4 + 10.2 = 12.600000000000001) for normal
    // human counts without ever overflowing large values or zeroing tiny positive amounts.
    let cleaned = if total.abs() < 1e9 && added >= 1e-6 {
        (total * 1_000_000.0).round() / 1_000_000.0
    } else {
        total
    };
    Some(cleaned)
}

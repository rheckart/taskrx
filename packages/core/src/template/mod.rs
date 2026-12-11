//! Reusable Reminder templates (medication and task presets).
//!
//! Templates carry no scheduling semantics of their own: they capture reusable Reminder fields
//! ("Save as template" / "From template") and sync via E2EE `TemplateUpserted` / `TemplateDeleted`
//! events. Kotlin: `core/template/Template.kt`.

use serde::{Deserialize, Serialize};

use crate::domain::{Priority, Reminder, ReminderKind, ScheduleTimes, TimezonePolicy};
use crate::parser::{ReminderDraft, is_well_formed_schedule};

/// A saved, reusable preset for creating a Medication or Task [`Reminder`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct Template {
    pub id: String,
    pub user_id: String,
    pub name: String,
    pub kind: ReminderKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dosage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    pub schedule: ScheduleTimes,
    #[serde(default)]
    pub timezone_policy: TimezonePolicy,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pills_per_dose: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refill_reminder_days: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rxcui: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Form draft fields prefilled from a [`Template`], preserving `timezone_policy` and `tags`
/// alongside the standard Reminder fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct TemplateDraft {
    pub name: String,
    pub kind: ReminderKind,
    pub priority: Priority,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dosage: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    pub schedule: ScheduleTimes,
    #[serde(default)]
    pub timezone_policy: TimezonePolicy,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pills_per_dose: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refill_reminder_days: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rxcui: Option<String>,
}

pub(crate) fn clean_opt_string(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub(crate) fn clean_tags(tags: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(tags.len());
    for tag in tags {
        let trimmed = tag.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing: &String| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    out
}

/// Validates a [`Template`] before persisting.
pub fn validate_template(template: &Template) -> Result<(), String> {
    if template.id.trim().is_empty() {
        return Err("Template id cannot be empty".to_string());
    }
    if template.user_id.trim().is_empty() {
        return Err("Template user_id cannot be empty".to_string());
    }
    if template.name.trim().is_empty() {
        return Err("Template name cannot be empty".to_string());
    }
    if !is_well_formed_schedule(&template.schedule) {
        return Err("Template schedule is not well-formed".to_string());
    }
    if template.kind == ReminderKind::Task
        && matches!(template.schedule, ScheduleTimes::AsNeeded { .. })
    {
        return Err("Task templates cannot use an as-needed schedule".to_string());
    }
    if let Some(ppd) = template.pills_per_dose
        && (!ppd.is_finite() || ppd <= 0.0)
    {
        return Err("Template pills_per_dose must be a positive finite number".to_string());
    }
    if let Some(days) = template.refill_reminder_days
        && days < 0
    {
        return Err("Template refill_reminder_days cannot be negative".to_string());
    }
    Ok(())
}

/// Builds a [`Template`] from an existing [`Reminder`], stripping medication-only fields when
/// `reminder.kind == ReminderKind::Task` (ADR 0001).
pub fn template_from_reminder(
    reminder: &Reminder,
    id: &str,
    rxcui: Option<&str>,
    now_ms: i64,
) -> Template {
    let is_med = reminder.kind == ReminderKind::Medication;
    let schedule = if !is_med && matches!(reminder.schedule, ScheduleTimes::AsNeeded { .. }) {
        ScheduleTimes::None
    } else {
        reminder.schedule.clone()
    };

    Template {
        id: id.trim().to_string(),
        user_id: reminder.user_id.trim().to_string(),
        name: reminder.name.trim().to_string(),
        kind: reminder.kind,
        dosage: if is_med {
            clean_opt_string(reminder.dosage.as_deref())
        } else {
            None
        },
        instructions: clean_opt_string(reminder.instructions.as_deref()),
        schedule,
        timezone_policy: reminder.timezone_policy.clone(),
        tags: clean_tags(&reminder.tags),
        pills_per_dose: if is_med {
            reminder.pills_per_dose.filter(|p| p.is_finite() && *p > 0.0)
        } else {
            None
        },
        refill_reminder_days: if is_med {
            reminder.refill_reminder_days.filter(|d| *d >= 0)
        } else {
            None
        },
        rxcui: if is_med {
            clean_opt_string(rxcui)
        } else {
            None
        },
        created_at: now_ms,
        updated_at: now_ms,
    }
}

/// Builds complete form draft fields (`TemplateDraft`) from a [`Template`], sanitizing
/// medication-only fields on Task templates.
pub fn template_to_draft(template: &Template) -> TemplateDraft {
    let is_med = template.kind == ReminderKind::Medication;
    let schedule = if !is_med && matches!(template.schedule, ScheduleTimes::AsNeeded { .. }) {
        ScheduleTimes::None
    } else {
        template.schedule.clone()
    };

    TemplateDraft {
        name: template.name.trim().to_string(),
        kind: template.kind,
        priority: Priority::Normal,
        dosage: if is_med {
            clean_opt_string(template.dosage.as_deref())
        } else {
            None
        },
        instructions: clean_opt_string(template.instructions.as_deref()),
        schedule,
        timezone_policy: template.timezone_policy.clone(),
        tags: clean_tags(&template.tags),
        pills_per_dose: if is_med {
            template.pills_per_dose.filter(|p| p.is_finite() && *p > 0.0)
        } else {
            None
        },
        refill_reminder_days: if is_med {
            template.refill_reminder_days.filter(|d| *d >= 0)
        } else {
            None
        },
        rxcui: if is_med {
            clean_opt_string(template.rxcui.as_deref())
        } else {
            None
        },
    }
}

/// Builds a parser-compatible [`ReminderDraft`] from a [`Template`] for direct use in Add flows.
pub fn template_to_reminder_draft(template: &Template) -> ReminderDraft {
    let draft = template_to_draft(template);
    ReminderDraft {
        kind: draft.kind,
        name: draft.name,
        schedule: draft.schedule,
        priority: draft.priority,
        dosage: draft.dosage,
        instructions: draft.instructions,
        pills_remaining: None,
        pills_per_dose: draft.pills_per_dose,
        refill_reminder_days: draft.refill_reminder_days,
        rxcui: draft.rxcui,
        unparsed_tokens: Vec::new(),
    }
}

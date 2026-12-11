//! Offline-first domain event & write builders over `taskrx_core::events`.
//!
//! Every write appends encrypted events to the local `EventStore` immediately (<1ms), even while
//! offline. Supply deduction and refund are handled deterministically by `ProjectionState`
//! (PN-counter over `SupplySet` and `OccurrenceAnswered`/`OccurrenceReopened`), so dosing and
//! reopening never emit redundant `SupplySet` events; `SupplySet` is emitted ONLY when the person
//! explicitly edits `pills_remaining`.
//!
//! The desktop never records Missed (ADR 0005, 0016): [`Answer`] has no such case.

use jiff::tz::TimeZone;
use taskrx_core::domain::{
    DEFAULT_PROFILE_ID, InstanceStatus, NoticeResolution, NoticeRule, OccurrenceOverride,
    PauseWindow, Plan, PlanStep, PlanStepOffset, Priority, Reminder, ReminderAction, ReminderKind,
    ScheduleTimes, TimezonePolicy, add_pause, allows_instance_transition, default_profile_id,
    instance_id_for, normalize_profile_id, reminder_actions, reminder_phase_in_zone, resume_pause,
};
use taskrx_core::events::store::AnswerOccurrenceInput;
use taskrx_core::events::{DomainEvent, EventStore, PatchField, ReminderEventPatch};
use taskrx_core::parser::ReminderDraft;
use taskrx_core::plan::{PlanProposal, validate_plan};
use taskrx_core::schedule::scheduled_dose_units_at;
use taskrx_core::template::{Template, template_from_reminder, validate_template};
use taskrx_core::time::resolve_zone;

use crate::data::Data;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Answer {
    /// Taken (a medication) or done (a task), at this instant.
    Take {
        at: i64,
        units_consumed: Option<f64>,
    },
    Skip,
    Snooze {
        until: i64,
    },
    /// Takes an answer back: the person's own undo.
    Reopen,
}

impl Answer {
    fn status(self) -> InstanceStatus {
        match self {
            Answer::Take { .. } => InstanceStatus::Completed,
            Answer::Skip => InstanceStatus::Skipped,
            Answer::Snooze { .. } => InstanceStatus::Snoozed,
            Answer::Reopen => InstanceStatus::Pending,
        }
    }
}

/// The moment answered: a row of a screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moment<'a> {
    pub reminder_id: &'a str,
    pub scheduled_time: i64,
    /// The Instance the row shows, if one is recorded.
    pub instance_id: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The lifecycle does not allow it from the row's status (a completed dose is not snoozed).
    NotAllowed,
    /// Nothing is recorded for the moment, so there is nothing to take back.
    NothingToReopen,
    /// The Reminder, Instance, or Notice was not found in local store.
    NotFound,
    Rejected(String),
}

/// A local write operation executed synchronously against `EventStore`.
#[derive(Debug, Clone, PartialEq)]
pub enum WriteAction {
    Events(Vec<DomainEvent>),
    Answer {
        instance_id: String,
        reminder_id: String,
        user_id: String,
        reminder_kind: ReminderKind,
        scheduled_time: i64,
        status: InstanceStatus,
        completed_at: Option<i64>,
        snoozed_until: Option<i64>,
        snooze_count_delta: i32,
        notes: Option<String>,
        units_consumed: Option<f64>,
        created_at: i64,
        updated_at: i64,
    },
    Reopen {
        instance_id: String,
        updated_at: i64,
    },
    /// Applies explicitly human-approved anchored Plan proposals via `EventStore::apply_plan_proposals`,
    /// writing ordinary `ReminderFieldUpdated` events atomically (ADR 0024).
    ApplyPlanProposals {
        proposals: Vec<PlanProposal>,
        updated_at: i64,
    },
    /// Creates or updates a reusable [`Template`] via `EventStore::upsert_template`, syncing
    /// automatically through the E2EE event log (`TemplateUpserted`).
    UpsertTemplate {
        template: Template,
    },
    /// Deletes a reusable [`Template`] via `EventStore::delete_template`, syncing automatically
    /// through the E2EE event log (`TemplateDeleted`).
    DeleteTemplate {
        template_id: String,
        deleted_at: i64,
    },
}

/// Applies `writes` to `store` right away, returning an error if any write fails validation or I/O.
pub fn execute_writes(
    store: &EventStore,
    writes: &[WriteAction],
    now: i64,
) -> Result<(), String> {
    for action in writes {
        match action {
            WriteAction::Events(events) => {
                if !events.is_empty() {
                    store
                        .append_local_batch(events.clone(), now)
                        .map_err(|e| e.to_string())?;
                }
            }
            WriteAction::Answer {
                instance_id,
                reminder_id,
                user_id,
                reminder_kind,
                scheduled_time,
                status,
                completed_at,
                snoozed_until,
                snooze_count_delta,
                notes,
                units_consumed,
                created_at,
                updated_at,
            } => {
                store
                    .answer_occurrence(
                        AnswerOccurrenceInput {
                            instance_id: instance_id.clone(),
                            reminder_id: reminder_id.clone(),
                            user_id: user_id.clone(),
                            reminder_kind: *reminder_kind,
                            scheduled_time: *scheduled_time,
                            status: *status,
                            completed_at: *completed_at,
                            snoozed_until: *snoozed_until,
                            snooze_count_delta: *snooze_count_delta,
                            notes: notes.clone(),
                            units_consumed: *units_consumed,
                            created_at: *created_at,
                            updated_at: *updated_at,
                        },
                        now,
                    )
                    .map_err(|e| e.to_string())?;
            }
            WriteAction::Reopen {
                instance_id,
                updated_at,
            } => {
                store
                    .reopen_occurrence(instance_id, *updated_at, now)
                    .map_err(|e| e.to_string())?;
            }
            WriteAction::ApplyPlanProposals {
                proposals,
                updated_at,
            } => {
                store
                    .apply_plan_proposals(proposals, *updated_at, now)
                    .map_err(|e| e.to_string())?;
            }
            WriteAction::UpsertTemplate { template } => {
                store
                    .upsert_template(template, now)
                    .map_err(|e| e.to_string())?;
            }
            WriteAction::DeleteTemplate {
                template_id,
                deleted_at,
            } => {
                store
                    .delete_template(template_id, *deleted_at, now)
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

/// Builds the write action for answering or reopening a `Moment`.
pub fn answer_events(
    data: &Data,
    user_id: &str,
    moment: &Moment,
    answer: Answer,
    now: i64,
    tz: &TimeZone,
) -> Result<WriteAction, Refusal> {
    let to = answer.status();
    let (completed_at, snoozed_until, override_units) = match answer {
        Answer::Take { at, units_consumed } => (
            Some(at),
            None,
            units_consumed.filter(|u| u.is_finite() && *u > 0.0),
        ),
        Answer::Snooze { until } => (None, Some(until), None),
        Answer::Skip | Answer::Reopen => (None, None, None),
    };
    let snooze_count_delta = i32::from(matches!(answer, Answer::Snooze { .. }));

    if let Some(local_id) = moment.instance_id {
        let instance = data.instance(local_id).ok_or(Refusal::NotFound)?;
        if !allows_instance_transition(Some(instance.status), to) {
            return Err(Refusal::NotAllowed);
        }
        if answer == Answer::Reopen {
            return Ok(WriteAction::Reopen {
                instance_id: instance.id.clone(),
                updated_at: now,
            });
        }
        let units_consumed = if to != InstanceStatus::Completed
            || instance.reminder_kind != ReminderKind::Medication
        {
            None
        } else if instance.status == InstanceStatus::Completed {
            // Updating an already-completed instance's timestamp preserves its frozen deduction.
            instance
                .units_consumed
                .filter(|u| u.is_finite() && *u > 0.0)
        } else {
            override_units.or_else(|| {
                data.reminder(&instance.reminder_id)
                    .and_then(|r| scheduled_dose_units_at(r, instance.scheduled_time, tz))
            })
        };
        return Ok(WriteAction::Answer {
            instance_id: instance.id.clone(),
            reminder_id: instance.reminder_id.clone(),
            user_id: user_id.to_string(),
            reminder_kind: instance.reminder_kind,
            scheduled_time: instance.scheduled_time,
            status: to,
            completed_at,
            snoozed_until,
            snooze_count_delta,
            notes: None,
            units_consumed,
            created_at: instance.created_at,
            updated_at: now,
        });
    }

    if answer == Answer::Reopen {
        return Err(Refusal::NothingToReopen);
    }
    let parent = data.reminder(moment.reminder_id).ok_or(Refusal::NotFound)?;
    let units_consumed = if to == InstanceStatus::Completed && parent.kind == ReminderKind::Medication
    {
        override_units.or_else(|| scheduled_dose_units_at(parent, moment.scheduled_time, tz))
    } else {
        None
    };
    Ok(WriteAction::Answer {
        instance_id: instance_id_for(moment.reminder_id, moment.scheduled_time),
        reminder_id: parent.id.clone(),
        user_id: user_id.to_string(),
        reminder_kind: parent.kind,
        scheduled_time: moment.scheduled_time,
        status: to,
        completed_at,
        snoozed_until,
        snooze_count_delta,
        notes: None,
        units_consumed,
        created_at: now,
        updated_at: now,
    })
}

/// Takes back a record whose moment is the act itself (a Backlog or as-needed completion):
/// reopened (superseding active answers and refunding any supply deduction) and marked skipped
/// so it does not read as overdue.
pub fn take_back_record_events(
    data: &Data,
    instance_id: &str,
    now: i64,
) -> Result<Vec<WriteAction>, Refusal> {
    let instance = data.instance(instance_id).ok_or(Refusal::NotFound)?;
    if instance.status != InstanceStatus::Completed {
        return Err(Refusal::NothingToReopen);
    }
    Ok(vec![
        WriteAction::Reopen {
            instance_id: instance.id.clone(),
            updated_at: now,
        },
        WriteAction::Answer {
            instance_id: instance.id.clone(),
            reminder_id: instance.reminder_id.clone(),
            user_id: instance.user_id.clone(),
            reminder_kind: instance.reminder_kind,
            scheduled_time: instance.scheduled_time,
            status: InstanceStatus::Skipped,
            completed_at: None,
            snoozed_until: None,
            snooze_count_delta: 0,
            notes: None,
            units_consumed: None,
            created_at: instance.created_at,
            updated_at: now,
        },
    ])
}

/// What an edit of a Reminder means to change. Any field left `None` / `PatchField::Unchanged`
/// stays unchanged so concurrent edits on another device merge per-field.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReminderPatch {
    pub name: Option<String>,
    pub dosage: PatchField<String>,
    pub instructions: PatchField<String>,
    pub schedule: Option<ScheduleTimes>,
    pub timezone_policy: Option<TimezonePolicy>,
    pub tags: Option<Vec<String>>,
    pub active: Option<bool>,
    /// Only a count the person explicitly typed: emits `SupplySet` only when `Some`.
    pub pills_remaining: Option<f64>,
    pub pauses: Option<Vec<PauseWindow>>,
    pub overrides: Option<Vec<OccurrenceOverride>>,
    pub notice_rules: Option<Vec<NoticeRule>>,
}

fn clean_opt_string(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn clean_tags(tags: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(tags.len());
    for tag in tags {
        let trimmed = tag.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing: &String| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    out
}

fn validate_timezone_policy(policy: &TimezonePolicy) -> Result<TimezonePolicy, Refusal> {
    match policy {
        TimezonePolicy::FollowLocalClock => Ok(TimezonePolicy::FollowLocalClock),
        TimezonePolicy::FixedZone { zone_id } => {
            let trimmed = zone_id.trim();
            if trimmed.is_empty() || resolve_zone(trimmed).is_none() {
                return Err(Refusal::Rejected(format!(
                    "Unrecognized timezone '{zone_id}'"
                )));
            }
            Ok(TimezonePolicy::FixedZone {
                zone_id: trimmed.to_string(),
            })
        }
    }
}

/// Emits `ReminderFieldUpdated` for changed fields and `SupplySet` ONLY when
/// `patch.pills_remaining.is_some()`.
pub fn reminder_patch_events(
    data: &Data,
    reminder_id: &str,
    patch: &ReminderPatch,
    now: i64,
) -> Result<Vec<DomainEvent>, Refusal> {
    let _ = data.reminder(reminder_id).ok_or(Refusal::NotFound)?;
    let mut events = Vec::new();
    let timezone_policy = match &patch.timezone_policy {
        Some(policy) => Some(validate_timezone_policy(policy)?),
        None => None,
    };

    let field_patch = ReminderEventPatch {
        name: patch.name.clone(),
        dosage: patch.dosage.clone(),
        instructions: patch.instructions.clone(),
        schedule: patch.schedule.clone(),
        timezone_policy,
        tags: patch.tags.as_deref().map(clean_tags),
        active: patch.active,
        pauses: patch.pauses.clone(),
        overrides: patch.overrides.clone(),
        notice_rules: patch.notice_rules.clone(),
        ..ReminderEventPatch::default()
    };

    let has_field_changes = field_patch.name.is_some()
        || !field_patch.dosage.is_unchanged()
        || !field_patch.instructions.is_unchanged()
        || field_patch.schedule.is_some()
        || field_patch.timezone_policy.is_some()
        || field_patch.tags.is_some()
        || field_patch.active.is_some()
        || field_patch.pauses.is_some()
        || field_patch.overrides.is_some()
        || field_patch.notice_rules.is_some();

    if has_field_changes {
        events.push(DomainEvent::ReminderFieldUpdated {
            reminder_id: reminder_id.to_string(),
            patch: field_patch,
            updated_at: now,
        });
    }

    if let Some(pills) = patch.pills_remaining {
        events.push(DomainEvent::SupplySet {
            reminder_id: reminder_id.to_string(),
            pills_remaining: Some(pills),
            updated_at: now,
        });
    }

    Ok(events)
}

/// A new Reminder, as the phone's `RemindersRepository.create` creates one.
#[derive(Debug, Clone, PartialEq)]
pub struct NewReminder {
    pub profile_id: String,
    pub kind: ReminderKind,
    pub name: String,
    pub dosage: Option<String>,
    pub instructions: Option<String>,
    pub schedule: ScheduleTimes,
    pub timezone_policy: TimezonePolicy,
    pub priority: Option<Priority>,
    pub tags: Vec<String>,
    pub rxcui: Option<String>,
    pub pills_remaining: Option<f64>,
    pub pills_per_dose: Option<f64>,
    pub refill_reminder_days: Option<i32>,
}

impl NewReminder {
    /// What the phrase parser read, trimmed at the boundary as the phone's Add screen does.
    pub fn from_draft(draft: &ReminderDraft) -> NewReminder {
        let trimmed = |s: &Option<String>| {
            s.as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_string)
        };
        NewReminder {
            profile_id: default_profile_id(),
            kind: draft.kind,
            name: draft.name.trim().to_string(),
            dosage: trimmed(&draft.dosage),
            instructions: trimmed(&draft.instructions),
            schedule: draft.schedule.clone(),
            timezone_policy: TimezonePolicy::default(),
            priority: Some(draft.priority),
            tags: Vec::new(),
            rxcui: draft.rxcui.clone(),
            pills_remaining: draft.pills_remaining,
            pills_per_dose: draft.pills_per_dose,
            refill_reminder_days: draft.refill_reminder_days,
        }
    }

    /// A one-off task, as a notice makes one.
    pub fn task(name: String, instructions: Option<String>, at: i64) -> NewReminder {
        NewReminder {
            profile_id: default_profile_id(),
            kind: ReminderKind::Task,
            name,
            dosage: None,
            instructions,
            schedule: ScheduleTimes::Once { at },
            timezone_policy: TimezonePolicy::default(),
            priority: None,
            tags: Vec::new(),
            rxcui: None,
            pills_remaining: None,
            pills_per_dose: None,
            refill_reminder_days: None,
        }
    }
}

/// Emits `ReminderCreated` under a new random local UUID, returned with the event list.
pub fn reminder_create_events(
    user_id: &str,
    new: &NewReminder,
    now: i64,
) -> Result<(String, Vec<DomainEvent>), Refusal> {
    if user_id.trim().is_empty() {
        return Err(Refusal::Rejected("Missing user_id".into()));
    }
    if new.name.trim().is_empty() {
        return Err(Refusal::Rejected("Reminder name must not be empty".into()));
    }
    let timezone_policy = validate_timezone_policy(&new.timezone_policy)?;
    let id = uuid::Uuid::new_v4().to_string();
    let event = DomainEvent::ReminderCreated {
        reminder_id: id.clone(),
        user_id: user_id.to_string(),
        profile_id: normalize_profile_id(Some(&new.profile_id)),
        kind: new.kind,
        name: new.name.clone(),
        rxcui: new.rxcui.clone(),
        dosage: new.dosage.clone(),
        instructions: new.instructions.clone(),
        schedule: new.schedule.clone(),
        timezone_policy,
        priority: new.priority.unwrap_or(Priority::Normal),
        tags: clean_tags(&new.tags),
        pills_remaining: new.pills_remaining,
        pills_per_dose: new.pills_per_dose,
        refill_reminder_days: new.refill_reminder_days,
        caregiver_ids: Vec::new(),
        active: true,
        pauses: Vec::new(),
        overrides: Vec::new(),
        notice_rules: Vec::new(),
        created_at: now,
        updated_at: now,
    };
    Ok((id, vec![event]))
}

/// The edit Pause, Resume or Stop makes. A pause from the desktop runs until resumed.
pub fn reminder_action_patch(
    reminder: &Reminder,
    action: ReminderAction,
    now: i64,
    tz: &TimeZone,
) -> Result<ReminderPatch, Refusal> {
    if !reminder_actions(reminder, reminder_phase_in_zone(reminder, now, tz)).contains(&action) {
        return Err(Refusal::NotAllowed);
    }
    Ok(match action {
        ReminderAction::Pause => ReminderPatch {
            pauses: Some(
                add_pause(&reminder.pauses, now, None, now).map_err(|_| Refusal::NotAllowed)?,
            ),
            ..ReminderPatch::default()
        },
        ReminderAction::Resume => ReminderPatch {
            pauses: Some(resume_pause(&reminder.pauses, now)),
            ..ReminderPatch::default()
        },
        ReminderAction::Stop => ReminderPatch {
            active: Some(false),
            ..ReminderPatch::default()
        },
    })
}

/// Emits `NoticeResolved` for the person's decision on a notice.
pub fn notice_resolve_events(
    data: &Data,
    notice_id: &str,
    resolution: NoticeResolution,
    now: i64,
) -> Result<Vec<DomainEvent>, Refusal> {
    let _ = data.notice(notice_id).ok_or(Refusal::NotFound)?;
    Ok(vec![DomainEvent::NoticeResolved {
        notice_id: notice_id.to_string(),
        resolution,
        resolved_at: (resolution != NoticeResolution::None).then_some(now),
        updated_at: now,
    }])
}

/// Emits `ProfileUpserted` to create a profile (`profile_id == None`) or update/rename one.
pub fn upsert_profile_events(
    data: &Data,
    user_id: &str,
    profile_id: Option<&str>,
    name: &str,
    now: i64,
) -> Result<(String, Vec<DomainEvent>), Refusal> {
    let trimmed_user = user_id.trim();
    if trimmed_user.is_empty() {
        return Err(Refusal::Rejected("Missing user_id".into()));
    }
    let trimmed_name = name.trim();
    if trimmed_name.is_empty() {
        return Err(Refusal::Rejected("Profile name cannot be empty".into()));
    }
    let (id, created_at) = match profile_id {
        Some(raw) => {
            let trimmed_id = raw.trim();
            if trimmed_id.is_empty() {
                return Err(Refusal::Rejected("Profile id cannot be empty".into()));
            }
            let existing_created = data
                .profile(trimmed_id)
                .map(|p| p.created_at)
                .filter(|&ts| ts > 0)
                .unwrap_or(now);
            (trimmed_id.to_string(), existing_created)
        }
        None => (uuid::Uuid::new_v4().to_string(), now),
    };
    Ok((
        id.clone(),
        vec![DomainEvent::ProfileUpserted {
            profile_id: id,
            user_id: trimmed_user.to_string(),
            name: trimmed_name.to_string(),
            created_at,
            updated_at: now,
        }],
    ))
}

/// Emits `ProfileArchived` for a non-default profile; refuses archiving `"self"`.
pub fn archive_profile_events(
    data: &Data,
    profile_id: &str,
    now: i64,
) -> Result<Vec<DomainEvent>, Refusal> {
    let trimmed = profile_id.trim();
    if trimmed.is_empty() {
        return Err(Refusal::Rejected("Profile id cannot be empty".into()));
    }
    if trimmed == DEFAULT_PROFILE_ID {
        return Err(Refusal::NotAllowed);
    }
    let profile = data.profile(trimmed).ok_or(Refusal::NotFound)?;
    if !profile.active {
        return Err(Refusal::NotAllowed);
    }
    Ok(vec![DomainEvent::ProfileArchived {
        profile_id: trimmed.to_string(),
        archived_at: now,
    }])
}

/// Input for creating or updating a user-declared profile-scoped `SpacingRule` (ADR 0024).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpsertSpacingRuleInput {
    pub rule_id: Option<String>,
    pub profile_id: String,
    pub reminder_a_id: String,
    pub reminder_b_id: String,
    pub min_gap_minutes: i32,
    pub label: Option<String>,
    pub active: bool,
}

/// Emits `SpacingRuleUpserted` after validating distinct reminders in the same profile and a
/// positive gap. Strictly user-declared timing arithmetic (ADR 0024).
pub fn upsert_spacing_rule_events(
    data: &Data,
    user_id: &str,
    input: &UpsertSpacingRuleInput,
    now: i64,
) -> Result<(String, Vec<DomainEvent>), Refusal> {
    let trimmed_user = user_id.trim();
    if trimmed_user.is_empty() {
        return Err(Refusal::Rejected("Missing user_id".into()));
    }
    let reminder_a_id = input.reminder_a_id.trim();
    let reminder_b_id = input.reminder_b_id.trim();
    if reminder_a_id.is_empty() || reminder_b_id.is_empty() {
        return Err(Refusal::Rejected("Choose two reminders to space apart".into()));
    }
    if reminder_a_id == reminder_b_id {
        return Err(Refusal::Rejected(
            "Choose two different reminders".into(),
        ));
    }
    if input.min_gap_minutes <= 0 {
        return Err(Refusal::Rejected(
            "Minimum gap must be greater than zero".into(),
        ));
    }
    let profile_id = normalize_profile_id(Some(&input.profile_id));
    for rid in [reminder_a_id, reminder_b_id] {
        let Some(rem) = data.reminder(rid) else {
            return Err(Refusal::NotFound);
        };
        if normalize_profile_id(Some(&rem.profile_id)) != profile_id {
            return Err(Refusal::Rejected(format!(
                "{} belongs to a different profile",
                rem.name
            )));
        }
    }
    let (id, created_at) = match input.rule_id.as_deref() {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(Refusal::Rejected("Spacing rule id cannot be empty".into()));
            }
            let existing_created = data
                .spacing_rule(trimmed)
                .map(|r| r.created_at)
                .filter(|&ts| ts > 0)
                .unwrap_or(now);
            (trimmed.to_string(), existing_created)
        }
        None => (uuid::Uuid::new_v4().to_string(), now),
    };
    let label = input
        .label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    Ok((
        id.clone(),
        vec![DomainEvent::SpacingRuleUpserted {
            rule_id: id,
            user_id: trimmed_user.to_string(),
            profile_id,
            reminder_a_id: reminder_a_id.to_string(),
            reminder_b_id: reminder_b_id.to_string(),
            min_gap_minutes: input.min_gap_minutes,
            label,
            active: input.active,
            created_at,
            updated_at: now,
        }],
    ))
}

/// Emits `SpacingRuleDeleted` for an existing spacing rule.
pub fn delete_spacing_rule_events(
    data: &Data,
    rule_id: &str,
    now: i64,
) -> Result<Vec<DomainEvent>, Refusal> {
    let trimmed = rule_id.trim();
    if trimmed.is_empty() {
        return Err(Refusal::Rejected("Spacing rule id cannot be empty".into()));
    }
    let _ = data.spacing_rule(trimmed).ok_or(Refusal::NotFound)?;
    Ok(vec![DomainEvent::SpacingRuleDeleted {
        rule_id: trimmed.to_string(),
        deleted_at: now,
    }])
}

/// Input for creating or updating a profile-scoped anchored `Plan` (ADR 0024).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpsertPlanInput {
    pub plan_id: Option<String>,
    pub profile_id: String,
    pub name: String,
    pub anchor_at: i64,
    pub anchor_date: Option<String>,
    pub steps: Vec<PlanStep>,
    pub active: bool,
}

/// Emits ONLY `PlanUpserted` — NEVER mutates linked Reminders automatically (ADR 0024).
pub fn upsert_plan_events(
    data: &Data,
    user_id: &str,
    input: &UpsertPlanInput,
    now: i64,
) -> Result<(String, Vec<DomainEvent>), Refusal> {
    let trimmed_user = user_id.trim();
    if trimmed_user.is_empty() {
        return Err(Refusal::Rejected("Missing user_id".into()));
    }
    let profile_id = normalize_profile_id(Some(&input.profile_id));
    let (id, created_at) = match input.plan_id.as_deref() {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(Refusal::Rejected("Plan id cannot be empty".into()));
            }
            let existing_created = data
                .plan(trimmed)
                .map(|p| p.created_at)
                .filter(|&ts| ts > 0)
                .unwrap_or(now);
            (trimmed.to_string(), existing_created)
        }
        None => (uuid::Uuid::new_v4().to_string(), now),
    };
    let anchor_date = input
        .anchor_date
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let normalized_steps: Vec<PlanStep> = input
        .steps
        .iter()
        .map(|s| PlanStep {
            id: s.id.trim().to_string(),
            reminder_id: s.reminder_id.trim().to_string(),
            offset: match &s.offset {
                PlanStepOffset::MinutesFromAnchor { offset_minutes } => {
                    PlanStepOffset::MinutesFromAnchor {
                        offset_minutes: *offset_minutes,
                    }
                }
                PlanStepOffset::CivilDayTime { offset_days, time } => {
                    PlanStepOffset::CivilDayTime {
                        offset_days: *offset_days,
                        time: time.trim().to_string(),
                    }
                }
            },
            action: s.action,
            label: s
                .label
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_string),
        })
        .collect();
    let candidate = Plan {
        id: id.clone(),
        user_id: trimmed_user.to_string(),
        profile_id: profile_id.clone(),
        name: input.name.trim().to_string(),
        anchor_at: input.anchor_at,
        anchor_date: anchor_date.clone(),
        steps: normalized_steps.clone(),
        active: input.active,
        created_at,
        updated_at: now,
    };
    validate_plan(&candidate).map_err(Refusal::Rejected)?;
    for step in &normalized_steps {
        let Some(rem) = data.reminder(&step.reminder_id) else {
            return Err(Refusal::NotFound);
        };
        if normalize_profile_id(Some(&rem.profile_id)) != profile_id {
            return Err(Refusal::Rejected(format!(
                "{} belongs to a different profile",
                rem.name
            )));
        }
    }
    Ok((
        id.clone(),
        vec![DomainEvent::PlanUpserted {
            plan_id: id,
            user_id: trimmed_user.to_string(),
            profile_id,
            name: candidate.name,
            anchor_at: candidate.anchor_at,
            anchor_date,
            steps: normalized_steps,
            active: candidate.active,
            created_at,
            updated_at: now,
        }],
    ))
}

/// Shifts an existing Plan's anchor `T0`, emitting ONLY `PlanUpserted` (NEVER mutates Reminders
/// until the person explicitly approves the resulting `PlanProposal`s; ADR 0024).
pub fn shift_plan_anchor_events(
    data: &Data,
    plan_id: &str,
    new_anchor_at: i64,
    new_anchor_date: Option<String>,
    now: i64,
) -> Result<Vec<DomainEvent>, Refusal> {
    let trimmed = plan_id.trim();
    let plan = data.plan(trimmed).ok_or(Refusal::NotFound)?;
    let input = UpsertPlanInput {
        plan_id: Some(plan.id.clone()),
        profile_id: plan.profile_id.clone(),
        name: plan.name.clone(),
        anchor_at: new_anchor_at,
        anchor_date: new_anchor_date,
        steps: plan.steps.clone(),
        active: plan.active,
    };
    let (_, events) = upsert_plan_events(data, &plan.user_id, &input, now)?;
    Ok(events)
}

/// Emits `PlanDeleted` for an existing Plan.
pub fn delete_plan_events(
    data: &Data,
    plan_id: &str,
    now: i64,
) -> Result<Vec<DomainEvent>, Refusal> {
    let trimmed = plan_id.trim();
    if trimmed.is_empty() {
        return Err(Refusal::Rejected("Plan id cannot be empty".into()));
    }
    let _ = data.plan(trimmed).ok_or(Refusal::NotFound)?;
    Ok(vec![DomainEvent::PlanDeleted {
        plan_id: trimmed.to_string(),
        deleted_at: now,
    }])
}

/// Packages explicitly approved `PlanProposal`s into an atomic `WriteAction::ApplyPlanProposals`
/// that writes ordinary `ReminderFieldUpdated` events (ADR 0024).
pub fn apply_plan_proposals_action(
    proposals: Vec<PlanProposal>,
    now: i64,
) -> Result<WriteAction, Refusal> {
    if proposals.is_empty() {
        return Err(Refusal::NotAllowed);
    }
    if proposals.iter().any(|p| !p.applies()) {
        return Err(Refusal::NotAllowed);
    }
    Ok(WriteAction::ApplyPlanProposals {
        proposals,
        updated_at: now,
    })
}

/// Input for creating or updating a reusable [`Template`] (strictly Medication or Task per ADR 0001).
#[derive(Debug, Clone, PartialEq)]
pub struct UpsertTemplateInput {
    pub template_id: Option<String>,
    pub name: String,
    pub kind: ReminderKind,
    pub dosage: Option<String>,
    pub instructions: Option<String>,
    pub schedule: ScheduleTimes,
    pub timezone_policy: TimezonePolicy,
    pub tags: Vec<String>,
    pub pills_per_dose: Option<f64>,
    pub refill_reminder_days: Option<i32>,
    pub rxcui: Option<String>,
}

/// Validates and packages a create/update template write (`WriteAction::UpsertTemplate`).
/// Medication-only fields are stripped when `input.kind == ReminderKind::Task` (ADR 0001).
pub fn upsert_template_action(
    data: &Data,
    user_id: &str,
    input: &UpsertTemplateInput,
    now: i64,
) -> Result<(String, WriteAction), Refusal> {
    let trimmed_user = user_id.trim();
    if trimmed_user.is_empty() {
        return Err(Refusal::Rejected("Missing user_id".into()));
    }
    let timezone_policy = validate_timezone_policy(&input.timezone_policy)?;
    let (id, created_at) = match input.template_id.as_deref() {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(Refusal::Rejected("Template id cannot be empty".into()));
            }
            let existing_created = data
                .template(trimmed)
                .map(|t| t.created_at)
                .filter(|&ts| ts > 0)
                .unwrap_or(now);
            (trimmed.to_string(), existing_created)
        }
        None => (uuid::Uuid::new_v4().to_string(), now),
    };
    let is_med = input.kind == ReminderKind::Medication;
    let template = Template {
        id: id.clone(),
        user_id: trimmed_user.to_string(),
        name: input.name.trim().to_string(),
        kind: input.kind,
        dosage: if is_med {
            clean_opt_string(input.dosage.as_deref())
        } else {
            None
        },
        instructions: clean_opt_string(input.instructions.as_deref()),
        schedule: input.schedule.clone(),
        timezone_policy,
        tags: clean_tags(&input.tags),
        pills_per_dose: if is_med { input.pills_per_dose } else { None },
        refill_reminder_days: if is_med {
            input.refill_reminder_days
        } else {
            None
        },
        rxcui: if is_med {
            clean_opt_string(input.rxcui.as_deref())
        } else {
            None
        },
        created_at,
        updated_at: now,
    };
    validate_template(&template).map_err(Refusal::Rejected)?;
    Ok((id, WriteAction::UpsertTemplate { template }))
}

/// Builds a [`WriteAction::UpsertTemplate`] from an existing [`Reminder`] via
/// [`taskrx_core::template::template_from_reminder`], preserving its RxCUI when present.
pub fn template_from_reminder_action(
    data: &Data,
    reminder_id: &str,
    now: i64,
) -> Result<(String, WriteAction), Refusal> {
    let trimmed = reminder_id.trim();
    if trimmed.is_empty() {
        return Err(Refusal::Rejected("Reminder id cannot be empty".into()));
    }
    let reminder = data.reminder(trimmed).ok_or(Refusal::NotFound)?;
    let id = uuid::Uuid::new_v4().to_string();
    let template = template_from_reminder(reminder, &id, data.reminder_rxcui(&reminder.id), now);
    validate_template(&template).map_err(Refusal::Rejected)?;
    Ok((id, WriteAction::UpsertTemplate { template }))
}

/// Builds a [`WriteAction::DeleteTemplate`] tombstone for an existing template.
pub fn delete_template_action(
    data: &Data,
    template_id: &str,
    now: i64,
) -> Result<WriteAction, Refusal> {
    let trimmed = template_id.trim();
    if trimmed.is_empty() {
        return Err(Refusal::Rejected("Template id cannot be empty".into()));
    }
    let _ = data.template(trimmed).ok_or(Refusal::NotFound)?;
    Ok(WriteAction::DeleteTemplate {
        template_id: trimmed.to_string(),
        deleted_at: now,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use taskrx_core::domain::SourceKind;
    use taskrx_core::events::{
        LegacyInstance, LegacyNotice, LegacyReminder, LegacySnapshot, MasterKey,
    };

    const AT: i64 = 1_780_000_000_000;

    fn store_and_data() -> (EventStore, Data) {
        let store = EventStore::open_in_memory(MasterKey::generate(), "dev_test").unwrap();
        let snapshot = LegacySnapshot {
            reminders: vec![LegacyReminder {
                id: "r1".into(),
                user_id: "user_1".into(),
                profile_id: default_profile_id(),
                kind: ReminderKind::Medication,
                name: "Flonase".into(),
                rxcui: None,
                dosage: None,
                instructions: None,
                schedule: ScheduleTimes::Daily {
                    times: vec!["09:00".into()],
                },
                timezone_policy: TimezonePolicy::default(),
                priority: Priority::Normal,
                tags: Vec::new(),
                pills_remaining: Some(10.0),
                pills_per_dose: Some(1.0),
                refill_reminder_days: None,
                caregiver_ids: Vec::new(),
                active: true,
                created_at: 1,
                updated_at: 1,
                pauses: Vec::new(),
                overrides: Vec::new(),
                notice_rules: Vec::new(),
            }],
            instances: vec![LegacyInstance {
                id: "i1".into(),
                reminder_id: "r1".into(),
                user_id: "user_1".into(),
                reminder_kind: ReminderKind::Medication,
                scheduled_time: AT,
                status: InstanceStatus::Completed,
                completed_at: Some(AT),
                snoozed_until: None,
                snooze_count: 0,
                notes: None,
                units_consumed: None,
                created_at: 1,
                updated_at: 2,
            }],
            notices: vec![LegacyNotice {
                id: "n1".into(),
                user_id: "user_1".into(),
                source_kind: SourceKind::Email,
                source_value: "pharm@example.com".into(),
                title: "Ready".into(),
                sentence: None,
                received_at: AT,
                external_id: None,
                resolution: NoticeResolution::None,
                resolved_at: None,
                created_at: 1,
                updated_at: 1,
            }],
            watch_sources: Vec::new(),
        };
        store.import_legacy_snapshot(&snapshot, 5).unwrap();
        let data = Data::from_store(&store, "user_1").unwrap();
        (store, data)
    }

    #[test]
    fn a_record_is_taken_back_as_reopened_then_skipped_and_refunds_supply() {
        let (store, data) = store_and_data();
        assert_eq!(data.reminder("r1").unwrap().pills_remaining, Some(10.0));

        let actions = take_back_record_events(&data, "i1", AT + 1000).unwrap();
        assert_eq!(actions.len(), 2);
        assert!(matches!(
            &actions[0],
            WriteAction::Reopen { instance_id, .. } if instance_id == "i1"
        ));
        assert!(matches!(
            &actions[1],
            WriteAction::Answer { instance_id, status: InstanceStatus::Skipped, .. } if instance_id == "i1"
        ));

        execute_writes(&store, &actions, AT + 1000).unwrap();
        let after = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(after.instance("i1").unwrap().status, InstanceStatus::Skipped);
        // i1 was imported before SupplySet, so supply stays 10.0.
        assert_eq!(after.reminder("r1").unwrap().pills_remaining, Some(10.0));

        assert_eq!(
            take_back_record_events(&after, "i1", AT + 2000),
            Err(Refusal::NothingToReopen)
        );
        assert_eq!(
            take_back_record_events(&after, "i9", AT + 2000),
            Err(Refusal::NotFound)
        );
    }

    #[test]
    fn answering_new_moment_deducts_supply_and_reopening_refunds_it() {
        let (store, data) = store_and_data();
        let sched = AT + 86_400_000;
        let moment = Moment {
            reminder_id: "r1",
            scheduled_time: sched,
            instance_id: None,
        };
        let take = answer_events(
            &data,
            "user_1",
            &moment,
            Answer::Take {
                at: sched + 60_000,
                units_consumed: None,
            },
            sched + 60_000,
            &TimeZone::UTC,
        )
        .unwrap();
        let expected_id = instance_id_for("r1", sched);
        assert!(matches!(
            &take,
            WriteAction::Answer {
                instance_id,
                status: InstanceStatus::Completed,
                snooze_count_delta: 0,
                ..
            } if *instance_id == expected_id
        ));

        execute_writes(&store, &[take], sched + 60_000).unwrap();
        let after_take = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(after_take.reminder("r1").unwrap().pills_remaining, Some(9.0));

        let reopen = answer_events(
            &after_take,
            "user_1",
            &Moment {
                reminder_id: "r1",
                scheduled_time: sched,
                instance_id: Some(&expected_id),
            },
            Answer::Reopen,
            sched + 70_000,
            &TimeZone::UTC,
        )
        .unwrap();
        execute_writes(&store, &[reopen], sched + 70_000).unwrap();
        let after_reopen = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(
            after_reopen.instance(&expected_id).unwrap().status,
            InstanceStatus::Pending
        );
        assert_eq!(
            after_reopen.reminder("r1").unwrap().pills_remaining,
            Some(10.0)
        );
    }

    #[test]
    fn snooze_emits_delta_one_and_unrecorded_reopen_is_refused() {
        let (_, data) = store_and_data();
        let moment = Moment {
            reminder_id: "r1",
            scheduled_time: AT + 86_400_000,
            instance_id: None,
        };
        let snooze = answer_events(
            &data,
            "user_1",
            &moment,
            Answer::Snooze {
                until: AT + 86_700_000,
            },
            AT + 86_400_000,
            &TimeZone::UTC,
        )
        .unwrap();
        assert!(matches!(
            snooze,
            WriteAction::Answer {
                status: InstanceStatus::Snoozed,
                snooze_count_delta: 1,
                snoozed_until: Some(u),
                ..
            } if u == AT + 86_700_000
        ));
        assert_eq!(
            answer_events(&data, "user_1", &moment, Answer::Reopen, AT, &TimeZone::UTC),
            Err(Refusal::NothingToReopen)
        );
    }

    #[test]
    fn completed_row_cannot_be_skipped_without_reopening() {
        let (_, data) = store_and_data();
        let moment = Moment {
            reminder_id: "r1",
            scheduled_time: AT,
            instance_id: Some("i1"),
        };
        assert_eq!(
            answer_events(&data, "user_1", &moment, Answer::Skip, AT, &TimeZone::UTC),
            Err(Refusal::NotAllowed)
        );
        let unknown = Moment {
            reminder_id: "r9",
            scheduled_time: AT,
            instance_id: None,
        };
        assert_eq!(
            answer_events(&data, "user_1", &unknown, Answer::Skip, AT, &TimeZone::UTC),
            Err(Refusal::NotFound)
        );
    }

    #[test]
    fn reminder_patch_emits_supply_set_only_when_pills_remaining_is_some() {
        let (_, data) = store_and_data();
        let moved = OccurrenceOverride {
            from: AT,
            to: AT + 3_600_000,
            notice_id: Some("n1".into()),
        };
        let events = reminder_patch_events(
            &data,
            "r1",
            &ReminderPatch {
                overrides: Some(vec![moved]),
                ..ReminderPatch::default()
            },
            AT + 10,
        )
        .unwrap();
        assert_eq!(events.len(), 1);
        match &events[0] {
            DomainEvent::ReminderFieldUpdated {
                reminder_id,
                patch,
                updated_at,
            } => {
                assert_eq!(reminder_id, "r1");
                assert_eq!(*updated_at, AT + 10);
                assert!(patch.overrides.is_some());
                assert!(patch.pills_remaining.is_unchanged());
                assert!(patch.pauses.is_none());
            }
            other => panic!("unexpected event: {other:?}"),
        }

        // Only pills_remaining set -> emits ONLY SupplySet.
        let supply_events = reminder_patch_events(
            &data,
            "r1",
            &ReminderPatch {
                pills_remaining: Some(30.0),
                ..ReminderPatch::default()
            },
            AT + 20,
        )
        .unwrap();
        assert_eq!(supply_events.len(), 1);
        assert!(matches!(
            &supply_events[0],
            DomainEvent::SupplySet {
                reminder_id,
                pills_remaining: Some(p),
                ..
            } if reminder_id == "r1" && (*p - 30.0).abs() < f64::EPSILON
        ));
    }

    #[test]
    fn reminder_create_and_phrase_build_events_with_unique_ids() {
        let new = NewReminder::task(
            "Pick up the prescription".into(),
            Some("Ready Thursday".into()),
            AT,
        );
        let (a, events_a) = reminder_create_events("user_1", &new, AT).unwrap();
        let (b, _) = reminder_create_events("user_1", &new, AT).unwrap();
        assert_ne!(a, b);
        assert_eq!(events_a.len(), 1);
        assert!(matches!(
            &events_a[0],
            DomainEvent::ReminderCreated {
                reminder_id,
                kind: ReminderKind::Task,
                active: true,
                ..
            } if *reminder_id == a
        ));

        let reading = taskrx_core::parser::read_phrase("Lisinopril 10mg daily at 8am", AT);
        let parsed = NewReminder::from_draft(&reading.draft);
        assert_eq!(parsed.kind, ReminderKind::Medication);
        let (_, med_events) = reminder_create_events("user_1", &parsed, AT).unwrap();
        assert!(matches!(
            &med_events[0],
            DomainEvent::ReminderCreated {
                kind: ReminderKind::Medication,
                ..
            }
        ));
    }

    #[test]
    fn pause_resume_stop_and_notice_resolve_emit_expected_events() {
        let (_, data) = store_and_data();
        let r = data.reminder("r1").unwrap();
        let paused = reminder_action_patch(r, ReminderAction::Pause, AT, &TimeZone::UTC).unwrap();
        assert_eq!(
            paused.pauses,
            Some(vec![PauseWindow {
                from: AT,
                until: None
            }])
        );
        assert_eq!(
            reminder_action_patch(r, ReminderAction::Resume, AT, &TimeZone::UTC),
            Err(Refusal::NotAllowed)
        );
        let stop = reminder_action_patch(r, ReminderAction::Stop, AT, &TimeZone::UTC).unwrap();
        assert_eq!(stop.active, Some(false));

        let res = notice_resolve_events(&data, "n1", NoticeResolution::Dismissed, AT).unwrap();
        assert!(matches!(
            &res[0],
            DomainEvent::NoticeResolved {
                notice_id,
                resolution: NoticeResolution::Dismissed,
                resolved_at: Some(t),
                ..
            } if notice_id == "n1" && *t == AT
        ));
        assert_eq!(
            notice_resolve_events(&data, "n9", NoticeResolution::Dismissed, AT),
            Err(Refusal::NotFound)
        );
    }

    #[test]
    fn reminder_patch_supports_setting_and_clearing_dosage_and_instructions() {
        let (store, data) = store_and_data();
        let set_events = reminder_patch_events(
            &data,
            "r1",
            &ReminderPatch {
                name: Some("Flonase Nasal".into()),
                dosage: PatchField::Set("50 mcg".into()),
                instructions: PatchField::Set("2 sprays each nostril".into()),
                schedule: Some(ScheduleTimes::Once { at: AT + 3_600_000 }),
                ..ReminderPatch::default()
            },
            AT + 30,
        )
        .unwrap();
        execute_writes(&store, &[WriteAction::Events(set_events)], AT + 30).unwrap();
        let after_set = Data::from_store(&store, "user_1").unwrap();
        let r = after_set.reminder("r1").unwrap();
        assert_eq!(r.name, "Flonase Nasal");
        assert_eq!(r.dosage.as_deref(), Some("50 mcg"));
        assert_eq!(r.instructions.as_deref(), Some("2 sprays each nostril"));
        assert_eq!(r.schedule, ScheduleTimes::Once { at: AT + 3_600_000 });

        let clear_events = reminder_patch_events(
            &after_set,
            "r1",
            &ReminderPatch {
                dosage: PatchField::Clear,
                instructions: PatchField::Clear,
                ..ReminderPatch::default()
            },
            AT + 40,
        )
        .unwrap();
        execute_writes(&store, &[WriteAction::Events(clear_events)], AT + 40).unwrap();
        let after_clear = Data::from_store(&store, "user_1").unwrap();
        let r = after_clear.reminder("r1").unwrap();
        assert_eq!(r.dosage, None);
        assert_eq!(r.instructions, None);
    }

    #[test]
    fn variable_units_consumed_pn_counter_preserves_on_retime_and_refunds_on_reopen() {
        let store = EventStore::open_in_memory(MasterKey::generate(), "dev_test").unwrap();
        let (med_id, create_events) = reminder_create_events(
            "user_1",
            &NewReminder {
                profile_id: default_profile_id(),
                kind: ReminderKind::Medication,
                name: "Prednisone".into(),
                dosage: Some("5mg".into()),
                instructions: None,
                schedule: ScheduleTimes::Daily {
                    times: vec!["08:00".into()],
                },
                timezone_policy: TimezonePolicy::default(),
                priority: Some(Priority::Normal),
                tags: Vec::new(),
                rxcui: None,
                pills_remaining: Some(10.0),
                pills_per_dose: Some(2.5),
                refill_reminder_days: Some(7),
            },
            AT,
        )
        .unwrap();
        execute_writes(&store, &[WriteAction::Events(create_events)], AT).unwrap();
        let data = Data::from_store(&store, "user_1").unwrap();

        // 1. Take first dose at 2.5 units -> pills_remaining drops to 7.5.
        let sched_1 = AT + 86_400_000;
        let inst_1 = instance_id_for(&med_id, sched_1);
        let take_1 = answer_events(
            &data,
            "user_1",
            &Moment {
                reminder_id: &med_id,
                scheduled_time: sched_1,
                instance_id: None,
            },
            Answer::Take {
                at: sched_1 + 60_000,
                units_consumed: None,
            },
            sched_1 + 60_000,
            &TimeZone::UTC,
        )
        .unwrap();
        assert!(matches!(
            &take_1,
            WriteAction::Answer {
                units_consumed: Some(u),
                ..
            } if (*u - 2.5).abs() < f64::EPSILON
        ));
        execute_writes(&store, &[take_1], sched_1 + 60_000).unwrap();

        let after_1 = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(after_1.instance(&inst_1).unwrap().units_consumed, Some(2.5));
        assert_eq!(after_1.reminder(&med_id).unwrap().pills_remaining, Some(7.5));

        // 2. Tapering dose: pills_per_dose changes to 1.0; past dose stays frozen at 2.5.
        let patch_dose = DomainEvent::ReminderFieldUpdated {
            reminder_id: med_id.clone(),
            patch: ReminderEventPatch {
                pills_per_dose: PatchField::Set(1.0),
                ..ReminderEventPatch::default()
            },
            updated_at: sched_1 + 120_000,
        };
        execute_writes(
            &store,
            &[WriteAction::Events(vec![patch_dose])],
            sched_1 + 120_000,
        )
        .unwrap();
        let after_patch = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(after_patch.reminder(&med_id).unwrap().pills_remaining, Some(7.5));

        // 3. Take second dose at new 1.0 units -> pills_remaining drops to 6.5.
        let sched_2 = AT + 2 * 86_400_000;
        let take_2 = answer_events(
            &after_patch,
            "user_1",
            &Moment {
                reminder_id: &med_id,
                scheduled_time: sched_2,
                instance_id: None,
            },
            Answer::Take {
                at: sched_2 + 30_000,
                units_consumed: None,
            },
            sched_2 + 30_000,
            &TimeZone::UTC,
        )
        .unwrap();
        assert!(matches!(
            &take_2,
            WriteAction::Answer {
                units_consumed: Some(u),
                ..
            } if (*u - 1.0).abs() < f64::EPSILON
        ));
        execute_writes(&store, &[take_2], sched_2 + 30_000).unwrap();
        let after_2 = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(after_2.reminder(&med_id).unwrap().pills_remaining, Some(6.5));

        // 4. Updating already-completed inst_1 time preserves its frozen 2.5 units_consumed.
        let retime_1 = answer_events(
            &after_2,
            "user_1",
            &Moment {
                reminder_id: &med_id,
                scheduled_time: sched_1,
                instance_id: Some(&inst_1),
            },
            Answer::Take {
                at: sched_1 + 90_000,
                units_consumed: None,
            },
            sched_2 + 40_000,
            &TimeZone::UTC,
        )
        .unwrap();
        assert!(matches!(
            &retime_1,
            WriteAction::Answer {
                units_consumed: Some(u),
                ..
            } if (*u - 2.5).abs() < f64::EPSILON
        ));
        execute_writes(&store, &[retime_1], sched_2 + 40_000).unwrap();
        let after_retime = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(
            after_retime.instance(&inst_1).unwrap().completed_at,
            Some(sched_1 + 90_000)
        );
        assert_eq!(
            after_retime.instance(&inst_1).unwrap().units_consumed,
            Some(2.5)
        );
        assert_eq!(
            after_retime.reminder(&med_id).unwrap().pills_remaining,
            Some(6.5)
        );

        // 5. Reopening inst_1 refunds the exact 2.5 (leaving 10.0 - 1.0 = 9.0).
        let reopen_1 = answer_events(
            &after_retime,
            "user_1",
            &Moment {
                reminder_id: &med_id,
                scheduled_time: sched_1,
                instance_id: Some(&inst_1),
            },
            Answer::Reopen,
            sched_2 + 50_000,
            &TimeZone::UTC,
        )
        .unwrap();
        execute_writes(&store, &[reopen_1], sched_2 + 50_000).unwrap();
        let after_reopen = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(
            after_reopen.instance(&inst_1).unwrap().status,
            InstanceStatus::Pending
        );
        assert_eq!(
            after_reopen.instance(&inst_1).unwrap().units_consumed,
            None
        );
        assert_eq!(
            after_reopen.reminder(&med_id).unwrap().pills_remaining,
            Some(9.0)
        );
    }

    #[test]
    fn fractional_units_avoid_float_dust_and_take_back_refunds_variable_dose() {
        let store = EventStore::open_in_memory(MasterKey::generate(), "dev_test").unwrap();
        let (med_id, create_events) = reminder_create_events(
            "user_1",
            &NewReminder {
                profile_id: default_profile_id(),
                kind: ReminderKind::Medication,
                name: "Drops".into(),
                dosage: None,
                instructions: None,
                schedule: ScheduleTimes::None,
                timezone_policy: TimezonePolicy::default(),
                priority: Some(Priority::Normal),
                tags: Vec::new(),
                rxcui: None,
                pills_remaining: Some(0.3),
                pills_per_dose: Some(0.1),
                refill_reminder_days: None,
            },
            AT,
        )
        .unwrap();
        execute_writes(&store, &[WriteAction::Events(create_events)], AT).unwrap();

        for i in 0..3 {
            let data = Data::from_store(&store, "user_1").unwrap();
            let sched = AT + (i + 1) * 60_000;
            let take = answer_events(
                &data,
                "user_1",
                &Moment {
                    reminder_id: &med_id,
                    scheduled_time: sched,
                    instance_id: None,
                },
                Answer::Take {
                    at: sched,
                    units_consumed: None,
                },
                sched,
                &TimeZone::UTC,
            )
            .unwrap();
            execute_writes(&store, &[take], sched).unwrap();
        }

        let empty = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(empty.reminder(&med_id).unwrap().pills_remaining, Some(0.0));

        // Taking back the last 0.1 record restores clean 0.1.
        let last_inst = instance_id_for(&med_id, AT + 180_000);
        let actions = take_back_record_events(&empty, &last_inst, AT + 240_000).unwrap();
        execute_writes(&store, &actions, AT + 240_000).unwrap();
        let refunded = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(refunded.reminder(&med_id).unwrap().pills_remaining, Some(0.1));
        assert_eq!(refunded.instance(&last_inst).unwrap().units_consumed, None);
    }

    #[test]
    fn tasks_unset_and_non_take_answers_omit_units_consumed_and_unknown_event_is_rejected() {
        let store = EventStore::open_in_memory(MasterKey::generate(), "dev_test").unwrap();
        let (task_id, task_ev) = reminder_create_events(
            "user_1",
            &NewReminder::task("Call doctor".into(), None, AT),
            AT,
        )
        .unwrap();
        let (unset_med_id, unset_ev) = reminder_create_events(
            "user_1",
            &NewReminder {
                profile_id: default_profile_id(),
                kind: ReminderKind::Medication,
                name: "Vitamin C".into(),
                dosage: None,
                instructions: None,
                schedule: ScheduleTimes::Daily {
                    times: vec!["09:00".into()],
                },
                timezone_policy: TimezonePolicy::default(),
                priority: Some(Priority::Normal),
                tags: Vec::new(),
                rxcui: None,
                pills_remaining: Some(10.0),
                pills_per_dose: None,
                refill_reminder_days: None,
            },
            AT,
        )
        .unwrap();
        let (med_id, med_ev) = reminder_create_events(
            "user_1",
            &NewReminder {
                profile_id: default_profile_id(),
                kind: ReminderKind::Medication,
                name: "Zinc".into(),
                dosage: None,
                instructions: None,
                schedule: ScheduleTimes::Daily {
                    times: vec!["09:00".into()],
                },
                timezone_policy: TimezonePolicy::default(),
                priority: Some(Priority::Normal),
                tags: Vec::new(),
                rxcui: None,
                pills_remaining: Some(10.0),
                pills_per_dose: Some(2.0),
                refill_reminder_days: None,
            },
            AT,
        )
        .unwrap();
        execute_writes(
            &store,
            &[
                WriteAction::Events(task_ev),
                WriteAction::Events(unset_ev),
                WriteAction::Events(med_ev),
            ],
            AT,
        )
        .unwrap();
        let data = Data::from_store(&store, "user_1").unwrap();

        let task_take = answer_events(
            &data,
            "user_1",
            &Moment {
                reminder_id: &task_id,
                scheduled_time: AT,
                instance_id: None,
            },
            Answer::Take {
                at: AT,
                units_consumed: None,
            },
            AT,
            &TimeZone::UTC,
        )
        .unwrap();
        assert!(matches!(
            task_take,
            WriteAction::Answer {
                units_consumed: None,
                ..
            }
        ));

        let unset_take = answer_events(
            &data,
            "user_1",
            &Moment {
                reminder_id: &unset_med_id,
                scheduled_time: AT + 60_000,
                instance_id: None,
            },
            Answer::Take {
                at: AT + 60_000,
                units_consumed: None,
            },
            AT + 60_000,
            &TimeZone::UTC,
        )
        .unwrap();
        assert!(matches!(
            unset_take,
            WriteAction::Answer {
                units_consumed: None,
                ..
            }
        ));

        let med_skip = answer_events(
            &data,
            "user_1",
            &Moment {
                reminder_id: &med_id,
                scheduled_time: AT + 60_000,
                instance_id: None,
            },
            Answer::Skip,
            AT + 60_000,
            &TimeZone::UTC,
        )
        .unwrap();
        assert!(matches!(
            med_skip,
            WriteAction::Answer {
                units_consumed: None,
                ..
            }
        ));

        // Unknown forward-compat variant can never be emitted locally.
        assert!(execute_writes(&store, &[WriteAction::Events(vec![DomainEvent::Unknown])], AT).is_err());
    }

    #[test]
    fn custom_units_override_phased_step_dose_and_course_completed_actions() {
        let tz = TimeZone::get("America/New_York").unwrap();
        let store = EventStore::open_in_memory(MasterKey::generate(), "dev_test").unwrap();

        let anchor_ms = |y: i16, m: i8, d: i8, h: i8| {
            jiff::civil::date(y, m, d)
                .at(h, 0, 0, 0)
                .to_zoned(tz.clone())
                .unwrap()
                .timestamp()
                .as_millisecond()
        };
        let created = anchor_ms(2026, 12, 1, 0);

        let (phased_id, create_phased) = reminder_create_events(
            "user_1",
            &NewReminder {
                profile_id: default_profile_id(),
                kind: ReminderKind::Medication,
                name: "Prednisone Taper".into(),
                dosage: Some("10mg".into()),
                instructions: None,
                schedule: ScheduleTimes::Phased {
                    anchor_date: "2026-12-01".into(),
                    phases: vec![
                        taskrx_core::domain::PhaseRule {
                            duration_days: 2,
                            times: vec!["09:00".into()],
                            dose_units: Some(3.0),
                        },
                        taskrx_core::domain::PhaseRule {
                            duration_days: 2,
                            times: vec!["09:00".into()],
                            dose_units: Some(1.0),
                        },
                    ],
                },
                timezone_policy: TimezonePolicy::default(),
                priority: Some(Priority::Normal),
                tags: Vec::new(),
                rxcui: None,
                pills_remaining: Some(10.0),
                pills_per_dose: Some(1.0),
                refill_reminder_days: None,
            },
            created,
        )
        .unwrap();
        execute_writes(&store, &[WriteAction::Events(create_phased)], created).unwrap();
        let data = Data::from_store(&store, "user_1").unwrap();

        // Day 1 (phase 1): scheduled_dose_units_at = 3.0 -> taking without override freezes 3.0.
        let day1 = anchor_ms(2026, 12, 1, 9);
        let take_day1 = answer_events(
            &data,
            "user_1",
            &Moment {
                reminder_id: &phased_id,
                scheduled_time: day1,
                instance_id: None,
            },
            Answer::Take {
                at: day1 + 60_000,
                units_consumed: None,
            },
            day1 + 60_000,
            &tz,
        )
        .unwrap();
        assert!(matches!(
            take_day1,
            WriteAction::Answer {
                units_consumed: Some(u),
                ..
            } if (u - 3.0).abs() < f64::EPSILON
        ));
        execute_writes(&store, &[take_day1], day1 + 60_000).unwrap();

        let after_day1 = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(
            after_day1.reminder(&phased_id).unwrap().pills_remaining,
            Some(7.0)
        );

        // Day 2 (phase 1, scheduled 3.0): custom override of 1.5 freezes 1.5 instead -> remaining = 5.5.
        let day2 = anchor_ms(2026, 12, 2, 9);
        let inst2 = instance_id_for(&phased_id, day2);
        let take_custom = answer_events(
            &after_day1,
            "user_1",
            &Moment {
                reminder_id: &phased_id,
                scheduled_time: day2,
                instance_id: None,
            },
            Answer::Take {
                at: day2 + 60_000,
                units_consumed: Some(1.5),
            },
            day2 + 60_000,
            &tz,
        )
        .unwrap();
        assert!(matches!(
            take_custom,
            WriteAction::Answer {
                units_consumed: Some(u),
                ..
            } if (u - 1.5).abs() < f64::EPSILON
        ));
        execute_writes(&store, &[take_custom], day2 + 60_000).unwrap();

        let after_custom = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(
            after_custom.instance(&inst2).unwrap().units_consumed,
            Some(1.5)
        );
        assert_eq!(
            after_custom.reminder(&phased_id).unwrap().pills_remaining,
            Some(5.5)
        );

        // Re-timing inst2 preserves the frozen 1.5 custom units_consumed even if another value is supplied.
        let retime_custom = answer_events(
            &after_custom,
            "user_1",
            &Moment {
                reminder_id: &phased_id,
                scheduled_time: day2,
                instance_id: Some(&inst2),
            },
            Answer::Take {
                at: day2 + 120_000,
                units_consumed: Some(9.0),
            },
            day2 + 120_000,
            &tz,
        )
        .unwrap();
        assert!(matches!(
            retime_custom,
            WriteAction::Answer {
                units_consumed: Some(u),
                ..
            } if (u - 1.5).abs() < f64::EPSILON
        ));

        // CourseCompleted (after 2026-12-04 09:00): Pause is refused, Stop is allowed.
        let rem = after_custom.reminder(&phased_id).unwrap();
        let after_course = anchor_ms(2026, 12, 5, 12);
        assert_eq!(
            reminder_action_patch(rem, ReminderAction::Pause, after_course, &tz),
            Err(Refusal::NotAllowed)
        );
        assert_eq!(
            reminder_action_patch(rem, ReminderAction::Stop, after_course, &tz)
                .unwrap()
                .active,
            Some(false)
        );
    }

    #[test]
    fn profile_lifecycle_and_immutable_reminder_profile_id() {
        let (store, data) = store_and_data();

        // Refuses empty name and archiving default "self" profile.
        assert!(matches!(
            upsert_profile_events(&data, "user_1", None, "   ", AT),
            Err(Refusal::Rejected(_))
        ));
        assert_eq!(
            archive_profile_events(&data, "self", AT),
            Err(Refusal::NotAllowed)
        );
        assert_eq!(
            archive_profile_events(&data, "missing", AT),
            Err(Refusal::NotFound)
        );

        // Create "Mom", rename "self" -> "Alex", and verify in projected Data.
        let (mom_id, create_mom) =
            upsert_profile_events(&data, "user_1", None, "  Mom  ", AT + 10).unwrap();
        let (self_id, rename_self) =
            upsert_profile_events(&data, "user_1", Some("self"), "Alex", AT + 20).unwrap();
        assert_eq!(self_id, "self");
        execute_writes(
            &store,
            &[
                WriteAction::Events(create_mom),
                WriteAction::Events(rename_self),
            ],
            AT + 20,
        )
        .unwrap();

        let with_profiles = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(with_profiles.active_profile_name("self"), "Alex");
        assert_eq!(with_profiles.active_profile_name(&mom_id), "Mom");

        // Rename Mom -> Mother (preserving created_at).
        let (renamed_id, rename_mom) =
            upsert_profile_events(&with_profiles, "user_1", Some(&mom_id), "Mother", AT + 30)
                .unwrap();
        assert_eq!(renamed_id, mom_id);
        execute_writes(&store, &[WriteAction::Events(rename_mom)], AT + 30).unwrap();
        let after_rename = Data::from_store(&store, "user_1").unwrap();
        let mom_profile = after_rename.profile(&mom_id).unwrap();
        assert_eq!(mom_profile.name, "Mother");
        assert_eq!(mom_profile.created_at, AT + 10);

        // Create a reminder on Mother's profile and verify patching does not alter profile_id.
        let mut new_med = NewReminder::task("Call doctor".into(), None, AT + 100);
        new_med.profile_id = mom_id.clone();
        let (med_id, create_med) = reminder_create_events("user_1", &new_med, AT + 40).unwrap();
        execute_writes(&store, &[WriteAction::Events(create_med)], AT + 40).unwrap();
        let with_med = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(with_med.reminder(&med_id).unwrap().profile_id, mom_id);

        let patch_evs = reminder_patch_events(
            &with_med,
            &med_id,
            &ReminderPatch {
                name: Some("Call cardiologist".into()),
                ..ReminderPatch::default()
            },
            AT + 50,
        )
        .unwrap();
        execute_writes(&store, &[WriteAction::Events(patch_evs)], AT + 50).unwrap();
        let after_patch = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(after_patch.reminder(&med_id).unwrap().name, "Call cardiologist");
        assert_eq!(after_patch.reminder(&med_id).unwrap().profile_id, mom_id);

        // Archive Mother; archiving again is refused.
        let arch = archive_profile_events(&after_patch, &mom_id, AT + 60).unwrap();
        execute_writes(&store, &[WriteAction::Events(arch)], AT + 60).unwrap();
        let after_arch = Data::from_store(&store, "user_1").unwrap();
        assert!(!after_arch.profile(&mom_id).unwrap().active);
        assert_eq!(after_arch.active_profiles().len(), 1);
        assert_eq!(
            archive_profile_events(&after_arch, &mom_id, AT + 70),
            Err(Refusal::NotAllowed)
        );
    }

    #[test]
    fn timezone_policy_spacing_rules_and_plan_proposals_follow_adr_0024() {
        use taskrx_core::domain::PlanStepAction;
        use taskrx_core::plan::plan_proposals;

        let (store, _data) = store_and_data();
        let tz = TimeZone::get("America/New_York").unwrap();

        // 1. Create FixedZone medication and validate rejection of invalid zone_id.
        let mut bad = NewReminder::task("Flight".into(), None, AT + 3_600_000);
        bad.timezone_policy = TimezonePolicy::FixedZone {
            zone_id: "Not/A_Zone".into(),
        };
        assert!(matches!(
            reminder_create_events("user_1", &bad, AT),
            Err(Refusal::Rejected(_))
        ));

        let mut med_b = NewReminder {
            profile_id: default_profile_id(),
            kind: ReminderKind::Medication,
            name: "Calcium".into(),
            dosage: Some("500mg".into()),
            instructions: None,
            schedule: ScheduleTimes::Daily {
                times: vec!["09:00".into()],
            },
            timezone_policy: TimezonePolicy::FixedZone {
                zone_id: "America/Chicago".into(),
            },
            priority: Some(Priority::Normal),
            tags: Vec::new(),
            rxcui: None,
            pills_remaining: None,
            pills_per_dose: None,
            refill_reminder_days: None,
        };
        let (med_b_id, create_b) = reminder_create_events("user_1", &med_b, AT + 10).unwrap();
        execute_writes(&store, &[WriteAction::Events(create_b)], AT + 10).unwrap();
        let data = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(
            data.reminder(&med_b_id).unwrap().timezone_policy,
            TimezonePolicy::FixedZone {
                zone_id: "America/Chicago".into()
            }
        );

        // Patch timezone_policy back to FollowLocalClock.
        med_b.timezone_policy = TimezonePolicy::FollowLocalClock;
        let patch_tz = reminder_patch_events(
            &data,
            &med_b_id,
            &ReminderPatch {
                timezone_policy: Some(TimezonePolicy::FollowLocalClock),
                ..ReminderPatch::default()
            },
            AT + 20,
        )
        .unwrap();
        execute_writes(&store, &[WriteAction::Events(patch_tz)], AT + 20).unwrap();
        let data = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(
            data.reminder(&med_b_id).unwrap().timezone_policy,
            TimezonePolicy::FollowLocalClock
        );

        // 2. SpacingRule CRUD (same-reminder refused, valid pair persisted & deleted).
        assert!(matches!(
            upsert_spacing_rule_events(
                &data,
                "user_1",
                &UpsertSpacingRuleInput {
                    rule_id: None,
                    profile_id: "self".into(),
                    reminder_a_id: "r1".into(),
                    reminder_b_id: "r1".into(),
                    min_gap_minutes: 240,
                    label: None,
                    active: true,
                },
                AT + 30
            ),
            Err(Refusal::Rejected(_))
        ));
        let (rule_id, create_rule) = upsert_spacing_rule_events(
            &data,
            "user_1",
            &UpsertSpacingRuleInput {
                rule_id: None,
                profile_id: "self".into(),
                reminder_a_id: "r1".into(),
                reminder_b_id: med_b_id.clone(),
                min_gap_minutes: 240,
                label: Some("4 hours apart".into()),
                active: true,
            },
            AT + 30,
        )
        .unwrap();
        execute_writes(&store, &[WriteAction::Events(create_rule)], AT + 30).unwrap();
        let data = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(data.spacing_rules_for_profile("self").len(), 1);
        assert_eq!(data.spacing_rule(&rule_id).unwrap().min_gap_minutes, 240);

        let del_rule = delete_spacing_rule_events(&data, &rule_id, AT + 35).unwrap();
        execute_writes(&store, &[WriteAction::Events(del_rule)], AT + 35).unwrap();
        let data = Data::from_store(&store, "user_1").unwrap();
        assert!(data.spacing_rules_for_profile("self").is_empty());

        // 3. Anchored Plan upsert + anchor shift NEVER auto-mutates Reminders; explicit approval does.
        let anchor1 = "2026-11-25T09:00[America/New_York]"
            .parse::<jiff::Zoned>()
            .unwrap()
            .timestamp()
            .as_millisecond();
        let anchor2 = "2026-11-27T11:30[America/New_York]"
            .parse::<jiff::Zoned>()
            .unwrap()
            .timestamp()
            .as_millisecond();
        let (plan_id, create_plan) = upsert_plan_events(
            &data,
            "user_1",
            &UpsertPlanInput {
                plan_id: None,
                profile_id: "self".into(),
                name: "Prep".into(),
                anchor_at: anchor1,
                anchor_date: Some("2026-11-25".into()),
                steps: vec![PlanStep {
                    id: "step-1".into(),
                    reminder_id: med_b_id.clone(),
                    offset: PlanStepOffset::CivilDayTime {
                        offset_days: -1,
                        time: "18:30".into(),
                    },
                    action: PlanStepAction::UpdateSchedule,
                    label: Some("Evening before".into()),
                }],
                active: true,
            },
            AT + 40,
        )
        .unwrap();
        execute_writes(&store, &[WriteAction::Events(create_plan)], AT + 40).unwrap();
        let data = Data::from_store(&store, "user_1").unwrap();
        // Schedule is still 09:00 — untouched by Plan creation.
        assert_eq!(
            data.reminder(&med_b_id).unwrap().schedule,
            ScheduleTimes::Daily {
                times: vec!["09:00".into()]
            }
        );

        let shift_evs =
            shift_plan_anchor_events(&data, &plan_id, anchor2, Some("2026-11-27".into()), AT + 50)
                .unwrap();
        execute_writes(&store, &[WriteAction::Events(shift_evs)], AT + 50).unwrap();
        let data = Data::from_store(&store, "user_1").unwrap();
        // Still untouched after anchor shift!
        assert_eq!(
            data.reminder(&med_b_id).unwrap().schedule,
            ScheduleTimes::Daily {
                times: vec!["09:00".into()]
            }
        );

        let plan = data.plan(&plan_id).unwrap();
        let props = plan_proposals(plan, &data.reminders, &data.instances, AT + 60, &tz);
        assert_eq!(props.len(), 1);
        assert!(props[0].applies());

        let apply_action = apply_plan_proposals_action(props, AT + 60).unwrap();
        execute_writes(&store, &[apply_action], AT + 60).unwrap();
        let data = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(
            data.reminder(&med_b_id).unwrap().schedule,
            ScheduleTimes::Daily {
                times: vec!["18:30".into()]
            }
        );
    }

    #[test]
    fn template_write_actions_create_update_from_reminder_and_delete() {
        let store = EventStore::open_in_memory(MasterKey::generate(), "dev_test").unwrap();
        let (med_id, med_ev) = reminder_create_events(
            "user_1",
            &NewReminder {
                profile_id: default_profile_id(),
                kind: ReminderKind::Medication,
                name: "Metformin".into(),
                dosage: Some("500mg".into()),
                instructions: Some("With dinner".into()),
                schedule: ScheduleTimes::Daily {
                    times: vec!["18:00".into()],
                },
                timezone_policy: TimezonePolicy::FixedZone {
                    zone_id: "America/New_York".into(),
                },
                priority: Some(Priority::Normal),
                tags: vec![" evening ".into(), "evening".into()],
                rxcui: Some("861004".into()),
                pills_remaining: Some(30.0),
                pills_per_dose: Some(1.0),
                refill_reminder_days: Some(5),
            },
            AT,
        )
        .unwrap();
        let mut appt = NewReminder::task(
            "Dentist".into(),
            Some("Bring insurance card".into()),
            AT + 86_400_000,
        );
        appt.tags = vec!["appointment".into(), "health".into()];
        let (appt_id, appt_ev) = reminder_create_events("user_1", &appt, AT + 1).unwrap();
        execute_writes(
            &store,
            &[WriteAction::Events(med_ev), WriteAction::Events(appt_ev)],
            AT + 1,
        )
        .unwrap();
        let data = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(data.reminder(&med_id).unwrap().tags, vec!["evening"]);
        assert!(taskrx_core::domain::is_appointment(
            data.reminder(&appt_id).unwrap()
        ));

        // 1. Save Medication reminder as template (preserves rxcui, pills_per_dose, refill_reminder_days, timezone_policy, tags).
        let (med_tpl_id, med_tpl_action) =
            template_from_reminder_action(&data, &med_id, AT + 10).unwrap();
        // 2. Save Appointment Task reminder as template (preserves appointment tag, strips med fields).
        let (appt_tpl_id, appt_tpl_action) =
            template_from_reminder_action(&data, &appt_id, AT + 11).unwrap();
        execute_writes(&store, &[med_tpl_action, appt_tpl_action], AT + 11).unwrap();

        let data = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(data.templates.len(), 2);
        let med_tpl = data.template(&med_tpl_id).unwrap();
        assert_eq!(med_tpl.name, "Metformin");
        assert_eq!(med_tpl.kind, ReminderKind::Medication);
        assert_eq!(med_tpl.dosage.as_deref(), Some("500mg"));
        assert_eq!(med_tpl.instructions.as_deref(), Some("With dinner"));
        assert_eq!(med_tpl.rxcui.as_deref(), Some("861004"));
        assert_eq!(med_tpl.pills_per_dose, Some(1.0));
        assert_eq!(med_tpl.refill_reminder_days, Some(5));
        assert_eq!(med_tpl.tags, vec!["evening"]);
        assert_eq!(
            med_tpl.timezone_policy,
            TimezonePolicy::FixedZone {
                zone_id: "America/New_York".into()
            }
        );

        let appt_tpl = data.template(&appt_tpl_id).unwrap();
        assert_eq!(appt_tpl.name, "Dentist");
        assert_eq!(appt_tpl.kind, ReminderKind::Task);
        assert_eq!(appt_tpl.dosage, None);
        assert_eq!(appt_tpl.rxcui, None);
        assert_eq!(appt_tpl.tags, vec!["appointment", "health"]);

        // 3. Upsert (update) existing template preserves created_at and validates bad input.
        let (_, update_action) = upsert_template_action(
            &data,
            "user_1",
            &UpsertTemplateInput {
                template_id: Some(med_tpl_id.clone()),
                name: "Metformin ER".into(),
                kind: ReminderKind::Medication,
                dosage: Some("1000mg".into()),
                instructions: Some("With dinner".into()),
                schedule: ScheduleTimes::Daily {
                    times: vec!["19:00".into()],
                },
                timezone_policy: TimezonePolicy::FollowLocalClock,
                tags: vec!["evening".into()],
                pills_per_dose: Some(2.0),
                refill_reminder_days: Some(10),
                rxcui: Some("861004".into()),
            },
            AT + 20,
        )
        .unwrap();
        execute_writes(&store, &[update_action], AT + 20).unwrap();
        let data = Data::from_store(&store, "user_1").unwrap();
        let updated = data.template(&med_tpl_id).unwrap();
        assert_eq!(updated.name, "Metformin ER");
        assert_eq!(updated.dosage.as_deref(), Some("1000mg"));
        assert_eq!(updated.pills_per_dose, Some(2.0));
        assert_eq!(updated.created_at, AT + 10);
        assert_eq!(updated.updated_at, AT + 20);

        // Task template rejects AsNeeded schedule; bad timezone rejected.
        assert!(matches!(
            upsert_template_action(
                &data,
                "user_1",
                &UpsertTemplateInput {
                    template_id: None,
                    name: "Bad task".into(),
                    kind: ReminderKind::Task,
                    dosage: None,
                    instructions: None,
                    schedule: ScheduleTimes::AsNeeded {
                        min_gap_minutes: 60,
                        max_per_24h: None,
                    },
                    timezone_policy: TimezonePolicy::FollowLocalClock,
                    tags: Vec::new(),
                    pills_per_dose: None,
                    refill_reminder_days: None,
                    rxcui: None,
                },
                AT + 25,
            ),
            Err(Refusal::Rejected(_))
        ));

        // 4. Delete template removes it from projection; deleting missing returns NotFound.
        let del_action = delete_template_action(&data, &med_tpl_id, AT + 30).unwrap();
        execute_writes(&store, &[del_action], AT + 30).unwrap();
        let data = Data::from_store(&store, "user_1").unwrap();
        assert_eq!(data.templates.len(), 1);
        assert!(data.template(&med_tpl_id).is_none());
        assert_eq!(
            delete_template_action(&data, &med_tpl_id, AT + 31),
            Err(Refusal::NotFound)
        );
    }
}

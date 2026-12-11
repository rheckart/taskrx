//! JSON action dispatch from Qt6/QML into `UiState`.

use jiff::Timestamp;
use jiff::civil::Time;
use serde::Deserialize;
use taskrx_core::batch::BatchAction;
use taskrx_core::domain::{InstanceStatus, PlanStepAction, ReminderAction, ReminderKind};
use taskrx_core::tasks::{plus_days_at_same_time, tomorrow_at_same_time};
use taskrx_desktop_service::screens::timing::{
    GapUnit, IntervalUnit, PhaseDraft, TimingForm, TimingKind, read_clock, read_date, toggle_day,
};
use taskrx_desktop_service::writes::Answer;

use crate::state::{
    PlanOffsetMode, RemindersFilter, Screen, UiState, parse_tags_text, with_appointment_tag,
};
use crate::words;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenWire {
    Today,
    CatchUp,
    Backlog,
    Proposals,
    Add,
    Reminders,
}

impl From<ScreenWire> for Screen {
    fn from(w: ScreenWire) -> Self {
        match w {
            ScreenWire::Today => Screen::Today,
            ScreenWire::CatchUp => Screen::CatchUp,
            ScreenWire::Backlog => Screen::Backlog,
            ScreenWire::Proposals => Screen::Proposals,
            ScreenWire::Add => Screen::Add,
            ScreenWire::Reminders => Screen::Reminders,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KindWire {
    Medication,
    Task,
}

impl From<KindWire> for ReminderKind {
    fn from(w: KindWire) -> Self {
        match w {
            KindWire::Medication => ReminderKind::Medication,
            KindWire::Task => ReminderKind::Task,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthFieldWire {
    Email,
    Code,
    RecoveryKey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RowAnswerAction {
    Take,
    Snooze,
    Skip,
    Reopen,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchAnswerAction {
    Take,
    Snooze,
    Skip,
}

impl From<BatchAnswerAction> for BatchAction {
    fn from(a: BatchAnswerAction) -> Self {
        match a {
            BatchAnswerAction::Take => BatchAction::Take,
            BatchAnswerAction::Snooze => BatchAction::Snooze,
            BatchAnswerAction::Skip => BatchAction::Skip,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UndoRecentSource {
    AsNeeded,
    Backlog,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReschedulePreset {
    #[serde(rename = "in_1h")]
    In1h,
    TomorrowSameTime,
    NextWeekSameTime,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatchUpScope {
    All,
    Day,
    Row,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimingKindWire {
    Daily,
    Weekly,
    Monthly,
    Interval,
    Cycle,
    Phased,
    Once,
    None,
    AsNeeded,
}

impl From<TimingKindWire> for TimingKind {
    fn from(w: TimingKindWire) -> Self {
        match w {
            TimingKindWire::Daily => TimingKind::Daily,
            TimingKindWire::Weekly => TimingKind::Weekly,
            TimingKindWire::Monthly => TimingKind::Monthly,
            TimingKindWire::Interval => TimingKind::Interval,
            TimingKindWire::Cycle => TimingKind::Cycle,
            TimingKindWire::Phased => TimingKind::Phased,
            TimingKindWire::Once => TimingKind::Once,
            TimingKindWire::None => TimingKind::None,
            TimingKindWire::AsNeeded => TimingKind::AsNeeded,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimingFieldWire {
    Times,
    DaysOfMonth,
    Every,
    Unit,
    Date,
    At,
    Gap,
    GapUnit,
    Limit,
    StartDate,
    ActiveDays,
    OffDays,
    #[serde(alias = "dose_units")]
    CycleDoseUnits,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhaseFieldWire {
    #[serde(alias = "days")]
    DurationDays,
    Times,
    DoseUnits,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleTargetWire {
    Add,
    Edit,
    Timing,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum DaysInput {
    Text(String),
    Int(i64),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AddFieldWire {
    Phrase,
    Name,
    Dosage,
    Instructions,
    Tags,
    PillsPerDose,
    RefillReminderDays,
    Rxcui,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditFieldWire {
    Name,
    Dosage,
    Instructions,
    Tags,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimezonePolicyModeWire {
    FollowLocalClock,
    FixedZone,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanDraftFieldWire {
    Name,
    AnchorDate,
    AnchorTime,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanStepFieldWire {
    ReminderId,
    OffsetMode,
    OffsetDays,
    Time,
    OffsetMinutes,
    Action,
    Label,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemindersFilterWire {
    All,
    Recurring,
    AsNeeded,
    Backlog,
    Once,
    Appointments,
}

impl From<RemindersFilterWire> for RemindersFilter {
    fn from(w: RemindersFilterWire) -> Self {
        match w {
            RemindersFilterWire::All => RemindersFilter::All,
            RemindersFilterWire::Recurring => RemindersFilter::Recurring,
            RemindersFilterWire::AsNeeded => RemindersFilter::AsNeeded,
            RemindersFilterWire::Backlog => RemindersFilter::Backlog,
            RemindersFilterWire::Once => RemindersFilter::Once,
            RemindersFilterWire::Appointments => RemindersFilter::Appointments,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    SetAuthField {
        field: AuthFieldWire,
        value: String,
    },
    SendCode {
        email: Option<String>,
    },
    VerifyCode {
        email: Option<String>,
        code: Option<String>,
        recovery_key: Option<String>,
    },
    ChangeEmail,
    CopyRecoveryKey,
    CancelSignIn,
    SignOut,
    SyncNow,
    DismissToast,
    SwitchScreen {
        screen: ScreenWire,
    },
    SwitchProfile {
        profile_id: String,
    },
    ToggleProfilesPanel {
        #[serde(default)]
        open: Option<bool>,
    },
    SetProfileDraft {
        name: String,
    },
    AddProfile {
        #[serde(default)]
        name: Option<String>,
    },
    RenameProfile {
        profile_id: String,
        name: String,
    },
    ArchiveProfile {
        profile_id: String,
    },
    SetAddProfile {
        profile_id: String,
    },
    SwitchTab {
        tab: KindWire,
    },
    SwitchRemindersTab {
        tab: KindWire,
    },
    SetRemindersFilter {
        filter: RemindersFilterWire,
    },
    ChangeDay {
        delta: i32,
    },
    ToggleHideDone,
    ToggleAsNeeded,
    Answer {
        reminder_id: String,
        scheduled_time_ms: i64,
        action: RowAnswerAction,
        #[serde(default)]
        units_consumed: Option<f64>,
    },
    BatchAnswer {
        scheduled_time_ms: i64,
        #[serde(default)]
        batch_group: Option<String>,
        action: BatchAnswerAction,
    },
    TakeAsNeeded {
        reminder_id: String,
    },
    UndoRecent {
        reminder_id: String,
        source: UndoRecentSource,
    },
    RescheduleTask {
        reminder_id: String,
        scheduled_time_ms: i64,
        target_ms: Option<i64>,
        preset: Option<ReschedulePreset>,
        date: Option<String>,
        at: Option<String>,
    },
    CatchUpAnswer {
        scope: CatchUpScope,
        take: bool,
        day_start_ms: Option<i64>,
        reminder_id: Option<String>,
        scheduled_time_ms: Option<i64>,
    },
    UndoLate,
    BacklogRecord {
        reminder_id: String,
    },
    ToggleTiming {
        reminder_id: String,
    },
    SetTimingKind {
        kind: TimingKindWire,
    },
    ToggleTimingDay {
        day: i32,
    },
    SetTimingField {
        field: TimingFieldWire,
        value: String,
    },
    CommitTiming,
    ProposalApply {
        notice_id: String,
        reminder_id: String,
    },
    ProposalNewTask {
        notice_id: String,
    },
    #[serde(alias = "dismiss")]
    ProposalDismiss {
        notice_id: String,
    },
    ParsePhrase {
        phrase: Option<String>,
    },
    SetAddKind {
        kind: KindWire,
    },
    SetAddField {
        field: AddFieldWire,
        value: String,
    },
    SetAddScheduleKind {
        kind: TimingKindWire,
    },
    ToggleAddScheduleDay {
        day: i32,
    },
    SetAddScheduleField {
        field: TimingFieldWire,
        value: String,
    },
    SetAddTimezonePolicy {
        mode: TimezonePolicyModeWire,
        #[serde(default)]
        zone_id: Option<String>,
    },
    SetAddAppointment {
        #[serde(default)]
        enabled: Option<bool>,
    },
    ApplyTemplate {
        template_id: String,
    },
    SaveAddAsTemplate {
        #[serde(default)]
        template_id: Option<String>,
    },
    SaveReminderAsTemplate {
        reminder_id: String,
    },
    DeleteTemplate {
        template_id: String,
    },
    SaveAdd,
    ToggleEditReminder {
        reminder_id: String,
    },
    SetEditField {
        field: EditFieldWire,
        value: String,
    },
    SetEditAppointment {
        #[serde(default)]
        enabled: Option<bool>,
    },
    SetEditScheduleKind {
        kind: TimingKindWire,
    },
    ToggleEditScheduleDay {
        day: i32,
    },
    SetEditScheduleField {
        field: TimingFieldWire,
        value: String,
    },
    SetEditTimezonePolicy {
        mode: TimezonePolicyModeWire,
        #[serde(default)]
        zone_id: Option<String>,
    },
    SaveEditReminder,
    ToggleSpacingRulesPanel {
        #[serde(default)]
        open: Option<bool>,
    },
    SetSpacingRuleDraft {
        #[serde(default)]
        reminder_a_id: Option<String>,
        #[serde(default)]
        reminder_b_id: Option<String>,
        #[serde(default)]
        min_gap_minutes: Option<String>,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        active: Option<bool>,
    },
    EditSpacingRule {
        rule_id: String,
    },
    CancelEditSpacingRule,
    SaveSpacingRule,
    ToggleSpacingRuleActive {
        rule_id: String,
    },
    DeleteSpacingRule {
        rule_id: String,
    },
    TogglePlansPanel {
        #[serde(default)]
        open: Option<bool>,
    },
    SetPlanDraftField {
        field: PlanDraftFieldWire,
        value: String,
    },
    AddPlanStep,
    RemovePlanStep {
        index: usize,
    },
    SetPlanStepField {
        index: usize,
        field: PlanStepFieldWire,
        value: String,
    },
    EditPlan {
        plan_id: String,
    },
    CancelEditPlan,
    SavePlan,
    ShiftPlanAnchor {
        plan_id: String,
        #[serde(default)]
        anchor_date: Option<String>,
        #[serde(default)]
        anchor_time: Option<String>,
        #[serde(default)]
        anchor_at_ms: Option<i64>,
    },
    DeletePlan {
        plan_id: String,
    },
    ApprovePlanProposal {
        plan_id: String,
        #[serde(default)]
        step_id: Option<String>,
    },
    DismissPlanProposal {
        plan_id: String,
        #[serde(default)]
        step_id: Option<String>,
    },
    AddPhase {
        #[serde(default)]
        target: Option<ScheduleTargetWire>,
    },
    RemovePhase {
        #[serde(default)]
        target: Option<ScheduleTargetWire>,
        index: usize,
    },
    SetPhaseField {
        #[serde(default)]
        target: Option<ScheduleTargetWire>,
        index: usize,
        field: PhaseFieldWire,
        value: String,
    },
    ToggleSupplyCheck,
    SetSupplyCheckDays {
        #[serde(alias = "value")]
        days: DaysInput,
    },
    Pause {
        reminder_id: String,
    },
    Resume {
        reminder_id: String,
    },
    Stop {
        reminder_id: String,
    },
}

pub fn dispatch_json(s: &mut UiState, action_json: &str) -> Result<(), String> {
    let action: Action =
        serde_json::from_str(action_json).map_err(|e| format!("invalid action JSON: {e}"))?;
    dispatch(s, action);
    Ok(())
}

pub fn dispatch(s: &mut UiState, action: Action) {
    match action {
        Action::SetAuthField { field, value } => {
            s.auth.problem = None;
            match field {
                AuthFieldWire::Email => s.auth.email = value,
                AuthFieldWire::Code => s.auth.code = value,
                AuthFieldWire::RecoveryKey => s.auth.recovery_key = value,
            }
        }
        Action::SendCode { email } => {
            s.send_code(email);
        }
        Action::VerifyCode {
            email,
            code,
            recovery_key,
        } => {
            s.verify_code(email, code, recovery_key);
        }
        Action::ChangeEmail | Action::CancelSignIn => {
            s.change_email();
        }
        Action::CopyRecoveryKey => {
            if s.recovery_key.is_some() {
                s.say("Recovery key copied", false);
            }
        }
        Action::SignOut => {
            if let Some(backend) = s.backend.clone() {
                backend.sign_out();
            }
        }
        Action::SyncNow => {
            if let Some(backend) = s.backend.clone() {
                backend.sync_now();
            }
        }
        Action::DismissToast => {
            s.toast = None;
        }
        Action::SwitchScreen { screen } => {
            s.go(screen.into());
        }
        Action::SwitchProfile { profile_id } => {
            s.switch_profile(&profile_id);
        }
        Action::ToggleProfilesPanel { open } => {
            s.toggle_profiles_panel(open);
        }
        Action::SetProfileDraft { name } => {
            s.profile_draft = name;
            s.profile_error = None;
        }
        Action::AddProfile { name } => {
            s.add_profile(name);
        }
        Action::RenameProfile { profile_id, name } => {
            s.rename_profile(&profile_id, &name);
        }
        Action::ArchiveProfile { profile_id } => {
            s.archive_profile(&profile_id);
        }
        Action::SetAddProfile { profile_id } => {
            s.set_add_profile(&profile_id);
        }
        Action::SwitchTab { tab } => {
            s.kind = Some(tab.into());
        }
        Action::SwitchRemindersTab { tab } => {
            s.set_reminders_tab(tab.into());
        }
        Action::SetRemindersFilter { filter } => {
            s.set_reminders_filter(filter.into());
        }
        Action::ChangeDay { delta } => {
            s.day_offset = s.day_offset.saturating_add(delta).min(0);
        }
        Action::ToggleHideDone => {
            s.hide_done = !s.hide_done;
        }
        Action::ToggleAsNeeded => {
            s.as_needed_expanded = !s.as_needed_expanded;
        }
        Action::Answer {
            reminder_id,
            scheduled_time_ms,
            action,
            units_consumed,
        } => {
            if action == RowAnswerAction::Take
                && let Some(u) = units_consumed
                && (!u.is_finite() || u <= 0.0)
            {
                s.say("Type a positive number of units, like 1 or 0.5", true);
                return;
            }
            let Some(today) = s.today() else {
                s.say("Not signed in", true);
                return;
            };
            let Some(row) = today
                .medications
                .into_iter()
                .chain(today.overdue)
                .chain(today.due_today)
                .chain(today.upcoming.into_iter().flat_map(|d| d.rows))
                .find(|r| {
                    r.row.reminder_id == reminder_id && r.row.scheduled_time == scheduled_time_ms
                })
            else {
                return;
            };
            let task = row.row.kind == ReminderKind::Task;
            let name = row.row.name.clone();
            let (ans, done) = match action {
                RowAnswerAction::Take => {
                    let at = if task {
                        row.row.scheduled_time
                    } else {
                        s.now()
                    };
                    let custom = (!task).then_some(units_consumed).flatten();
                    let done = match custom {
                        Some(u) => format!("{name} taken ({})", words::units_with_word(u)),
                        None => format!("{name} {}", if task { "done" } else { "taken" }),
                    };
                    (
                        Answer::Take {
                            at,
                            units_consumed: custom,
                        },
                        done,
                    )
                }
                RowAnswerAction::Snooze => (
                    Answer::Snooze {
                        until: s.snooze_until(),
                    },
                    format!("{name} snoozed"),
                ),
                RowAnswerAction::Skip => (Answer::Skip, format!("{name} skipped")),
                RowAnswerAction::Reopen => (Answer::Reopen, format!("{name} taken back")),
            };
            s.answer(&row, ans, done);
        }
        Action::BatchAnswer {
            scheduled_time_ms,
            batch_group,
            action,
        } => {
            s.answer_batch_slot(scheduled_time_ms, batch_group, action.into());
        }
        Action::TakeAsNeeded { reminder_id } => {
            let Some(name) = s
                .data
                .as_ref()
                .and_then(|d| d.reminder(&reminder_id))
                .map(|r| r.name.clone())
            else {
                s.say("Not signed in", true);
                return;
            };
            s.take_as_needed(&reminder_id, &name);
        }
        Action::UndoRecent {
            reminder_id,
            source: UndoRecentSource::AsNeeded | UndoRecentSource::Backlog,
        } => {
            s.undo_recent(&reminder_id);
        }
        Action::RescheduleTask {
            reminder_id,
            scheduled_time_ms,
            target_ms,
            preset,
            date,
            at,
        } => {
            let resolved = resolve_reschedule_target(
                s,
                &reminder_id,
                scheduled_time_ms,
                target_ms,
                preset,
                date.as_deref(),
                at.as_deref(),
            );
            match resolved {
                Ok(target) => s.reschedule_task(&reminder_id, scheduled_time_ms, target),
                Err(msg) => s.say(msg, true),
            }
        }
        Action::CatchUpAnswer {
            scope,
            take,
            day_start_ms,
            reminder_id,
            scheduled_time_ms,
        } => match scope {
            CatchUpScope::All => s.answer_catch_up_all(take),
            CatchUpScope::Day => {
                if let Some(day_start) = day_start_ms {
                    s.answer_catch_up_day(day_start, take);
                }
            }
            CatchUpScope::Row => {
                if let (Some(rid), Some(sched)) = (reminder_id, scheduled_time_ms) {
                    s.answer_catch_up_row(&rid, sched, take);
                }
            }
        },
        Action::UndoLate => {
            s.undo_late();
        }
        Action::BacklogRecord { reminder_id } => {
            let Some((name, medication)) = s
                .data
                .as_ref()
                .and_then(|d| d.reminder(&reminder_id))
                .map(|r| (r.name.clone(), r.kind == ReminderKind::Medication))
            else {
                s.say("Not signed in", true);
                return;
            };
            s.complete_backlog(&reminder_id, &name, medication);
        }
        Action::ToggleTiming { reminder_id } => {
            s.toggle_timing(&reminder_id);
        }
        Action::SetTimingKind { kind } => {
            s.set_timing_kind(kind.into());
        }
        Action::ToggleTimingDay { day } => {
            if (0..=6).contains(&day) {
                s.timing.days_of_week = toggle_day(&s.timing.days_of_week, day);
            }
        }
        Action::SetTimingField { field, value } => {
            apply_timing_field(&mut s.timing.form, field, value);
        }
        Action::CommitTiming => {
            s.move_to_timeline();
        }
        Action::ProposalApply {
            notice_id,
            reminder_id,
        } => {
            s.proposal_apply(&notice_id, &reminder_id);
        }
        Action::ProposalNewTask { notice_id } => {
            s.proposal_new_task(&notice_id);
        }
        Action::ProposalDismiss { notice_id } => {
            s.proposal_dismiss(&notice_id);
        }
        Action::ParsePhrase { phrase } => {
            if let Some(text) = phrase {
                s.adding.phrase = text;
            }
            s.read_phrase();
        }
        Action::SetAddKind { kind } => {
            s.set_kind(kind.into());
        }
        Action::SetAddField { field, value } => match field {
            AddFieldWire::Phrase => s.adding.phrase = value,
            AddFieldWire::Name => s.adding.name = value,
            AddFieldWire::Dosage => s.adding.dosage = value,
            AddFieldWire::Instructions => s.adding.instructions = value,
            AddFieldWire::Tags => s.set_add_tags_text(&value),
            AddFieldWire::PillsPerDose => s.adding.pills_per_dose = value,
            AddFieldWire::RefillReminderDays => s.adding.refill_reminder_days = value,
            AddFieldWire::Rxcui => s.adding.rxcui = value,
        },
        Action::SetAddScheduleKind { kind } => {
            s.set_add_schedule_kind(kind.into());
        }
        Action::ToggleAddScheduleDay { day } => {
            if (0..=6).contains(&day) {
                s.adding.schedule.days_of_week = toggle_day(&s.adding.schedule.days_of_week, day);
            }
        }
        Action::SetAddScheduleField { field, value } => {
            apply_timing_field(&mut s.adding.schedule, field, value);
        }
        Action::SetAddTimezonePolicy { mode, zone_id } => {
            s.set_add_timezone_policy(matches!(mode, TimezonePolicyModeWire::FixedZone), zone_id);
        }
        Action::SetAddAppointment { enabled } => {
            let next = enabled.unwrap_or(!s.adding.is_appointment());
            s.set_add_appointment(next);
        }
        Action::ApplyTemplate { template_id } => {
            s.apply_template(&template_id);
        }
        Action::SaveAddAsTemplate { template_id } => {
            s.save_add_as_template(template_id);
        }
        Action::SaveReminderAsTemplate { reminder_id } => {
            s.save_reminder_as_template(&reminder_id);
        }
        Action::DeleteTemplate { template_id } => {
            s.delete_template(&template_id);
        }
        Action::SaveAdd => {
            s.save_new();
        }
        Action::ToggleEditReminder { reminder_id } => {
            s.toggle_edit_reminder(&reminder_id);
        }
        Action::SetEditField { field, value } => {
            if let Some(edit) = s.editing.as_mut() {
                match field {
                    EditFieldWire::Name => edit.name = value,
                    EditFieldWire::Dosage => edit.dosage = value,
                    EditFieldWire::Instructions => edit.instructions = value,
                    EditFieldWire::Tags => {
                        let parsed = parse_tags_text(&value);
                        edit.tags = if edit.kind == ReminderKind::Medication {
                            with_appointment_tag(&parsed, false)
                        } else {
                            parsed
                        };
                    }
                }
            }
        }
        Action::SetEditAppointment { enabled } => {
            let next = enabled.unwrap_or_else(|| {
                !s.editing
                    .as_ref()
                    .is_some_and(|edit| edit.is_appointment())
            });
            s.set_edit_appointment(next);
        }
        Action::SetEditScheduleKind { kind } => {
            s.set_edit_schedule_kind(kind.into());
        }
        Action::ToggleEditScheduleDay { day } => {
            if (0..=6).contains(&day)
                && let Some(edit) = s.editing.as_mut()
            {
                edit.schedule.days_of_week = toggle_day(&edit.schedule.days_of_week, day);
            }
        }
        Action::SetEditScheduleField { field, value } => {
            if let Some(edit) = s.editing.as_mut() {
                apply_timing_field(&mut edit.schedule, field, value);
            }
        }
        Action::SetEditTimezonePolicy { mode, zone_id } => {
            s.set_edit_timezone_policy(matches!(mode, TimezonePolicyModeWire::FixedZone), zone_id);
        }
        Action::SaveEditReminder => {
            s.save_edit_reminder();
        }
        Action::ToggleSpacingRulesPanel { open } => {
            s.toggle_spacing_rules_panel(open);
        }
        Action::SetSpacingRuleDraft {
            reminder_a_id,
            reminder_b_id,
            min_gap_minutes,
            label,
            active,
        } => {
            s.spacing_rule_draft.error = None;
            if let Some(a) = reminder_a_id {
                s.spacing_rule_draft.reminder_a_id = a;
            }
            if let Some(b) = reminder_b_id {
                s.spacing_rule_draft.reminder_b_id = b;
            }
            if let Some(gap) = min_gap_minutes {
                s.spacing_rule_draft.min_gap_minutes = gap;
            }
            if let Some(lbl) = label {
                s.spacing_rule_draft.label = lbl;
            }
            if let Some(act) = active {
                s.spacing_rule_draft.active = act;
            }
        }
        Action::EditSpacingRule { rule_id } => {
            s.edit_spacing_rule(&rule_id);
        }
        Action::CancelEditSpacingRule => {
            s.reset_spacing_rule_draft();
        }
        Action::SaveSpacingRule => {
            s.save_spacing_rule();
        }
        Action::ToggleSpacingRuleActive { rule_id } => {
            s.toggle_spacing_rule_active(&rule_id);
        }
        Action::DeleteSpacingRule { rule_id } => {
            s.delete_spacing_rule(&rule_id);
        }
        Action::TogglePlansPanel { open } => {
            s.toggle_plans_panel(open);
        }
        Action::SetPlanDraftField { field, value } => {
            s.plan_draft.error = None;
            match field {
                PlanDraftFieldWire::Name => s.plan_draft.name = value,
                PlanDraftFieldWire::AnchorDate => s.plan_draft.anchor_date = value,
                PlanDraftFieldWire::AnchorTime => s.plan_draft.anchor_time = value,
            }
        }
        Action::AddPlanStep => {
            s.add_plan_step();
        }
        Action::RemovePlanStep { index } => {
            s.remove_plan_step(index);
        }
        Action::SetPlanStepField {
            index,
            field,
            value,
        } => {
            s.plan_draft.error = None;
            if let Some(step) = s.plan_draft.steps.get_mut(index) {
                match field {
                    PlanStepFieldWire::ReminderId => step.reminder_id = value,
                    PlanStepFieldWire::OffsetMode => {
                        step.offset_mode = match value.as_str() {
                            "minutes_from_anchor" => PlanOffsetMode::MinutesFromAnchor,
                            _ => PlanOffsetMode::CivilDayTime,
                        };
                    }
                    PlanStepFieldWire::OffsetDays => step.offset_days = value,
                    PlanStepFieldWire::Time => step.time = value,
                    PlanStepFieldWire::OffsetMinutes => step.offset_minutes = value,
                    PlanStepFieldWire::Action => {
                        step.action = match value.as_str() {
                            "override_occurrence" => PlanStepAction::OverrideOccurrence,
                            _ => PlanStepAction::UpdateSchedule,
                        };
                    }
                    PlanStepFieldWire::Label => step.label = value,
                }
            }
        }
        Action::EditPlan { plan_id } => {
            s.edit_plan(&plan_id);
        }
        Action::CancelEditPlan => {
            s.reset_plan_draft();
        }
        Action::SavePlan => {
            s.save_plan();
        }
        Action::ShiftPlanAnchor {
            plan_id,
            anchor_date,
            anchor_time,
            anchor_at_ms,
        } => {
            s.shift_plan_anchor(&plan_id, anchor_date, anchor_time, anchor_at_ms);
        }
        Action::DeletePlan { plan_id } => {
            s.delete_plan(&plan_id);
        }
        Action::ApprovePlanProposal { plan_id, step_id } => {
            s.approve_plan_proposal(&plan_id, step_id.as_deref());
        }
        Action::DismissPlanProposal { plan_id, step_id } => {
            s.dismiss_plan_proposal(&plan_id, step_id.as_deref());
        }
        Action::AddPhase { target } => {
            if let Some(form) = target_form_mut(s, target) {
                form.phases.push(PhaseDraft::default_stage());
            }
        }
        Action::RemovePhase { target, index } => {
            if let Some(form) = target_form_mut(s, target)
                && form.phases.len() > 1
                && index < form.phases.len()
            {
                form.phases.remove(index);
            }
        }
        Action::SetPhaseField {
            target,
            index,
            field,
            value,
        } => {
            if let Some(form) = target_form_mut(s, target)
                && let Some(phase) = form.phases.get_mut(index)
            {
                match field {
                    PhaseFieldWire::DurationDays => phase.duration_days = value,
                    PhaseFieldWire::Times => phase.times = value,
                    PhaseFieldWire::DoseUnits => phase.dose_units = value,
                }
            }
        }
        Action::ToggleSupplyCheck => {
            s.supply_check_open = !s.supply_check_open;
        }
        Action::SetSupplyCheckDays { days } => {
            s.supply_check_days = match days {
                DaysInput::Text(t) => t,
                DaysInput::Int(n) => n.to_string(),
            };
        }
        Action::Pause { reminder_id } => {
            s.reminder_action(&reminder_id, ReminderAction::Pause);
        }
        Action::Resume { reminder_id } => {
            s.reminder_action(&reminder_id, ReminderAction::Resume);
        }
        Action::Stop { reminder_id } => {
            s.reminder_action(&reminder_id, ReminderAction::Stop);
        }
    }
}

fn target_form_mut(
    s: &mut UiState,
    explicit: Option<ScheduleTargetWire>,
) -> Option<&mut TimingForm> {
    let target = explicit.or(match s.screen {
        Screen::Add => Some(ScheduleTargetWire::Add),
        Screen::Reminders => Some(ScheduleTargetWire::Edit),
        Screen::Backlog => Some(ScheduleTargetWire::Timing),
        _ => None,
    })?;
    match target {
        ScheduleTargetWire::Add => Some(&mut s.adding.schedule),
        ScheduleTargetWire::Edit => s.editing.as_mut().map(|e| &mut e.schedule),
        ScheduleTargetWire::Timing => s.timing.reminder.is_some().then_some(&mut s.timing.form),
    }
}

fn apply_timing_field(form: &mut TimingForm, field: TimingFieldWire, value: String) {
    match field {
        TimingFieldWire::Times => form.times = value,
        TimingFieldWire::DaysOfMonth => form.days_of_month = value,
        TimingFieldWire::Every => form.every = value,
        TimingFieldWire::Unit => {
            if let Some(unit) = parse_interval_unit(&value) {
                form.unit = unit;
            }
        }
        TimingFieldWire::Date => form.date = value,
        TimingFieldWire::At => form.at = value,
        TimingFieldWire::Gap => form.gap = value,
        TimingFieldWire::GapUnit => {
            if let Some(unit) = parse_gap_unit(&value) {
                form.gap_unit = unit;
            }
        }
        TimingFieldWire::Limit => form.limit = value,
        TimingFieldWire::StartDate => form.start_date = value,
        TimingFieldWire::ActiveDays => form.active_days = value,
        TimingFieldWire::OffDays => form.off_days = value,
        TimingFieldWire::CycleDoseUnits => form.cycle_dose_units = value,
    }
}

fn parse_interval_unit(value: &str) -> Option<IntervalUnit> {
    match value.trim().to_ascii_lowercase().as_str() {
        "hours" => Some(IntervalUnit::Hours),
        "days" => Some(IntervalUnit::Days),
        "weeks" => Some(IntervalUnit::Weeks),
        _ => None,
    }
}

fn parse_gap_unit(value: &str) -> Option<GapUnit> {
    match value.trim().to_ascii_lowercase().as_str() {
        "minutes" => Some(GapUnit::Minutes),
        "hours" => Some(GapUnit::Hours),
        _ => None,
    }
}

fn resolve_reschedule_target(
    s: &UiState,
    reminder_id: &str,
    scheduled_time_ms: i64,
    target_ms: Option<i64>,
    preset: Option<ReschedulePreset>,
    date: Option<&str>,
    at: Option<&str>,
) -> Result<i64, &'static str> {
    if let Some(target) = target_ms {
        return Ok(target);
    }
    let now = s.now();
    let reference_moment = s
        .data
        .as_ref()
        .and_then(|d| {
            d.instances.iter().find(|i| {
                i.reminder_id == reminder_id
                    && i.scheduled_time == scheduled_time_ms
                    && i.status == InstanceStatus::Snoozed
            })
        })
        .and_then(|i| i.snoozed_until)
        .unwrap_or(scheduled_time_ms);

    let ref_time = Timestamp::from_millisecond(reference_moment)
        .map(|t| t.to_zoned(s.zone.clone()).time())
        .unwrap_or_else(|_| Time::new(9, 0, 0, 0).expect("09:00"));

    if let Some(preset) = preset {
        return match preset {
            ReschedulePreset::In1h => Ok(now + 3_600_000),
            ReschedulePreset::TomorrowSameTime => {
                Ok(tomorrow_at_same_time(reference_moment, now, &s.zone))
            }
            ReschedulePreset::NextWeekSameTime => {
                Ok(plus_days_at_same_time(reference_moment, 7, &s.zone))
            }
        };
    }

    if let Some(date_str) = date {
        let day = read_date(date_str, now, &s.zone)
            .ok_or("Type a day: today, tomorrow, Friday, Nov 20 or 2026-11-20")?;
        let time = match at.map(str::trim).filter(|a| !a.is_empty()) {
            Some(at_str) => {
                let clock = read_clock(at_str).ok_or("Type a time, like 3 pm or 15:00")?;
                let (h, m) = clock
                    .split_once(':')
                    .ok_or("Type a time, like 3 pm or 15:00")?;
                Time::new(
                    h.parse().map_err(|_| "Type a time, like 3 pm or 15:00")?,
                    m.parse().map_err(|_| "Type a time, like 3 pm or 15:00")?,
                    0,
                    0,
                )
                .map_err(|_| "Type a time, like 3 pm or 15:00")?
            }
            None => ref_time,
        };
        return Ok(day
            .to_datetime(time)
            .to_zoned(s.zone.clone())
            .map_err(|_| "Date out of range")?
            .timestamp()
            .as_millisecond());
    }

    Err("Choose a date and time")
}

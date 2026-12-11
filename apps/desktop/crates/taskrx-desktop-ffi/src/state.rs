//! The Companion's state: projected local encrypted `EventStore` data, offline-first writes,
//! and Relay auth/sync status.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use taskrx_core::batch::{BatchAction, batch_slots_with_spacing};
use taskrx_core::domain::{
    APPOINTMENT_TAG, DEFAULT_PROFILE_ID, InstanceStatus, NoticeResolution, OccurrenceOverride,
    PlanStep, PlanStepAction, PlanStepOffset, Priority, Reminder, ReminderAction, ReminderKind,
    ScheduleTimes, TimezonePolicy, default_profile_id, is_appointment, normalize_profile_id,
    parse_civil_date, with_override,
};
use taskrx_core::events::{DomainEvent, MasterKey, PatchField};
use taskrx_core::parser::{
    PhraseReading, ReminderDraft, is_savable_draft, read_phrase, with_kind, with_name,
};
use taskrx_core::plan::PlanProposal;
use taskrx_core::snooze::{snooze_minutes_or_default, snooze_until};
use taskrx_core::sweep::GRACE_PERIOD_MS;
use taskrx_core::tasks::{
    TaskRescheduleOutcome, TaskReschedulePlan, TaskRescheduleRefusal, plan_task_reschedule,
};
use taskrx_core::template::template_to_draft;
use taskrx_core::time::{instant_at, local_date, resolve_zone};
use taskrx_core::timeline::TimelineRow;
use taskrx_desktop_service::connection::Event;
use taskrx_desktop_service::data::Data;
use taskrx_desktop_service::screens::backlog::{RECORD_AGAIN_MS, just_recorded, last_record};
use taskrx_desktop_service::screens::catch_up::catch_up;
use taskrx_desktop_service::screens::proposals::{
    apply_patch, plan_proposals_for_plan, proposals,
};
use taskrx_desktop_service::screens::timing::{
    TimingForm, TimingKind, form_for, form_from_schedule, read_clock, read_date, read_form,
};
use taskrx_desktop_service::screens::today::{Row, Today, TodayInput, today};
use taskrx_desktop_service::writes::{
    Answer, Moment, NewReminder, Refusal, ReminderPatch, UpsertPlanInput, UpsertSpacingRuleInput,
    UpsertTemplateInput, WriteAction, answer_events, apply_plan_proposals_action,
    archive_profile_events, delete_plan_events, delete_spacing_rule_events, delete_template_action,
    notice_resolve_events, reminder_action_patch, reminder_create_events, reminder_patch_events,
    shift_plan_anchor_events, take_back_record_events, template_from_reminder_action,
    upsert_plan_events, upsert_profile_events, upsert_spacing_rule_events, upsert_template_action,
};

use crate::host::Backend;
use crate::words;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// Reading the keyring.
    Starting,
    SignedOut {
        problem: Option<String>,
    },
    SignedIn,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuthState {
    pub email: String,
    pub code: String,
    pub recovery_key: String,
    pub code_sent: bool,
    pub busy: bool,
    pub problem: Option<String>,
}

/// The screen shown once signed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Today,
    CatchUp,
    Backlog,
    Proposals,
    Add,
    Reminders,
}

/// Schedule / tag filter on the Reminders screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemindersFilter {
    All,
    Recurring,
    AsNeeded,
    Backlog,
    Once,
    Appointments,
}

impl RemindersFilter {
    pub fn wire(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Recurring => "recurring",
            Self::AsNeeded => "as_needed",
            Self::Backlog => "backlog",
            Self::Once => "once",
            Self::Appointments => "appointments",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Recurring => "Recurring",
            Self::AsNeeded => "As needed",
            Self::Backlog => "Backlog",
            Self::Once => "One-time",
            Self::Appointments => "Appointments",
        }
    }

    pub fn matches(self, reminder: &Reminder) -> bool {
        match self {
            Self::All => true,
            Self::Recurring => matches!(
                reminder.schedule,
                ScheduleTimes::Daily { .. }
                    | ScheduleTimes::Weekly { .. }
                    | ScheduleTimes::Monthly { .. }
                    | ScheduleTimes::Interval { .. }
                    | ScheduleTimes::Cycle { .. }
                    | ScheduleTimes::Phased { .. }
            ),
            Self::AsNeeded => matches!(reminder.schedule, ScheduleTimes::AsNeeded { .. }),
            Self::Backlog => matches!(reminder.schedule, ScheduleTimes::None),
            Self::Once => matches!(reminder.schedule, ScheduleTimes::Once { .. }),
            Self::Appointments => is_appointment(reminder),
        }
    }
}

pub fn parse_tags_text(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for piece in raw.split(',') {
        let trimmed = piece.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing: &String| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    out
}

pub fn format_tags_text(tags: &[String]) -> String {
    tags.join(", ")
}

pub fn has_appointment_tag(tags: &[String]) -> bool {
    tags.iter()
        .any(|tag| tag.trim().eq_ignore_ascii_case(APPOINTMENT_TAG))
}

pub fn with_appointment_tag(tags: &[String], enabled: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(tags.len() + 1);
    for tag in tags {
        let trimmed = tag.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !enabled && trimmed.eq_ignore_ascii_case(APPOINTMENT_TAG) {
            continue;
        }
        if !out.iter().any(|existing| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    if enabled && !has_appointment_tag(&out) {
        out.push(APPOINTMENT_TAG.to_string());
    }
    out
}

/// The Add screen: optional template / quick-fill phrase plus the always-editable form and schedule.
#[derive(Debug)]
pub struct Adding {
    pub profile_id: String,
    pub selected_template_id: Option<String>,
    pub phrase: String,
    pub reading: Option<PhraseReading>,
    pub kind: ReminderKind,
    pub name: String,
    pub dosage: String,
    pub instructions: String,
    pub schedule: TimingForm,
    pub timezone_fixed: bool,
    pub timezone_zone_id: String,
    pub tags: Vec<String>,
    pub pills_per_dose: String,
    pub refill_reminder_days: String,
    pub rxcui: String,
}

impl Adding {
    pub fn new_at(now: i64, zone: &TimeZone) -> Adding {
        Adding {
            profile_id: default_profile_id(),
            selected_template_id: None,
            phrase: String::new(),
            reading: None,
            kind: ReminderKind::Medication,
            name: String::new(),
            dosage: String::new(),
            instructions: String::new(),
            schedule: form_for(TimingKind::Daily, now, zone),
            timezone_fixed: false,
            timezone_zone_id: String::new(),
            tags: Vec::new(),
            pills_per_dose: String::new(),
            refill_reminder_days: String::new(),
            rxcui: String::new(),
        }
    }

    pub fn is_appointment(&self) -> bool {
        self.kind == ReminderKind::Task && has_appointment_tag(&self.tags)
    }

    pub fn parsed_pills_per_dose(&self) -> Result<Option<f64>, &'static str> {
        if self.kind != ReminderKind::Medication {
            return Ok(None);
        }
        let trimmed = self.pills_per_dose.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        trimmed
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(Some)
            .ok_or("Pills per dose must be a positive number, like 1 or 0.5")
    }

    pub fn parsed_refill_reminder_days(&self) -> Result<Option<i32>, &'static str> {
        if self.kind != ReminderKind::Medication {
            return Ok(None);
        }
        let trimmed = self.refill_reminder_days.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        trimmed
            .parse::<i32>()
            .ok()
            .filter(|&d| d >= 0)
            .map(Some)
            .ok_or("Refill reminder days must be a whole number 0 or greater")
    }

    pub fn resolved_timezone_policy(&self) -> Option<TimezonePolicy> {
        if !self.timezone_fixed {
            return Some(TimezonePolicy::FollowLocalClock);
        }
        let trimmed = self.timezone_zone_id.trim();
        resolve_zone(trimmed).map(|_| TimezonePolicy::FixedZone {
            zone_id: trimmed.to_string(),
        })
    }
}

impl Default for Adding {
    fn default() -> Self {
        Self::new_at(
            jiff::Timestamp::now().as_millisecond(),
            &TimeZone::system(),
        )
    }
}

/// Inline editor for an existing reminder on the Reminders screen: one open at a time.
#[derive(Debug, Clone)]
pub struct EditingReminder {
    pub reminder_id: String,
    pub profile_id: String,
    pub kind: ReminderKind,
    pub name: String,
    pub dosage: String,
    pub instructions: String,
    pub schedule: TimingForm,
    pub timezone_fixed: bool,
    pub timezone_zone_id: String,
    pub tags: Vec<String>,
}

impl EditingReminder {
    pub fn is_appointment(&self) -> bool {
        self.kind == ReminderKind::Task && has_appointment_tag(&self.tags)
    }

    pub fn resolved_timezone_policy(&self) -> Option<TimezonePolicy> {
        if !self.timezone_fixed {
            return Some(TimezonePolicy::FollowLocalClock);
        }
        let trimmed = self.timezone_zone_id.trim();
        resolve_zone(trimmed).map(|_| TimezonePolicy::FixedZone {
            zone_id: trimmed.to_string(),
        })
    }
}

/// Draft form for creating or editing a user-declared profile-scoped `SpacingRule` (ADR 0024).
#[derive(Debug, Clone)]
pub struct SpacingRuleDraft {
    pub rule_id: Option<String>,
    pub reminder_a_id: String,
    pub reminder_b_id: String,
    pub min_gap_minutes: String,
    pub label: String,
    pub active: bool,
    pub error: Option<String>,
}

impl SpacingRuleDraft {
    pub fn new() -> Self {
        Self {
            rule_id: None,
            reminder_a_id: String::new(),
            reminder_b_id: String::new(),
            min_gap_minutes: "240".to_string(),
            label: String::new(),
            active: true,
            error: None,
        }
    }

    pub fn parsed_gap_minutes(&self) -> Option<i32> {
        self.min_gap_minutes
            .trim()
            .parse::<i32>()
            .ok()
            .filter(|&m| m > 0)
    }
}

impl Default for SpacingRuleDraft {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanOffsetMode {
    CivilDayTime,
    MinutesFromAnchor,
}

impl PlanOffsetMode {
    pub fn wire(self) -> &'static str {
        match self {
            Self::CivilDayTime => "civil_day_time",
            Self::MinutesFromAnchor => "minutes_from_anchor",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PlanStepDraft {
    pub id: String,
    pub reminder_id: String,
    pub offset_mode: PlanOffsetMode,
    pub offset_days: String,
    pub time: String,
    pub offset_minutes: String,
    pub action: PlanStepAction,
    pub label: String,
}

impl PlanStepDraft {
    pub fn new_default(index: usize) -> Self {
        Self {
            id: format!("step-{}", index + 1),
            reminder_id: String::new(),
            offset_mode: PlanOffsetMode::CivilDayTime,
            offset_days: "-1".to_string(),
            time: "18:00".to_string(),
            offset_minutes: "-60".to_string(),
            action: PlanStepAction::UpdateSchedule,
            label: String::new(),
        }
    }

    pub fn to_step(&self, index: usize) -> Result<PlanStep, String> {
        let id = if self.id.trim().is_empty() {
            format!("step-{}", index + 1)
        } else {
            self.id.trim().to_string()
        };
        let reminder_id = self.reminder_id.trim().to_string();
        if reminder_id.is_empty() {
            return Err(format!("Step {} needs a reminder", index + 1));
        }
        let offset = match self.offset_mode {
            PlanOffsetMode::CivilDayTime => {
                let offset_days = self
                    .offset_days
                    .trim()
                    .parse::<i32>()
                    .map_err(|_| format!("Step {} day offset must be a whole number", index + 1))?;
                let time = read_clock(&self.time)
                    .ok_or_else(|| format!("Step {} time must be HH:MM (e.g. 18:00)", index + 1))?;
                PlanStepOffset::CivilDayTime { offset_days, time }
            }
            PlanOffsetMode::MinutesFromAnchor => {
                let offset_minutes = self.offset_minutes.trim().parse::<i64>().map_err(|_| {
                    format!("Step {} minute offset must be a whole number", index + 1)
                })?;
                PlanStepOffset::MinutesFromAnchor { offset_minutes }
            }
        };
        let label = {
            let trimmed = self.label.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        };
        Ok(PlanStep {
            id,
            reminder_id,
            offset,
            action: self.action,
            label,
        })
    }
}

#[derive(Debug, Clone)]
pub struct PlanDraft {
    pub plan_id: Option<String>,
    pub name: String,
    pub anchor_date: String,
    pub anchor_time: String,
    pub steps: Vec<PlanStepDraft>,
    pub error: Option<String>,
}

impl PlanDraft {
    pub fn new_at(now: i64, zone: &TimeZone) -> Self {
        let tomorrow = local_date(now, zone)
            .checked_add(1.days())
            .unwrap_or_else(|_| local_date(now, zone));
        Self {
            plan_id: None,
            name: String::new(),
            anchor_date: format!(
                "{:04}-{:02}-{:02}",
                tomorrow.year(),
                tomorrow.month(),
                tomorrow.day()
            ),
            anchor_time: "09:00".to_string(),
            steps: vec![PlanStepDraft::new_default(0)],
            error: None,
        }
    }
}

impl Default for PlanDraft {
    fn default() -> Self {
        Self::new_at(Timestamp::now().as_millisecond(), &TimeZone::system())
    }
}

/// "Give it a time" on a Backlog item: which item, and the picker's fields as typed.
pub struct Timing {
    /// The item whose picker is open; one at a time.
    pub reminder: Option<String>,
    pub form: TimingForm,
}

impl std::ops::Deref for Timing {
    type Target = TimingForm;

    fn deref(&self) -> &Self::Target {
        &self.form
    }
}

impl std::ops::DerefMut for Timing {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.form
    }
}

impl Timing {
    pub fn closed() -> Timing {
        Timing::starting(None, form_for(TimingKind::Daily, 0, &TimeZone::UTC))
    }

    pub fn starting(reminder: Option<String>, form: TimingForm) -> Timing {
        Timing { reminder, form }
    }

    /// The fields as the service reads them.
    pub fn form(&self) -> TimingForm {
        self.form.clone()
    }
}

/// How long after a press-twice button asks that a press counts as the answer. A double-click
/// lands both presses well inside it; a person who reads the question takes longer.
pub const SETTLE_MS: i64 = 1_000;

fn confirmed(slot: &mut Option<String>, armed_at: &mut i64, id: &str, now: i64) -> bool {
    if slot.as_deref() != Some(id) {
        *slot = Some(id.to_string());
        *armed_at = now;
        return false;
    }
    if now - *armed_at < SETTLE_MS {
        return false;
    }
    *slot = None;
    true
}

/// The last bulk answer of Catch up, so one press takes it all back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulkUndo {
    pub message: String,
    pub moments: Vec<(String, i64)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub text: String,
    pub failed: bool,
    /// Seconds since `start_instant`.
    pub until: f64,
}

pub struct UiState {
    pub phase: Phase,
    pub auth: AuthState,
    pub backend: Option<Arc<dyn Backend>>,
    pub already_running: bool,
    pub connected: bool,
    pub data: Option<Data>,
    pub pending_count: usize,
    pub last_data_seq: u64,
    pub user_email: Option<String>,
    pub recovery_key: Option<String>,
    pub problem: Option<String>,
    pub sync_warning: Option<String>,
    pub screen: Screen,
    pub active_profile_id: String,
    pub profiles_panel_open: bool,
    pub profile_draft: String,
    pub profile_error: Option<String>,
    pub spacing_rules_panel_open: bool,
    pub spacing_rule_draft: SpacingRuleDraft,
    pub plans_panel_open: bool,
    pub plan_draft: PlanDraft,
    /// Dismissed `(plan_id, plan_updated_at, step_id)` entries so fresh anchor shifts resurface.
    pub dismissed_plan_proposals: HashSet<(String, i64, String)>,
    pub reminders_tab: ReminderKind,
    pub reminders_med_filter: RemindersFilter,
    pub reminders_task_filter: RemindersFilter,
    pub supply_check_open: bool,
    pub supply_check_days: String,
    pub adding: Adding,
    /// Inline editor for an existing Reminder on the Reminders screen.
    pub editing: Option<EditingReminder>,
    /// The Reminder whose Stop was pressed once: a second press stops it for good.
    pub confirm_stop: Option<String>,
    pub armed_at: i64,
    pub kind: Option<ReminderKind>,
    pub recorded: HashMap<String, i64>,
    /// The Backlog item whose Record again was pressed once: a second press records it.
    pub confirm_again: Option<String>,
    pub timing: Timing,
    pub bulk_undo: Option<BulkUndo>,
    pub day_offset: i32,
    pub hide_done: bool,
    pub as_needed_expanded: bool,
    pub toast: Option<Toast>,
    pub zone: TimeZone,
    /// A fixed clock for headless scenes; the wall clock otherwise.
    pub fixed_now: Option<i64>,
    pub start_instant: Instant,
    pub clock: f64,
    pub drawn_tick: i64,
}

/// A row's identity on screen: its Reminder and moment.
pub fn row_key(reminder_id: &str, scheduled_time: i64) -> String {
    format!("row-{reminder_id}-{scheduled_time}")
}

pub const TOAST_SECONDS: f64 = 4.0;

impl Default for UiState {
    fn default() -> Self {
        Self::new()
    }
}

impl UiState {
    pub fn new() -> UiState {
        UiState {
            phase: Phase::Starting,
            auth: AuthState::default(),
            backend: None,
            already_running: false,
            connected: false,
            data: None,
            pending_count: 0,
            last_data_seq: 0,
            user_email: None,
            recovery_key: None,
            problem: None,
            sync_warning: None,
            screen: Screen::Today,
            active_profile_id: default_profile_id(),
            profiles_panel_open: false,
            profile_draft: String::new(),
            profile_error: None,
            spacing_rules_panel_open: false,
            spacing_rule_draft: SpacingRuleDraft::new(),
            plans_panel_open: false,
            plan_draft: PlanDraft::default(),
            dismissed_plan_proposals: HashSet::new(),
            reminders_tab: ReminderKind::Medication,
            reminders_med_filter: RemindersFilter::All,
            reminders_task_filter: RemindersFilter::Recurring,
            supply_check_open: false,
            supply_check_days: "7".to_string(),
            adding: Adding::default(),
            editing: None,
            confirm_stop: None,
            armed_at: 0,
            kind: None,
            recorded: HashMap::new(),
            confirm_again: None,
            timing: Timing::closed(),
            bulk_undo: None,
            day_offset: 0,
            hide_done: true,
            as_needed_expanded: false,
            toast: None,
            zone: TimeZone::system(),
            fixed_now: None,
            start_instant: Instant::now(),
            clock: 0.0,
            drawn_tick: 0,
        }
    }

    /// Resets transient/UI state for deterministic headless scene loading.
    pub fn reset_for_scene(&mut self) {
        let backend = self.backend.take();
        drop(backend);
        *self = UiState::new();
    }

    pub fn now(&self) -> i64 {
        self.fixed_now
            .unwrap_or_else(|| jiff::Timestamp::now().as_millisecond())
    }

    pub fn resolved_active_profile_id(&self) -> String {
        match self.data.as_ref() {
            Some(data) => data.resolve_active_profile_id(&self.active_profile_id),
            None => normalize_profile_id(Some(&self.active_profile_id)),
        }
    }

    fn clear_profile_transient_state(&mut self) {
        self.editing = None;
        self.timing = Timing::closed();
        self.confirm_stop = None;
        self.confirm_again = None;
        self.bulk_undo = None;
        self.kind = None;
        self.spacing_rule_draft = SpacingRuleDraft::new();
        self.plan_draft = PlanDraft::new_at(self.now(), &self.zone);
    }

    fn reconcile_active_profile(&mut self) {
        let resolved = self.resolved_active_profile_id();
        if self.active_profile_id != resolved {
            self.active_profile_id = resolved.clone();
            self.clear_profile_transient_state();
        }
        if let Some(data) = self.data.as_ref() {
            self.adding.profile_id = data.resolve_active_profile_id(&self.adding.profile_id);
        }
    }

    pub fn today(&self) -> Option<Today> {
        let data = self.data.as_ref()?;
        let profile_id = self.resolved_active_profile_id();
        Some(today(&TodayInput {
            data,
            profile_id: &profile_id,
            now: self.now(),
            zone: &self.zone,
            day_offset: self.day_offset,
        }))
    }

    pub fn tab(&self, today: &Today) -> ReminderKind {
        self.kind.unwrap_or(today.opens_on)
    }

    pub fn say(&mut self, text: impl Into<String>, failed: bool) {
        self.clock = self.start_instant.elapsed().as_secs_f64();
        self.toast = Some(Toast {
            text: text.into(),
            failed,
            until: self.clock + TOAST_SECONDS,
        });
    }

    /// Advances monotonic/wall clock: expires finished toasts and detects 30s timeline rollovers.
    pub fn tick(&mut self) -> bool {
        let clock = self.start_instant.elapsed().as_secs_f64();
        self.clock = clock;
        let mut changed = false;
        if self.toast.as_ref().is_some_and(|t| clock >= t.until) {
            self.toast = None;
            changed = true;
        }
        let tick = self.now() / 30_000;
        if tick != self.drawn_tick {
            self.drawn_tick = tick;
            changed = true;
        }
        changed
    }

    /// Handles background connection/sync events from `taskrx-desktop-service`.
    pub fn on_event(&mut self, event: Event) {
        match event {
            Event::Connected(up) => self.connected = up,
            Event::Data {
                data,
                pending_count,
                seq,
            } => {
                if seq >= self.last_data_seq {
                    self.last_data_seq = seq;
                    self.pending_count = pending_count;
                    self.data = Some(data);
                    self.problem = None;
                    self.reconcile_active_profile();
                }
            }
            Event::SyncWarning(warning) => self.sync_warning = warning,
            Event::SignedOut => {
                self.signed_out(Some("Session ended — please sign in again".to_string()));
            }
            Event::Wrote { ticket: _, result } => {
                if let Err(e) = result {
                    self.say(format!("Couldn't save that: {e}"), true);
                }
            }
        }
    }

    /// Requests a 6-digit email passcode from the Relay.
    pub fn send_code(&mut self, email: Option<String>) {
        if let Some(e) = email {
            self.auth.email = e;
        }
        let trimmed = self.auth.email.trim().to_string();
        if trimmed.is_empty() || !trimmed.contains('@') {
            self.auth.problem = Some("Enter a valid email address".to_string());
            return;
        }
        let Some(backend) = self.backend.clone() else {
            self.auth.problem = Some("Sign in is unavailable in this preview scene".to_string());
            return;
        };
        self.auth.email = trimmed.clone();
        self.auth.busy = true;
        self.auth.problem = None;
        backend.send_code(trimmed);
    }

    /// Verifies the email passcode (+ optional Recovery Key) with the Relay.
    pub fn verify_code(
        &mut self,
        email: Option<String>,
        code: Option<String>,
        recovery_key: Option<String>,
    ) {
        if let Some(e) = email {
            self.auth.email = e;
        }
        if let Some(c) = code {
            self.auth.code = c;
        }
        if let Some(rk) = recovery_key {
            self.auth.recovery_key = rk;
        }
        let trimmed_email = self.auth.email.trim().to_string();
        if trimmed_email.is_empty() || !trimmed_email.contains('@') {
            self.auth.problem = Some("Enter a valid email address".to_string());
            return;
        }
        let cleaned_code: String = self
            .auth
            .code
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        if cleaned_code.is_empty() {
            self.auth.problem = Some("Enter the 6-digit passcode from your email".to_string());
            return;
        }
        let rk = self.auth.recovery_key.trim().to_string();
        if !rk.is_empty()
            && let Err(e) = MasterKey::from_recovery_key(&rk)
        {
            self.auth.problem = Some(e.to_string());
            return;
        }
        let Some(backend) = self.backend.clone() else {
            self.auth.problem = Some("Sign in is unavailable in this preview scene".to_string());
            return;
        };
        self.auth.busy = true;
        self.auth.problem = None;
        backend.verify_code(trimmed_email, cleaned_code, (!rk.is_empty()).then_some(rk));
    }

    /// Returns to Step 1 of email-code auth and cancels any in-flight auth request.
    pub fn change_email(&mut self) {
        if let Some(backend) = self.backend.clone() {
            backend.cancel_sign_in();
        }
        self.auth.code_sent = false;
        self.auth.code.clear();
        self.auth.recovery_key.clear();
        self.auth.busy = false;
        self.auth.problem = None;
        self.phase = Phase::SignedOut { problem: None };
    }

    /// Back to the sign-in screen, forgetting in-memory state (never wipes `events-*.db`).
    pub fn signed_out(&mut self, problem: Option<String>) {
        if let Some(backend) = &self.backend {
            backend.disconnect();
        }
        self.phase = Phase::SignedOut { problem };
        self.auth = AuthState::default();
        self.data = None;
        self.pending_count = 0;
        self.last_data_seq = 0;
        self.user_email = None;
        self.recovery_key = None;
        self.problem = None;
        self.sync_warning = None;
        self.connected = false;
        self.recorded.clear();
        self.confirm_again = None;
        self.confirm_stop = None;
        self.timing = Timing::closed();
        self.bulk_undo = None;
        self.adding = Adding::new_at(self.now(), &self.zone);
        self.editing = None;
        self.as_needed_expanded = false;
        self.reminders_tab = ReminderKind::Medication;
        self.reminders_med_filter = RemindersFilter::All;
        self.reminders_task_filter = RemindersFilter::Recurring;
        self.supply_check_open = false;
        self.supply_check_days = "7".to_string();
        self.active_profile_id = default_profile_id();
        self.profiles_panel_open = false;
        self.profile_draft.clear();
        self.profile_error = None;
        self.spacing_rules_panel_open = false;
        self.spacing_rule_draft = SpacingRuleDraft::new();
        self.plans_panel_open = false;
        self.plan_draft = PlanDraft::new_at(self.now(), &self.zone);
        self.dismissed_plan_proposals.clear();
        self.screen = Screen::Today;
    }

    fn execute_writes(&mut self, writes: Vec<WriteAction>, done: String) -> bool {
        if writes.is_empty() {
            if !done.is_empty() {
                self.say(done, false);
            }
            return true;
        }
        let Some(backend) = self.backend.clone() else {
            self.say("Not signed in", true);
            return false;
        };
        match backend.write(writes, self.now()) {
            Ok(outcome) => {
                if outcome.seq >= self.last_data_seq {
                    self.last_data_seq = outcome.seq;
                    self.pending_count = outcome.pending_count;
                    self.data = Some(outcome.data);
                    self.problem = None;
                    self.reconcile_active_profile();
                }
                if !done.is_empty() {
                    self.say(done, false);
                }
                true
            }
            Err(e) => {
                self.say(format!("Couldn't save that: {e}"), true);
                false
            }
        }
    }

    pub fn switch_profile(&mut self, profile_id: &str) {
        let Some(data) = self.data.as_ref() else {
            self.say("Not signed in", true);
            return;
        };
        let Some(target) = data.profile(profile_id).filter(|p| p.active) else {
            self.say("That profile wasn't found", true);
            return;
        };
        let target_id = target.id.clone();
        self.profile_error = None;
        if self.active_profile_id != target_id {
            self.active_profile_id = target_id.clone();
            self.clear_profile_transient_state();
        }
        self.adding.profile_id = target_id;
    }

    pub fn toggle_profiles_panel(&mut self, open: Option<bool>) {
        let next = open.unwrap_or(!self.profiles_panel_open);
        self.profiles_panel_open = next;
        self.profile_error = None;
        if !next {
            self.profile_draft.clear();
        }
    }

    pub fn add_profile(&mut self, name: Option<String>) {
        let Some(user) = self.user_id() else {
            self.say("Not signed in", true);
            return;
        };
        let Some(data) = self.data.as_ref() else {
            self.say("Not signed in", true);
            return;
        };
        let candidate = name.unwrap_or_else(|| self.profile_draft.clone());
        let trimmed = candidate.trim().to_string();
        if trimmed.is_empty() {
            let msg = "Enter a profile name".to_string();
            self.profile_error = Some(msg.clone());
            self.say(msg, true);
            return;
        }
        let now = self.now();
        match upsert_profile_events(data, &user, None, &trimmed, now) {
            Ok((_, events)) => {
                if self.execute_writes(vec![WriteAction::Events(events)], format!("{trimmed} added")) {
                    self.profile_draft.clear();
                    self.profile_error = None;
                }
            }
            Err(refusal) => {
                let msg = refused(&refusal);
                self.profile_error = Some(msg.clone());
                self.say(msg, true);
            }
        }
    }

    pub fn rename_profile(&mut self, profile_id: &str, name: &str) {
        let Some(user) = self.user_id() else {
            self.say("Not signed in", true);
            return;
        };
        let Some(data) = self.data.as_ref() else {
            self.say("Not signed in", true);
            return;
        };
        let trimmed_name = name.trim().to_string();
        if trimmed_name.is_empty() {
            let msg = "Enter a profile name".to_string();
            self.profile_error = Some(msg.clone());
            self.say(msg, true);
            return;
        }
        let Some(existing) = data.profile(profile_id).filter(|p| p.active) else {
            let msg = "That profile wasn't found".to_string();
            self.profile_error = Some(msg.clone());
            self.say(msg, true);
            return;
        };
        let id = existing.id.clone();
        let now = self.now();
        match upsert_profile_events(data, &user, Some(&id), &trimmed_name, now) {
            Ok((_, events)) => {
                if self.execute_writes(
                    vec![WriteAction::Events(events)],
                    format!("Renamed to {trimmed_name}"),
                ) {
                    self.profile_error = None;
                }
            }
            Err(refusal) => {
                let msg = refused(&refusal);
                self.profile_error = Some(msg.clone());
                self.say(msg, true);
            }
        }
    }

    pub fn archive_profile(&mut self, profile_id: &str) {
        let Some(data) = self.data.as_ref() else {
            self.say("Not signed in", true);
            return;
        };
        let trimmed = profile_id.trim();
        if trimmed == DEFAULT_PROFILE_ID {
            let msg = "The default profile can't be archived".to_string();
            self.profile_error = Some(msg.clone());
            self.say(msg, true);
            return;
        }
        let Some(existing) = data.profile(trimmed).filter(|p| p.active) else {
            let msg = "That profile wasn't found".to_string();
            self.profile_error = Some(msg.clone());
            self.say(msg, true);
            return;
        };
        let name = existing.name.clone();
        let now = self.now();
        match archive_profile_events(data, trimmed, now) {
            Ok(events) => {
                if self.execute_writes(
                    vec![WriteAction::Events(events)],
                    format!("{name} archived"),
                ) {
                    self.profile_error = None;
                }
            }
            Err(refusal) => {
                let msg = refused(&refusal);
                self.profile_error = Some(msg.clone());
                self.say(msg, true);
            }
        }
    }

    pub fn set_add_profile(&mut self, profile_id: &str) {
        let Some(data) = self.data.as_ref() else {
            self.say("Not signed in", true);
            return;
        };
        let Some(target) = data.profile(profile_id).filter(|p| p.active) else {
            self.say("That profile wasn't found", true);
            return;
        };
        self.adding.profile_id = target.id.clone();
    }

    /// Answers one row immediately in the local `EventStore`.
    pub fn answer(&mut self, row: &Row, answer: Answer, done: String) {
        let moment = Moment {
            reminder_id: &row.row.reminder_id,
            scheduled_time: row.row.scheduled_time,
            instance_id: row.row.instance_id.as_deref(),
        };
        let _ = self.send_moment(&moment, answer, done);
    }

    /// Answers all answerable medication rows sharing `(scheduled_time_ms, batch_group)` as one
    /// offline-first batch, respecting active `SpacingRule` splits (ADR 0024).
    pub fn answer_batch_slot(
        &mut self,
        scheduled_time_ms: i64,
        batch_group: Option<String>,
        action: BatchAction,
    ) {
        let Some(today) = self.today() else {
            self.say("Not signed in", true);
            return;
        };
        let (Some(data), Some(user)) = (self.data.as_ref(), self.user_id()) else {
            self.say("Not signed in", true);
            return;
        };
        let profile_id = self.resolved_active_profile_id();
        let spacing_rules = data.active_spacing_rules_for_profile(&profile_id);
        let target_group = batch_group
            .as_deref()
            .map(str::trim)
            .filter(|g| !g.is_empty())
            .map(str::to_string);
        let med_rows: Vec<TimelineRow> = today.medications.iter().map(|r| r.row.clone()).collect();
        let Some(slot) = batch_slots_with_spacing(&med_rows, &spacing_rules)
            .into_iter()
            .find(|slot| {
                slot.scheduled_time == scheduled_time_ms && slot.batch_group == target_group
            })
        else {
            return;
        };
        let rows = slot.rows;
        let now = self.now();
        let snooze = self.snooze_until();
        let mut writes = Vec::with_capacity(rows.len());
        for r in &rows {
            let moment = Moment {
                reminder_id: &r.reminder_id,
                scheduled_time: r.scheduled_time,
                instance_id: r.instance_id.as_deref(),
            };
            let answer = match action {
                BatchAction::Take => Answer::Take {
                    at: now,
                    units_consumed: None,
                },
                BatchAction::Snooze => Answer::Snooze { until: snooze },
                BatchAction::Skip => Answer::Skip,
            };
            match answer_events(data, &user, &moment, answer, now, &self.zone) {
                Ok(w) => writes.push(w),
                Err(refusal) => {
                    self.refuse(&refusal);
                    return;
                }
            }
        }
        if writes.is_empty() {
            return;
        }
        let count = writes.len();
        let word = match action {
            BatchAction::Take => "taken",
            BatchAction::Snooze => "snoozed",
            BatchAction::Skip => "skipped",
        };
        let _ = self.execute_writes(writes, format!("{count} {word}"));
    }

    /// Reschedules an open task occurrence to `target_ms` via `taskrx_core::tasks::plan_task_reschedule`.
    pub fn reschedule_task(&mut self, reminder_id: &str, scheduled_time_ms: i64, target_ms: i64) {
        let Some(data) = self.data.as_ref() else {
            self.say("Not signed in", true);
            return;
        };
        let Some(reminder) = data.reminder(reminder_id).cloned() else {
            self.say("That reminder wasn't found", true);
            return;
        };
        let now = self.now();
        let at_moment: Vec<_> = data
            .instances
            .iter()
            .filter(|i| i.reminder_id == reminder_id && i.scheduled_time == scheduled_time_ms)
            .cloned()
            .collect();
        let done = format!(
            "{} moved to {}, {}",
            reminder.name,
            words::day(target_ms, &self.zone),
            words::clock(target_ms, &self.zone)
        );
        let plan = match plan_task_reschedule(
            &reminder,
            scheduled_time_ms,
            target_ms,
            now,
            &at_moment,
            GRACE_PERIOD_MS,
        ) {
            TaskRescheduleOutcome::Allowed { plan } => plan,
            TaskRescheduleOutcome::Refused { reason } => {
                let msg = match reason {
                    TaskRescheduleRefusal::NotATask => "Only tasks can be rescheduled",
                    TaskRescheduleRefusal::AlreadyAnswered => "That task is already answered",
                    TaskRescheduleRefusal::Unchanged => "Choose a different time",
                    TaskRescheduleRefusal::InThePast => "That time has passed",
                    TaskRescheduleRefusal::NotAfter => "Recurring tasks can't be moved earlier",
                    TaskRescheduleRefusal::InAPause => "That task is paused then",
                };
                self.say(msg, true);
                return;
            }
        };
        match plan {
            TaskReschedulePlan::MoveOverride { from, to } => {
                let patch = ReminderPatch {
                    overrides: Some(with_override(
                        &reminder.overrides,
                        OccurrenceOverride {
                            from,
                            to,
                            notice_id: None,
                        },
                    )),
                    ..ReminderPatch::default()
                };
                match reminder_patch_events(data, reminder_id, &patch, now) {
                    Ok(events) => {
                        let _ = self.execute_writes(vec![WriteAction::Events(events)], done);
                    }
                    Err(refusal) => self.refuse(&refusal),
                }
            }
            TaskReschedulePlan::RescheduleOnce { to } => {
                let patch = ReminderPatch {
                    schedule: Some(ScheduleTimes::Once { at: to }),
                    ..ReminderPatch::default()
                };
                match reminder_patch_events(data, reminder_id, &patch, now) {
                    Ok(events) => {
                        let _ = self.execute_writes(vec![WriteAction::Events(events)], done);
                    }
                    Err(refusal) => self.refuse(&refusal),
                }
            }
            TaskReschedulePlan::DeferInstance {
                scheduled_time,
                until,
            } => {
                let instance_id = self
                    .today()
                    .and_then(|t| {
                        t.overdue
                            .into_iter()
                            .chain(t.due_today)
                            .chain(t.upcoming.into_iter().flat_map(|d| d.rows))
                            .find(|r| {
                                r.row.reminder_id == reminder_id
                                    && r.row.scheduled_time == scheduled_time
                            })
                            .and_then(|r| r.row.instance_id)
                    })
                    .or_else(|| at_moment.first().map(|i| i.id.clone()));
                let moment = Moment {
                    reminder_id,
                    scheduled_time,
                    instance_id: instance_id.as_deref(),
                };
                let _ = self.send_moment(&moment, Answer::Snooze { until }, done);
            }
        }
    }

    /// Records an as-needed dose as taken now.
    pub fn take_as_needed(&mut self, reminder_id: &str, name: &str) {
        if !self.armed_to_record(reminder_id) {
            return;
        }
        let now = self.now();
        let moment = Moment {
            reminder_id,
            scheduled_time: now,
            instance_id: None,
        };
        if self.send_moment(
            &moment,
            Answer::Take {
                at: now,
                units_consumed: None,
            },
            format!("{name} recorded as taken"),
        ) {
            self.recorded.insert(reminder_id.to_string(), now);
        }
    }

    fn armed_to_record(&mut self, reminder_id: &str) -> bool {
        if self.recently_recorded(reminder_id).is_none() {
            self.confirm_again = None;
            return true;
        }
        let now = self.now();
        confirmed(
            &mut self.confirm_again,
            &mut self.armed_at,
            reminder_id,
            now,
        )
    }

    pub fn stop_confirmed(&mut self, reminder_id: &str) -> bool {
        let now = self.now();
        confirmed(&mut self.confirm_stop, &mut self.armed_at, reminder_id, now)
    }

    pub fn go(&mut self, screen: Screen) {
        self.screen = screen;
        self.confirm_again = None;
        self.confirm_stop = None;
    }

    pub fn reminders_filter(&self) -> RemindersFilter {
        match self.reminders_tab {
            ReminderKind::Medication => self.reminders_med_filter,
            ReminderKind::Task => self.reminders_task_filter,
        }
    }

    pub fn set_reminders_tab(&mut self, tab: ReminderKind) {
        if self.reminders_tab != tab {
            self.reminders_tab = tab;
            self.editing = None;
            self.confirm_stop = None;
        }
    }

    pub fn set_reminders_filter(&mut self, filter: RemindersFilter) {
        if self.reminders_tab == ReminderKind::Task && filter == RemindersFilter::AsNeeded {
            return;
        }
        if self.reminders_tab == ReminderKind::Medication
            && filter == RemindersFilter::Appointments
        {
            return;
        }
        let slot = match self.reminders_tab {
            ReminderKind::Medication => &mut self.reminders_med_filter,
            ReminderKind::Task => &mut self.reminders_task_filter,
        };
        if *slot != filter {
            *slot = filter;
            self.editing = None;
            self.confirm_stop = None;
        }
    }

    pub fn recently_recorded(&self, reminder_id: &str) -> Option<i64> {
        let now = self.now();
        let here = self
            .recorded
            .get(reminder_id)
            .copied()
            .filter(|at| now - at < RECORD_AGAIN_MS);
        let stored = self
            .data
            .as_ref()
            .and_then(|data| last_record(data, reminder_id))
            .map(|(at, _)| at)
            .filter(|at| now - at < RECORD_AGAIN_MS);
        here.max(stored)
    }

    pub fn complete_backlog(&mut self, reminder_id: &str, name: &str, medication: bool) {
        if !self.armed_to_record(reminder_id) {
            return;
        }
        let now = self.now();
        let moment = Moment {
            reminder_id,
            scheduled_time: now,
            instance_id: None,
        };
        let done = if medication {
            format!("{name} recorded as taken")
        } else {
            format!("{name} recorded as done")
        };
        if self.send_moment(
            &moment,
            Answer::Take {
                at: now,
                units_consumed: None,
            },
            done,
        ) {
            self.recorded.insert(reminder_id.to_string(), now);
        }
    }

    pub fn toggle_timing(&mut self, reminder_id: &str) {
        if self.timing.reminder.as_deref() == Some(reminder_id) {
            self.timing = Timing::closed();
        } else {
            let f = form_for(TimingKind::Daily, self.now(), &self.zone);
            self.timing = Timing::starting(Some(reminder_id.to_string()), f);
        }
    }

    pub fn set_timing_kind(&mut self, kind: TimingKind) {
        if kind == TimingKind::None {
            return;
        }
        if kind == TimingKind::AsNeeded && !self.timing_is_medication() {
            return;
        }
        let f = form_for(kind, self.now(), &self.zone);
        self.timing = Timing::starting(self.timing.reminder.take(), f);
    }

    pub fn timing_is_medication(&self) -> bool {
        let id = self.timing.reminder.as_deref();
        self.data
            .as_ref()
            .zip(id)
            .and_then(|(data, id)| data.reminder(id))
            .is_some_and(|r| r.kind == ReminderKind::Medication)
    }

    pub fn move_to_timeline(&mut self) {
        let Some(id) = self.timing.reminder.clone() else {
            return;
        };
        if self.timing.kind == TimingKind::AsNeeded && !self.timing_is_medication() {
            self.say("Only a medication can be taken as needed", true);
            return;
        }
        let now = self.now();
        let schedule = match read_form(&self.timing.form(), now, &self.zone) {
            Ok(schedule) => schedule,
            Err(problem) => {
                self.say(problem.words(), true);
                return;
            }
        };
        let Some(data) = self.data.as_ref() else {
            self.say("Not signed in", true);
            return;
        };
        let Some(reminder) = data.reminder(&id) else {
            self.say("That reminder wasn't found", true);
            return;
        };
        let schedule = sanitize_schedule_for_kind(reminder.kind, schedule);
        let name = reminder.name.clone();
        let patch = ReminderPatch {
            schedule: Some(schedule),
            ..ReminderPatch::default()
        };
        match reminder_patch_events(data, &id, &patch, now) {
            Ok(events) => {
                let done = if self.timing.kind == TimingKind::AsNeeded {
                    format!("{name} is now taken as needed: Take now is on Today")
                } else {
                    format!("{name} moved to your timeline")
                };
                if self.execute_writes(vec![WriteAction::Events(events)], done) {
                    self.timing = Timing::closed();
                }
            }
            Err(refusal) => self.refuse(&refusal),
        }
    }

    pub fn undo_record(&mut self, reminder_id: &str, instance_id: &str, name: &str) {
        let Some(data) = self.data.as_ref() else {
            self.say("Not signed in", true);
            return;
        };
        match take_back_record_events(data, instance_id, self.now()) {
            Ok(writes) => {
                self.confirm_again = None;
                self.recorded.remove(reminder_id);
                let _ = self.execute_writes(writes, format!("{name} taken back"));
            }
            Err(refusal) => self.refuse(&refusal),
        }
    }

    pub fn undo_recent(&mut self, reminder_id: &str) {
        let now = self.now();
        let Some(data) = self.data.as_ref() else {
            self.say("Not signed in", true);
            return;
        };
        let Some((instance_id, _)) = just_recorded(data, reminder_id, now) else {
            self.say("Nothing to take back", true);
            return;
        };
        let name = data
            .reminder(reminder_id)
            .map(|r| r.name.clone())
            .unwrap_or_default();
        self.undo_record(reminder_id, &instance_id, &name);
    }

    pub fn answer_late(&mut self, rows: &[TimelineRow], take: bool) {
        let (Some(data), Some(user)) = (self.data.as_ref(), self.user_id()) else {
            self.say("Not signed in", true);
            return;
        };
        let now = self.now();
        let mut writes = Vec::with_capacity(rows.len());
        let mut moments = Vec::with_capacity(rows.len());
        for r in rows {
            let moment = Moment {
                reminder_id: &r.reminder_id,
                scheduled_time: r.scheduled_time,
                instance_id: r.instance_id.as_deref(),
            };
            let answer = if take {
                Answer::Take {
                    at: r.scheduled_time,
                    units_consumed: None,
                }
            } else {
                Answer::Skip
            };
            match answer_events(data, &user, &moment, answer, now, &self.zone) {
                Ok(w) => {
                    writes.push(w);
                    moments.push((r.reminder_id.clone(), r.scheduled_time));
                }
                Err(refusal) => {
                    self.refuse(&refusal);
                    return;
                }
            }
        }
        if writes.is_empty() {
            return;
        }
        let count = writes.len();
        let word = match (
            take,
            rows.iter().all(|r| r.kind == ReminderKind::Medication),
        ) {
            (false, _) => "skipped",
            (true, true) => "taken",
            (true, false) => "done",
        };
        let message = match rows {
            [one] => format!("{} {word}", one.name),
            _ => format!("{count} {word}"),
        };
        if self.execute_writes(writes, message.clone()) {
            self.bulk_undo = Some(BulkUndo { message, moments });
        }
    }

    pub fn undo_late(&mut self) {
        let Some(last) = self.bulk_undo.take() else {
            return;
        };
        let Some(data) = self.data.as_ref() else {
            return;
        };
        let now = self.now();
        let found: Vec<(String, i64, String)> = last
            .moments
            .iter()
            .filter_map(|(reminder, time)| {
                data.instances
                    .iter()
                    .find(|i| {
                        &i.reminder_id == reminder
                            && i.scheduled_time == *time
                            && i.status != InstanceStatus::Pending
                    })
                    .map(|i| (reminder.clone(), *time, i.id.clone()))
            })
            .collect();
        let mut writes = Vec::with_capacity(found.len());
        for (reminder_id, time, instance_id) in &found {
            let moment = Moment {
                reminder_id,
                scheduled_time: *time,
                instance_id: Some(instance_id),
            };
            if let Ok(w) = answer_events(data, "", &moment, Answer::Reopen, now, &self.zone) {
                writes.push(w);
            }
        }
        if writes.is_empty() {
            self.say("Nothing to take back yet", true);
            return;
        }
        let _ = self.execute_writes(writes, "Taken back".to_string());
    }

    pub fn answer_catch_up_all(&mut self, take: bool) {
        let Some(data) = self.data.as_ref() else {
            return;
        };
        let profile_id = self.resolved_active_profile_id();
        let rows: Vec<TimelineRow> = catch_up(data, &profile_id, self.now(), &self.zone)
            .into_iter()
            .flat_map(|d| d.rows)
            .collect();
        if !rows.is_empty() {
            self.answer_late(&rows, take);
        }
    }

    pub fn answer_catch_up_day(&mut self, day_start_ms: i64, take: bool) {
        let Some(data) = self.data.as_ref() else {
            return;
        };
        let profile_id = self.resolved_active_profile_id();
        let rows: Vec<TimelineRow> = catch_up(data, &profile_id, self.now(), &self.zone)
            .into_iter()
            .find(|d| d.day_start == day_start_ms)
            .map(|d| d.rows)
            .unwrap_or_default();
        if !rows.is_empty() {
            self.answer_late(&rows, take);
        }
    }

    pub fn answer_catch_up_row(&mut self, reminder_id: &str, scheduled_time_ms: i64, take: bool) {
        let Some(data) = self.data.as_ref() else {
            return;
        };
        let profile_id = self.resolved_active_profile_id();
        let row = catch_up(data, &profile_id, self.now(), &self.zone)
            .into_iter()
            .flat_map(|d| d.rows)
            .find(|r| r.reminder_id == reminder_id && r.scheduled_time == scheduled_time_ms);
        if let Some(row) = row {
            self.answer_late(&[row], take);
        }
    }

    pub fn proposal_apply(&mut self, notice_id: &str, reminder_id: &str) {
        let now = self.now();
        let Some(data) = self.data.as_ref() else {
            self.say("Not signed in", true);
            return;
        };
        let profile_id = self.resolved_active_profile_id();
        let views = proposals(data, &profile_id, now, &self.zone);
        let Some(offer) = views
            .iter()
            .find(|v| v.notice.id == notice_id)
            .and_then(|v| {
                v.offers
                    .iter()
                    .find(|o| o.proposal.reminder_id == reminder_id)
            })
        else {
            return;
        };
        let events: Result<Vec<DomainEvent>, Refusal> =
            apply_patch(data, notice_id, &offer.proposal, now).and_then(|patch| {
                let mut evs = reminder_patch_events(data, &offer.proposal.reminder_id, &patch, now)?;
                evs.extend(notice_resolve_events(
                    data,
                    notice_id,
                    NoticeResolution::Applied,
                    now,
                )?);
                Ok(evs)
            });
        let task_name = offer.task_name.clone();
        match events {
            Ok(evs) => {
                let _ = self.execute_writes(
                    vec![WriteAction::Events(evs)],
                    format!("{task_name} moved"),
                );
            }
            Err(refusal) => self.refuse(&refusal),
        }
    }

    pub fn proposal_new_task(&mut self, notice_id: &str) {
        let now = self.now();
        let Some(user) = self.user_id() else {
            self.say("Not signed in", true);
            return;
        };
        let Some(data) = self.data.as_ref() else {
            self.say("Not signed in", true);
            return;
        };
        let profile_id = self.resolved_active_profile_id();
        let views = proposals(data, &profile_id, now, &self.zone);
        let Some(view) = views.iter().find(|v| v.notice.id == notice_id) else {
            return;
        };
        let name = if view.notice.title.trim().is_empty() {
            "From a notice".to_string()
        } else {
            view.notice.title.trim().to_string()
        };
        let mut new = NewReminder::task(name, view.notice.sentence.clone(), view.new_task_at);
        new.profile_id = profile_id;
        let events: Result<Vec<DomainEvent>, Refusal> =
            reminder_create_events(&user, &new, now).and_then(|(_, mut evs)| {
                evs.extend(notice_resolve_events(
                    data,
                    notice_id,
                    NoticeResolution::NewTask,
                    now,
                )?);
                Ok(evs)
            });
        match events {
            Ok(evs) => {
                let _ = self.execute_writes(vec![WriteAction::Events(evs)], "Task added".into());
            }
            Err(refusal) => self.refuse(&refusal),
        }
    }

    pub fn proposal_dismiss(&mut self, notice_id: &str) {
        let now = self.now();
        let Some(data) = self.data.as_ref() else {
            self.say("Not signed in", true);
            return;
        };
        match notice_resolve_events(data, notice_id, NoticeResolution::Dismissed, now) {
            Ok(events) => {
                let _ = self.execute_writes(
                    vec![WriteAction::Events(events)],
                    "Notice dismissed".into(),
                );
            }
            Err(refusal) => self.refuse(&refusal),
        }
    }

    pub fn reminder_action(&mut self, reminder_id: &str, action: ReminderAction) {
        if action == ReminderAction::Stop && !self.stop_confirmed(reminder_id) {
            return;
        }
        self.confirm_stop = None;
        let now = self.now();
        let Some(data) = self.data.as_ref() else {
            self.say("Not signed in", true);
            return;
        };
        let Some(reminder) = data.reminder(reminder_id) else {
            self.say("That reminder wasn't found", true);
            return;
        };
        let name = reminder.name.clone();
        let events = reminder_action_patch(reminder, action, now, &self.zone)
            .and_then(|patch| reminder_patch_events(data, reminder_id, &patch, now));
        let done = match action {
            ReminderAction::Pause => format!("{name} paused"),
            ReminderAction::Resume => format!("{name} resumed"),
            ReminderAction::Stop => format!("{name} stopped"),
        };
        match events {
            Ok(evs) => {
                if self.execute_writes(vec![WriteAction::Events(evs)], done)
                    && action == ReminderAction::Stop
                    && self
                        .editing
                        .as_ref()
                        .is_some_and(|e| e.reminder_id == reminder_id)
                {
                    self.editing = None;
                }
            }
            Err(refusal) => self.refuse(&refusal),
        }
    }

    pub fn toggle_edit_reminder(&mut self, reminder_id: &str) {
        if self
            .editing
            .as_ref()
            .is_some_and(|e| e.reminder_id == reminder_id)
        {
            self.editing = None;
            return;
        }
        let now = self.now();
        let Some(reminder) = self
            .data
            .as_ref()
            .and_then(|d| d.reminder(reminder_id))
            .cloned()
        else {
            self.say("That reminder wasn't found", true);
            return;
        };
        let schedule = form_from_schedule(&reminder.schedule, now, &self.zone);
        let (timezone_fixed, timezone_zone_id) = match &reminder.timezone_policy {
            TimezonePolicy::FollowLocalClock => (false, String::new()),
            TimezonePolicy::FixedZone { zone_id } => (true, zone_id.clone()),
        };
        self.editing = Some(EditingReminder {
            reminder_id: reminder.id,
            profile_id: reminder.profile_id,
            kind: reminder.kind,
            name: reminder.name,
            dosage: reminder.dosage.unwrap_or_default(),
            instructions: reminder.instructions.unwrap_or_default(),
            schedule,
            timezone_fixed,
            timezone_zone_id,
            tags: reminder.tags,
        });
    }

    pub fn set_edit_appointment(&mut self, enabled: bool) {
        if let Some(edit) = self.editing.as_mut()
            && edit.kind == ReminderKind::Task
        {
            edit.tags = with_appointment_tag(&edit.tags, enabled);
        }
    }

    pub fn set_add_timezone_policy(&mut self, fixed: bool, zone_id: Option<String>) {
        self.adding.timezone_fixed = fixed;
        if let Some(z) = zone_id {
            self.adding.timezone_zone_id = z;
        } else if fixed && self.adding.timezone_zone_id.trim().is_empty() {
            self.adding.timezone_zone_id = self.zone.iana_name().unwrap_or("UTC").to_string();
        }
    }

    pub fn set_edit_timezone_policy(&mut self, fixed: bool, zone_id: Option<String>) {
        let default_zone = self.zone.iana_name().unwrap_or("UTC").to_string();
        if let Some(edit) = self.editing.as_mut() {
            edit.timezone_fixed = fixed;
            if let Some(z) = zone_id {
                edit.timezone_zone_id = z;
            } else if fixed && edit.timezone_zone_id.trim().is_empty() {
                edit.timezone_zone_id = default_zone;
            }
        }
    }

    pub fn set_edit_schedule_kind(&mut self, kind: TimingKind) {
        let now = self.now();
        let zone = self.zone.clone();
        let Some(edit) = self.editing.as_mut() else {
            return;
        };
        if kind == TimingKind::AsNeeded && edit.kind != ReminderKind::Medication {
            return;
        }
        edit.schedule = form_for(kind, now, &zone);
    }

    pub fn can_save_edit(&self) -> bool {
        let Some(edit) = self.editing.as_ref() else {
            return false;
        };
        if edit.name.trim().is_empty() {
            return false;
        }
        if edit.schedule.kind == TimingKind::AsNeeded && edit.kind != ReminderKind::Medication {
            return false;
        }
        if edit.resolved_timezone_policy().is_none() {
            return false;
        }
        read_form(&edit.schedule, self.now(), &self.zone).is_ok()
    }

    pub fn save_edit_reminder(&mut self) {
        let Some(edit) = self.editing.clone() else {
            return;
        };
        let trimmed_name = edit.name.trim().to_string();
        if trimmed_name.is_empty() {
            self.say("Give it a name", true);
            return;
        }
        if edit.schedule.kind == TimingKind::AsNeeded && edit.kind != ReminderKind::Medication {
            self.say("Only a medication can be taken as needed", true);
            return;
        }
        let now = self.now();
        let schedule = match read_form(&edit.schedule, now, &self.zone) {
            Ok(schedule) => schedule,
            Err(problem) => {
                self.say(problem.words(), true);
                return;
            }
        };
        let Some(data) = self.data.as_ref() else {
            self.say("Not signed in", true);
            return;
        };
        let Some(current) = data.reminder(&edit.reminder_id) else {
            self.say("That reminder wasn't found", true);
            self.editing = None;
            return;
        };

        let opt = |s: &str| {
            let t = s.trim();
            (!t.is_empty()).then(|| t.to_string())
        };
        let new_dosage = if edit.kind == ReminderKind::Medication {
            opt(&edit.dosage)
        } else {
            None
        };
        let new_instructions = opt(&edit.instructions);

        let patch_field = |new_val: Option<String>, old_val: &Option<String>| {
            if &new_val == old_val {
                PatchField::Unchanged
            } else {
                match new_val {
                    Some(v) => PatchField::Set(v),
                    None => PatchField::Clear,
                }
            }
        };

        let Some(new_tz_policy) = edit.resolved_timezone_policy() else {
            self.say("Enter a valid IANA timezone, like America/New_York", true);
            return;
        };
        let schedule = sanitize_schedule_for_kind(current.kind, schedule);
        let new_tags = if edit.kind == ReminderKind::Medication {
            with_appointment_tag(&edit.tags, false)
        } else {
            edit.tags.clone()
        };
        let patch = ReminderPatch {
            name: (trimmed_name != current.name).then(|| trimmed_name.clone()),
            dosage: if edit.kind == ReminderKind::Medication {
                patch_field(new_dosage, &current.dosage)
            } else {
                PatchField::Unchanged
            },
            instructions: patch_field(new_instructions, &current.instructions),
            schedule: (schedule != current.schedule).then_some(schedule),
            timezone_policy: (new_tz_policy != current.timezone_policy).then_some(new_tz_policy),
            tags: (new_tags != current.tags).then_some(new_tags),
            ..ReminderPatch::default()
        };

        match reminder_patch_events(data, &edit.reminder_id, &patch, now) {
            Ok(events) => {
                if self.execute_writes(
                    vec![WriteAction::Events(events)],
                    format!("{trimmed_name} saved"),
                ) {
                    self.editing = None;
                }
            }
            Err(refusal) => self.refuse(&refusal),
        }
    }

    fn send_moment(&mut self, moment: &Moment, answer: Answer, done: String) -> bool {
        let (Some(data), Some(user)) = (self.data.as_ref(), self.user_id()) else {
            self.say("Not signed in", true);
            return false;
        };
        match answer_events(data, &user, moment, answer, self.now(), &self.zone) {
            Ok(write) => self.execute_writes(vec![write], done),
            Err(refusal) => {
                self.say(refused(&refusal), true);
                false
            }
        }
    }

    pub fn read_phrase(&mut self) {
        if self.adding.phrase.trim().is_empty() {
            if self.adding.reading.take().is_some() {
                self.adding.name.clear();
                self.adding.dosage.clear();
                self.adding.instructions.clear();
                self.adding.pills_per_dose.clear();
                self.adding.refill_reminder_days.clear();
                self.adding.rxcui.clear();
                self.adding.schedule = form_for(TimingKind::Daily, self.now(), &self.zone);
            }
            return;
        }
        let now = self.now();
        let reading = read_phrase(&self.adding.phrase, now);
        self.adding.selected_template_id = None;
        self.adding.kind = reading.draft.kind;
        self.adding.name = reading.draft.name.clone();
        self.adding.dosage = reading.draft.dosage.clone().unwrap_or_default();
        self.adding.instructions = reading.draft.instructions.clone().unwrap_or_default();
        self.adding.pills_per_dose = reading
            .draft
            .pills_per_dose
            .map(words::units)
            .unwrap_or_default();
        self.adding.refill_reminder_days = reading
            .draft
            .refill_reminder_days
            .map(|d| d.to_string())
            .unwrap_or_default();
        self.adding.rxcui = reading.draft.rxcui.clone().unwrap_or_default();
        if reading.draft.kind == ReminderKind::Medication {
            self.adding.tags = with_appointment_tag(&self.adding.tags, false);
        }
        self.adding.schedule = form_from_schedule(&reading.draft.schedule, now, &self.zone);
        self.adding.reading = Some(reading);
    }

    pub fn draft(&self) -> Option<ReminderDraft> {
        let now = self.now();
        if self.adding.schedule.kind == TimingKind::AsNeeded
            && self.adding.kind != ReminderKind::Medication
        {
            return None;
        }
        let pills_per_dose = self.adding.parsed_pills_per_dose().ok()?;
        let refill_reminder_days = self.adding.parsed_refill_reminder_days().ok()?;
        let schedule = sanitize_schedule_for_kind(
            self.adding.kind,
            read_form(&self.adding.schedule, now, &self.zone).ok()?,
        );
        let text = |s: &str| Some(s.to_string()).filter(|t| !t.trim().is_empty());
        let dosage = if self.adding.kind == ReminderKind::Medication {
            text(&self.adding.dosage)
        } else {
            None
        };
        let rxcui = if self.adding.kind == ReminderKind::Medication {
            text(&self.adding.rxcui)
        } else {
            None
        };
        let instructions = text(&self.adding.instructions);
        if let Some(reading) = self.adding.reading.as_ref() {
            let mut draft = with_kind(&reading.draft, self.adding.kind);
            if self.adding.name != draft.name {
                draft = with_name(&draft, &self.adding.name);
            }
            draft.dosage = dosage;
            draft.instructions = instructions;
            draft.schedule = schedule;
            draft.pills_per_dose = pills_per_dose;
            draft.refill_reminder_days = refill_reminder_days;
            draft.rxcui = rxcui;
            return Some(draft);
        }
        Some(ReminderDraft {
            kind: self.adding.kind,
            name: self.adding.name.clone(),
            schedule,
            priority: Priority::Normal,
            dosage,
            instructions,
            pills_remaining: None,
            pills_per_dose,
            refill_reminder_days,
            rxcui,
            unparsed_tokens: Vec::new(),
        })
    }

    pub fn set_kind(&mut self, kind: ReminderKind) {
        self.adding.kind = kind;
        if kind == ReminderKind::Task {
            self.adding.dosage.clear();
            self.adding.pills_per_dose.clear();
            self.adding.refill_reminder_days.clear();
            self.adding.rxcui.clear();
            self.adding.schedule.cycle_dose_units.clear();
            for phase in &mut self.adding.schedule.phases {
                phase.dose_units.clear();
            }
            if self.adding.schedule.kind == TimingKind::AsNeeded {
                self.adding.schedule = form_for(TimingKind::None, self.now(), &self.zone);
            }
        } else {
            // ADR 0001: medications are never appointments.
            self.adding.tags = with_appointment_tag(&self.adding.tags, false);
        }
        if let Some(reading) = self.adding.reading.as_mut() {
            reading.draft = with_kind(&reading.draft, kind);
        }
    }

    pub fn set_add_appointment(&mut self, enabled: bool) {
        if enabled {
            let switch_to_once = self.adding.schedule.kind == TimingKind::Daily
                && self.adding.name.trim().is_empty()
                && self.adding.selected_template_id.is_none();
            if self.adding.kind != ReminderKind::Task {
                self.set_kind(ReminderKind::Task);
            }
            self.adding.tags = with_appointment_tag(&self.adding.tags, true);
            if switch_to_once {
                self.adding.schedule = form_for(TimingKind::Once, self.now(), &self.zone);
            }
        } else {
            self.adding.tags = with_appointment_tag(&self.adding.tags, false);
        }
    }

    pub fn set_add_tags_text(&mut self, raw: &str) {
        let mut parsed = parse_tags_text(raw);
        if self.adding.kind == ReminderKind::Medication {
            parsed = with_appointment_tag(&parsed, false);
        }
        self.adding.tags = parsed;
    }

    pub fn apply_template(&mut self, template_id: &str) {
        let Some(template) = self
            .data
            .as_ref()
            .and_then(|d| d.template(template_id))
            .cloned()
        else {
            self.say("That template wasn't found", true);
            return;
        };
        let draft = template_to_draft(&template);
        let now = self.now();
        self.adding.selected_template_id = Some(template.id.clone());
        self.adding.phrase.clear();
        self.adding.reading = None;
        self.adding.kind = draft.kind;
        self.adding.name = draft.name;
        self.adding.dosage = draft.dosage.unwrap_or_default();
        self.adding.instructions = draft.instructions.unwrap_or_default();
        self.adding.schedule = form_from_schedule(&draft.schedule, now, &self.zone);
        match draft.timezone_policy {
            TimezonePolicy::FollowLocalClock => {
                self.adding.timezone_fixed = false;
                self.adding.timezone_zone_id.clear();
            }
            TimezonePolicy::FixedZone { zone_id } => {
                self.adding.timezone_fixed = true;
                self.adding.timezone_zone_id = zone_id;
            }
        }
        self.adding.tags = if draft.kind == ReminderKind::Medication {
            with_appointment_tag(&draft.tags, false)
        } else {
            draft.tags
        };
        self.adding.pills_per_dose = draft
            .pills_per_dose
            .map(words::units)
            .unwrap_or_default();
        self.adding.refill_reminder_days = draft
            .refill_reminder_days
            .map(|d| d.to_string())
            .unwrap_or_default();
        self.adding.rxcui = draft.rxcui.unwrap_or_default();
        self.say(format!("Filled from {}", template.name), false);
    }

    pub fn save_reminder_as_template(&mut self, reminder_id: &str) {
        let Some(data) = self.data.as_ref() else {
            self.say("Not signed in", true);
            return;
        };
        let Some(reminder_name) = data
            .reminder(reminder_id.trim())
            .map(|r| r.name.clone())
        else {
            self.say("That reminder wasn't found", true);
            return;
        };
        match template_from_reminder_action(data, reminder_id, self.now()) {
            Ok((_, action)) => {
                let _ = self.execute_writes(
                    vec![action],
                    format!("Saved \"{reminder_name}\" as template"),
                );
            }
            Err(refusal) => self.refuse(&refusal),
        }
    }

    pub fn save_add_as_template(&mut self, template_id: Option<String>) {
        if !self.can_save() {
            if self.adding.resolved_timezone_policy().is_none() {
                self.say("Enter a valid IANA timezone, like America/New_York", true);
            } else if let Err(msg) = self.adding.parsed_pills_per_dose() {
                self.say(msg, true);
            } else if let Err(msg) = self.adding.parsed_refill_reminder_days() {
                self.say(msg, true);
            }
            return;
        }
        let (Some(draft), Some(user), Some(data), Some(tz_policy)) = (
            self.draft(),
            self.user_id(),
            self.data.as_ref(),
            self.adding.resolved_timezone_policy(),
        ) else {
            self.say("Not signed in", true);
            return;
        };
        let tags = if draft.kind == ReminderKind::Medication {
            with_appointment_tag(&self.adding.tags, false)
        } else {
            self.adding.tags.clone()
        };
        let name = draft.name.trim().to_string();
        let input = UpsertTemplateInput {
            template_id,
            name: name.clone(),
            kind: draft.kind,
            dosage: draft.dosage,
            instructions: draft.instructions,
            schedule: draft.schedule,
            timezone_policy: tz_policy,
            tags,
            pills_per_dose: draft.pills_per_dose,
            refill_reminder_days: draft.refill_reminder_days,
            rxcui: draft.rxcui,
        };
        match upsert_template_action(data, &user, &input, self.now()) {
            Ok((id, action)) => {
                if self.execute_writes(vec![action], format!("Saved \"{name}\" as template")) {
                    self.adding.selected_template_id = Some(id);
                }
            }
            Err(refusal) => self.refuse(&refusal),
        }
    }

    pub fn delete_template(&mut self, template_id: &str) {
        let Some(data) = self.data.as_ref() else {
            self.say("Not signed in", true);
            return;
        };
        let trimmed = template_id.trim();
        let Some(name) = data.template(trimmed).map(|t| t.name.clone()) else {
            self.say("That template wasn't found", true);
            return;
        };
        match delete_template_action(data, trimmed, self.now()) {
            Ok(action) => {
                if self.execute_writes(vec![action], format!("Template \"{name}\" deleted"))
                    && self.adding.selected_template_id.as_deref() == Some(trimmed)
                {
                    self.adding.selected_template_id = None;
                }
            }
            Err(refusal) => self.refuse(&refusal),
        }
    }

    pub fn set_add_schedule_kind(&mut self, kind: TimingKind) {
        if kind == TimingKind::AsNeeded && self.adding.kind != ReminderKind::Medication {
            return;
        }
        self.adding.schedule = form_for(kind, self.now(), &self.zone);
    }

    pub fn can_save(&self) -> bool {
        self.adding.resolved_timezone_policy().is_some()
            && self.adding.parsed_pills_per_dose().is_ok()
            && self.adding.parsed_refill_reminder_days().is_ok()
            && self.draft().is_some_and(|d| is_savable_draft(&d))
    }

    pub fn save_new(&mut self) {
        if !self.can_save() {
            if self.adding.resolved_timezone_policy().is_none() {
                self.say("Enter a valid IANA timezone, like America/New_York", true);
            } else if let Err(msg) = self.adding.parsed_pills_per_dose() {
                self.say(msg, true);
            } else if let Err(msg) = self.adding.parsed_refill_reminder_days() {
                self.say(msg, true);
            }
            return;
        }
        let (Some(draft), Some(user), Some(data), Some(tz_policy)) = (
            self.draft(),
            self.user_id(),
            self.data.as_ref(),
            self.adding.resolved_timezone_policy(),
        ) else {
            self.say("Not signed in", true);
            return;
        };
        let mut new = NewReminder::from_draft(&draft);
        new.profile_id = data.resolve_active_profile_id(&self.adding.profile_id);
        new.timezone_policy = tz_policy;
        new.tags = if new.kind == ReminderKind::Medication {
            with_appointment_tag(&self.adding.tags, false)
        } else {
            self.adding.tags.clone()
        };
        let done = match new.kind {
            ReminderKind::Medication => format!("{} added", new.name),
            ReminderKind::Task if has_appointment_tag(&new.tags) => {
                "Appointment added".to_string()
            }
            ReminderKind::Task => "Task added".to_string(),
        };
        match reminder_create_events(&user, &new, self.now()) {
            Ok((_, events)) => {
                if self.execute_writes(vec![WriteAction::Events(events)], done) {
                    let active_profile = self.resolved_active_profile_id();
                    self.adding = Adding::new_at(self.now(), &self.zone);
                    self.adding.profile_id = active_profile;
                    self.screen = Screen::Today;
                }
            }
            Err(refusal) => self.refuse(&refusal),
        }
    }

    pub fn refuse(&mut self, refusal: &Refusal) {
        self.say(refused(refusal), true);
    }

    pub fn user_id(&self) -> Option<String> {
        self.backend.as_ref().and_then(|b| b.user_id())
    }

    pub fn snooze_until(&self) -> i64 {
        snooze_until(self.now(), snooze_minutes_or_default(None))
    }

    // --- Spacing Rules (ADR 0024) ---

    pub fn toggle_spacing_rules_panel(&mut self, open: Option<bool>) {
        let next = open.unwrap_or(!self.spacing_rules_panel_open);
        self.spacing_rules_panel_open = next;
        self.spacing_rule_draft.error = None;
        if !next {
            self.spacing_rule_draft = SpacingRuleDraft::new();
        }
    }

    pub fn edit_spacing_rule(&mut self, rule_id: &str) {
        let trimmed = rule_id.trim();
        if trimmed.is_empty() {
            self.spacing_rule_draft = SpacingRuleDraft::new();
            return;
        }
        let Some(rule) = self
            .data
            .as_ref()
            .and_then(|d| d.spacing_rule(trimmed))
            .cloned()
        else {
            self.say("That spacing rule wasn't found", true);
            return;
        };
        self.spacing_rule_draft = SpacingRuleDraft {
            rule_id: Some(rule.id),
            reminder_a_id: rule.reminder_a_id,
            reminder_b_id: rule.reminder_b_id,
            min_gap_minutes: rule.min_gap_minutes.to_string(),
            label: rule.label.unwrap_or_default(),
            active: rule.active,
            error: None,
        };
    }

    pub fn reset_spacing_rule_draft(&mut self) {
        self.spacing_rule_draft = SpacingRuleDraft::new();
    }

    pub fn save_spacing_rule(&mut self) {
        let (Some(data), Some(user)) = (self.data.as_ref(), self.user_id()) else {
            self.say("Not signed in", true);
            return;
        };
        let Some(min_gap_minutes) = self.spacing_rule_draft.parsed_gap_minutes() else {
            let msg = "Enter a positive gap in minutes (e.g. 240)".to_string();
            self.spacing_rule_draft.error = Some(msg.clone());
            self.say(msg, true);
            return;
        };
        let profile_id = self.resolved_active_profile_id();
        let draft = self.spacing_rule_draft.clone();
        let is_edit = draft.rule_id.is_some();
        let input = UpsertSpacingRuleInput {
            rule_id: draft.rule_id,
            profile_id,
            reminder_a_id: draft.reminder_a_id,
            reminder_b_id: draft.reminder_b_id,
            min_gap_minutes,
            label: (!draft.label.trim().is_empty()).then(|| draft.label.trim().to_string()),
            active: draft.active,
        };
        let now = self.now();
        match upsert_spacing_rule_events(data, &user, &input, now) {
            Ok((_, events)) => {
                let done = if is_edit {
                    "Spacing rule saved".to_string()
                } else {
                    "Spacing rule added".to_string()
                };
                if self.execute_writes(vec![WriteAction::Events(events)], done) {
                    self.spacing_rule_draft = SpacingRuleDraft::new();
                }
            }
            Err(refusal) => {
                let msg = refused(&refusal);
                self.spacing_rule_draft.error = Some(msg.clone());
                self.say(msg, true);
            }
        }
    }

    pub fn toggle_spacing_rule_active(&mut self, rule_id: &str) {
        let (Some(data), Some(user)) = (self.data.as_ref(), self.user_id()) else {
            self.say("Not signed in", true);
            return;
        };
        let Some(rule) = data.spacing_rule(rule_id.trim()).cloned() else {
            self.say("That spacing rule wasn't found", true);
            return;
        };
        let next_active = !rule.active;
        let input = UpsertSpacingRuleInput {
            rule_id: Some(rule.id),
            profile_id: rule.profile_id,
            reminder_a_id: rule.reminder_a_id,
            reminder_b_id: rule.reminder_b_id,
            min_gap_minutes: rule.min_gap_minutes,
            label: rule.label,
            active: next_active,
        };
        let now = self.now();
        match upsert_spacing_rule_events(data, &user, &input, now) {
            Ok((_, events)) => {
                let msg = if next_active {
                    "Spacing rule enabled".to_string()
                } else {
                    "Spacing rule paused".to_string()
                };
                let _ = self.execute_writes(vec![WriteAction::Events(events)], msg);
            }
            Err(refusal) => self.refuse(&refusal),
        }
    }

    pub fn delete_spacing_rule(&mut self, rule_id: &str) {
        let Some(data) = self.data.as_ref() else {
            self.say("Not signed in", true);
            return;
        };
        let now = self.now();
        match delete_spacing_rule_events(data, rule_id, now) {
            Ok(events) => {
                if self.execute_writes(
                    vec![WriteAction::Events(events)],
                    "Spacing rule deleted".to_string(),
                ) && self.spacing_rule_draft.rule_id.as_deref() == Some(rule_id.trim())
                {
                    self.spacing_rule_draft = SpacingRuleDraft::new();
                }
            }
            Err(refusal) => self.refuse(&refusal),
        }
    }

    // --- Anchored Plans & Human-Approved Proposals (ADR 0024) ---

    pub fn toggle_plans_panel(&mut self, open: Option<bool>) {
        let next = open.unwrap_or(!self.plans_panel_open);
        self.plans_panel_open = next;
        self.plan_draft.error = None;
        if !next
            || (self.plan_draft.plan_id.is_none() && self.plan_draft.anchor_date.is_empty())
        {
            self.plan_draft = PlanDraft::new_at(self.now(), &self.zone);
        }
    }

    pub fn reset_plan_draft(&mut self) {
        self.plan_draft = PlanDraft::new_at(self.now(), &self.zone);
    }

    pub fn edit_plan(&mut self, plan_id: &str) {
        let trimmed = plan_id.trim();
        if trimmed.is_empty() {
            self.reset_plan_draft();
            return;
        }
        let Some(plan) = self.data.as_ref().and_then(|d| d.plan(trimmed)).cloned() else {
            self.say("That plan wasn't found", true);
            return;
        };
        let anchor_date = plan.anchor_date.clone().unwrap_or_else(|| {
            let d = local_date(plan.anchor_at, &self.zone);
            format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day())
        });
        let anchor_time = Timestamp::from_millisecond(plan.anchor_at)
            .map(|t| {
                let tm = t.to_zoned(self.zone.clone()).time();
                format!("{:02}:{:02}", tm.hour(), tm.minute())
            })
            .unwrap_or_else(|_| "09:00".to_string());
        let steps: Vec<PlanStepDraft> = if plan.steps.is_empty() {
            vec![PlanStepDraft::new_default(0)]
        } else {
            plan.steps
                .iter()
                .map(|s| {
                    let (offset_mode, offset_days, time, offset_minutes) = match &s.offset {
                        PlanStepOffset::CivilDayTime { offset_days, time } => (
                            PlanOffsetMode::CivilDayTime,
                            offset_days.to_string(),
                            time.clone(),
                            "-60".to_string(),
                        ),
                        PlanStepOffset::MinutesFromAnchor { offset_minutes } => (
                            PlanOffsetMode::MinutesFromAnchor,
                            "-1".to_string(),
                            "18:00".to_string(),
                            offset_minutes.to_string(),
                        ),
                    };
                    PlanStepDraft {
                        id: s.id.clone(),
                        reminder_id: s.reminder_id.clone(),
                        offset_mode,
                        offset_days,
                        time,
                        offset_minutes,
                        action: s.action,
                        label: s.label.clone().unwrap_or_default(),
                    }
                })
                .collect()
        };
        self.plan_draft = PlanDraft {
            plan_id: Some(plan.id),
            name: plan.name,
            anchor_date,
            anchor_time,
            steps,
            error: None,
        };
    }

    pub fn add_plan_step(&mut self) {
        let idx = self.plan_draft.steps.len();
        self.plan_draft.steps.push(PlanStepDraft::new_default(idx));
        self.plan_draft.error = None;
    }

    pub fn remove_plan_step(&mut self, index: usize) {
        if self.plan_draft.steps.len() > 1 && index < self.plan_draft.steps.len() {
            self.plan_draft.steps.remove(index);
            self.plan_draft.error = None;
        }
    }

    fn parse_plan_anchor(
        &self,
        date_raw: &str,
        time_raw: &str,
    ) -> Result<(i64, String), String> {
        let trimmed_date = date_raw.trim();
        let date = parse_civil_date(trimmed_date)
            .or_else(|| read_date(trimmed_date, self.now(), &self.zone))
            .ok_or_else(|| "Anchor date must be YYYY-MM-DD".to_string())?;
        let hh_mm = read_clock(time_raw)
            .ok_or_else(|| "Anchor time must be HH:MM (e.g. 09:00)".to_string())?;
        let (h_str, m_str) = hh_mm
            .split_once(':')
            .ok_or_else(|| "Anchor time must be HH:MM (e.g. 09:00)".to_string())?;
        let h: i8 = h_str
            .parse()
            .map_err(|_| "Anchor time must be HH:MM (e.g. 09:00)".to_string())?;
        let m: i8 = m_str
            .parse()
            .map_err(|_| "Anchor time must be HH:MM (e.g. 09:00)".to_string())?;
        let anchor_at = instant_at(date, h, m, 0, 0, &self.zone);
        let formatted_date = format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day());
        Ok((anchor_at, formatted_date))
    }

    pub fn save_plan(&mut self) {
        let (Some(data), Some(user)) = (self.data.as_ref(), self.user_id()) else {
            self.say("Not signed in", true);
            return;
        };
        let draft = self.plan_draft.clone();
        if draft.name.trim().is_empty() {
            let msg = "Give the plan a name".to_string();
            self.plan_draft.error = Some(msg.clone());
            self.say(msg, true);
            return;
        }
        let (anchor_at, anchor_date) = match self.parse_plan_anchor(&draft.anchor_date, &draft.anchor_time) {
            Ok(pair) => pair,
            Err(msg) => {
                self.plan_draft.error = Some(msg.clone());
                self.say(msg, true);
                return;
            }
        };
        let mut steps = Vec::with_capacity(draft.steps.len());
        for (idx, step_draft) in draft.steps.iter().enumerate() {
            match step_draft.to_step(idx) {
                Ok(step) => steps.push(step),
                Err(msg) => {
                    self.plan_draft.error = Some(msg.clone());
                    self.say(msg, true);
                    return;
                }
            }
        }
        let profile_id = self.resolved_active_profile_id();
        let is_edit = draft.plan_id.is_some();
        let input = UpsertPlanInput {
            plan_id: draft.plan_id.clone(),
            profile_id,
            name: draft.name.trim().to_string(),
            anchor_at,
            anchor_date: Some(anchor_date),
            steps,
            active: true,
        };
        let now = self.now();
        match upsert_plan_events(data, &user, &input, now) {
            Ok((saved_id, events)) => {
                let done = if is_edit {
                    "Plan saved — review proposals to apply changes".to_string()
                } else {
                    "Plan created — review proposals to apply changes".to_string()
                };
                if self.execute_writes(vec![WriteAction::Events(events)], done) {
                    self.dismissed_plan_proposals
                        .retain(|(pid, _, _)| pid != &saved_id);
                    self.plan_draft = PlanDraft::new_at(self.now(), &self.zone);
                }
            }
            Err(refusal) => {
                let msg = refused(&refusal);
                self.plan_draft.error = Some(msg.clone());
                self.say(msg, true);
            }
        }
    }

    pub fn shift_plan_anchor(
        &mut self,
        plan_id: &str,
        anchor_date: Option<String>,
        anchor_time: Option<String>,
        anchor_at_ms: Option<i64>,
    ) {
        let Some(data) = self.data.as_ref() else {
            self.say("Not signed in", true);
            return;
        };
        let Some(plan) = data.plan(plan_id.trim()).cloned() else {
            self.say("That plan wasn't found", true);
            return;
        };
        let (new_anchor_at, new_anchor_date) = if let Some(ms) = anchor_at_ms {
            let d = local_date(ms, &self.zone);
            let formatted = format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day());
            (ms, Some(anchor_date.unwrap_or(formatted)))
        } else {
            let date_str = anchor_date.unwrap_or_else(|| {
                plan.anchor_date.clone().unwrap_or_else(|| {
                    let d = local_date(plan.anchor_at, &self.zone);
                    format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day())
                })
            });
            let time_str = anchor_time.unwrap_or_else(|| {
                Timestamp::from_millisecond(plan.anchor_at)
                    .map(|t| {
                        let tm = t.to_zoned(self.zone.clone()).time();
                        format!("{:02}:{:02}", tm.hour(), tm.minute())
                    })
                    .unwrap_or_else(|_| "09:00".to_string())
            });
            match self.parse_plan_anchor(&date_str, &time_str) {
                Ok((at, d)) => (at, Some(d)),
                Err(msg) => {
                    self.plan_draft.error = Some(msg.clone());
                    self.say(msg, true);
                    return;
                }
            }
        };
        let now = self.now();
        match shift_plan_anchor_events(data, &plan.id, new_anchor_at, new_anchor_date, now) {
            Ok(events) => {
                if self.execute_writes(
                    vec![WriteAction::Events(events)],
                    format!(
                        "{} anchor shifted — review proposals to apply",
                        plan.name
                    ),
                ) {
                    self.dismissed_plan_proposals
                        .retain(|(pid, _, _)| pid != &plan.id);
                    self.plan_draft.error = None;
                }
            }
            Err(refusal) => self.refuse(&refusal),
        }
    }

    pub fn delete_plan(&mut self, plan_id: &str) {
        let Some(data) = self.data.as_ref() else {
            self.say("Not signed in", true);
            return;
        };
        let trimmed = plan_id.trim();
        let now = self.now();
        match delete_plan_events(data, trimmed, now) {
            Ok(events) => {
                if self.execute_writes(vec![WriteAction::Events(events)], "Plan deleted".to_string()) {
                    self.dismissed_plan_proposals
                        .retain(|(pid, _, _)| pid != trimmed);
                    if self.plan_draft.plan_id.as_deref() == Some(trimmed) {
                        self.plan_draft = PlanDraft::new_at(self.now(), &self.zone);
                    }
                }
            }
            Err(refusal) => self.refuse(&refusal),
        }
    }

    pub fn is_plan_proposal_dismissed(
        &self,
        plan_id: &str,
        plan_updated_at: i64,
        step_id: &str,
    ) -> bool {
        self.dismissed_plan_proposals.contains(&(
            plan_id.to_string(),
            plan_updated_at,
            step_id.to_string(),
        ))
    }

    pub fn approve_plan_proposal(&mut self, plan_id: &str, step_id: Option<&str>) {
        let Some(data) = self.data.as_ref() else {
            self.say("Not signed in", true);
            return;
        };
        let Some(plan) = data.plan(plan_id.trim()).cloned() else {
            self.say("That plan wasn't found", true);
            return;
        };
        let now = self.now();
        let all = plan_proposals_for_plan(data, &plan, now, &self.zone);
        let selected: Vec<PlanProposal> = all
            .into_iter()
            .filter(|p| p.applies())
            .filter(|p| {
                !self.is_plan_proposal_dismissed(&plan.id, plan.updated_at, &p.step_id)
            })
            .filter(|p| step_id.is_none_or(|sid| p.step_id == sid.trim()))
            .collect();
        if selected.is_empty() {
            self.say("No applicable plan changes to apply", true);
            return;
        }
        let count = selected.len();
        match apply_plan_proposals_action(selected, now) {
            Ok(action) => {
                let done = if count == 1 {
                    format!("{} proposal applied", plan.name)
                } else {
                    format!("{} ({count} changes applied)", plan.name)
                };
                let _ = self.execute_writes(vec![action], done);
            }
            Err(refusal) => self.refuse(&refusal),
        }
    }

    pub fn dismiss_plan_proposal(&mut self, plan_id: &str, step_id: Option<&str>) {
        let Some(data) = self.data.as_ref() else {
            self.say("Not signed in", true);
            return;
        };
        let Some(plan) = data.plan(plan_id.trim()).cloned() else {
            self.say("That plan wasn't found", true);
            return;
        };
        match step_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(sid) => {
                self.dismissed_plan_proposals
                    .insert((plan.id, plan.updated_at, sid.to_string()));
            }
            None => {
                for step in &plan.steps {
                    self.dismissed_plan_proposals
                        .insert((plan.id.clone(), plan.updated_at, step.id.clone()));
                }
            }
        }
        self.say("Plan proposal dismissed", false);
    }
}

fn sanitize_schedule_for_kind(kind: ReminderKind, schedule: ScheduleTimes) -> ScheduleTimes {
    if kind == ReminderKind::Medication {
        return schedule;
    }
    match schedule {
        ScheduleTimes::Cycle {
            anchor_date,
            active_days,
            off_days,
            times,
            dose_units: _,
        } => ScheduleTimes::Cycle {
            anchor_date,
            active_days,
            off_days,
            times,
            dose_units: None,
        },
        ScheduleTimes::Phased {
            anchor_date,
            phases,
        } => ScheduleTimes::Phased {
            anchor_date,
            phases: phases
                .into_iter()
                .map(|mut p| {
                    p.dose_units = None;
                    p
                })
                .collect(),
        },
        other => other,
    }
}

fn refused(refusal: &Refusal) -> String {
    match refusal {
        Refusal::NotAllowed => "That can't be done from here".into(),
        Refusal::NothingToReopen => "Nothing to take back".into(),
        Refusal::NotFound => "That wasn't found".into(),
        Refusal::Rejected(why) => format!("Couldn't save that: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::SceneBackend;
    use taskrx_core::domain::Priority;
    use taskrx_core::events::{LegacyInstance, LegacyReminder, LegacySnapshot, generate_recovery_key};

    fn ui() -> UiState {
        let mut ui = UiState::new();
        ui.zone = TimeZone::get("America/New_York").unwrap();
        ui
    }

    const NOW: i64 = 1_795_548_600_000;

    fn ui_with(kind: ReminderKind, schedule: ScheduleTimes, ago: Option<i64>) -> UiState {
        let mut ui = ui();
        ui.fixed_now = Some(NOW);
        let instances = ago
            .map(|ago| {
                let at = NOW - ago;
                LegacyInstance {
                    id: "i1".into(),
                    reminder_id: "r1".into(),
                    user_id: "u".into(),
                    reminder_kind: kind,
                    scheduled_time: at,
                    status: InstanceStatus::Completed,
                    completed_at: Some(at),
                    snoozed_until: None,
                    snooze_count: 0,
                    notes: None,
                    units_consumed: None,
                    created_at: at,
                    updated_at: at,
                }
            })
            .into_iter()
            .collect();
        let snap = LegacySnapshot {
            reminders: vec![LegacyReminder {
                id: "r1".into(),
                user_id: "u".into(),
                profile_id: default_profile_id(),
                kind,
                name: "Meclizine".into(),
                rxcui: None,
                dosage: None,
                instructions: None,
                schedule,
                timezone_policy: TimezonePolicy::default(),
                priority: Priority::Normal,
                tags: Vec::new(),
                pills_remaining: None,
                pills_per_dose: None,
                refill_reminder_days: None,
                caregiver_ids: Vec::new(),
                active: true,
                created_at: 1,
                updated_at: 1,
                pauses: Vec::new(),
                overrides: Vec::new(),
                notice_rules: Vec::new(),
            }],
            instances,
            ..LegacySnapshot::default()
        };
        let rk = generate_recovery_key();
        let (backend, initial) =
            SceneBackend::from_snapshot("u", "u@example.com", rk.clone(), &snap, NOW).unwrap();
        ui.phase = Phase::SignedIn;
        ui.backend = Some(backend);
        ui.user_email = Some("u@example.com".into());
        ui.recovery_key = Some(rk);
        ui.data = Some(initial.data);
        ui.pending_count = initial.pending_count;
        ui.last_data_seq = initial.seq;
        ui
    }

    fn backlog_ui(ago: Option<i64>) -> UiState {
        ui_with(ReminderKind::Medication, ScheduleTimes::None, ago)
    }

    fn as_needed() -> ScheduleTimes {
        ScheduleTimes::AsNeeded {
            min_gap_minutes: 240,
            max_per_24h: None,
        }
    }

    #[test]
    fn signing_out_forgets_the_data_and_resets_auth() {
        let mut ui = backlog_ui(None);
        ui.on_event(Event::Connected(true));
        assert!(ui.data.is_some());
        ui.on_event(Event::SignedOut);
        assert!(matches!(ui.phase, Phase::SignedOut { problem: Some(_) }));
        assert!(ui.data.is_none());
        assert_eq!(ui.pending_count, 0);
        assert!(ui.user_email.is_none());
        assert!(ui.recovery_key.is_none());
        assert!(!ui.connected);
    }

    #[test]
    fn stale_background_data_event_does_not_overwrite_newer_local_write() {
        let mut ui = backlog_ui(None);
        let stale = ui.data.clone().unwrap();
        ui.complete_backlog("r1", "Meclizine", true);
        assert_eq!(ui.pending_count, 1);
        assert_eq!(ui.data.as_ref().unwrap().instances.len(), 1);

        // Deliver an older seq = 1 event after seq = 2 local write.
        ui.on_event(Event::Data {
            data: stale,
            pending_count: 0,
            seq: 1,
        });
        assert_eq!(ui.pending_count, 1);
        assert_eq!(ui.data.as_ref().unwrap().instances.len(), 1);
    }

    #[test]
    fn a_backlog_item_recorded_minutes_ago_asks_before_recording_again() {
        let mut ui = backlog_ui(Some(60_000));
        assert_eq!(ui.recently_recorded("r1"), Some(NOW - 60_000));
        ui.complete_backlog("r1", "Meclizine", true);
        assert_eq!(ui.confirm_again.as_deref(), Some("r1"));
        assert!(ui.toast.is_none(), "the first press only asks");
        ui.fixed_now = Some(NOW + SETTLE_MS);
        ui.complete_backlog("r1", "Meclizine", true);
        assert!(ui.confirm_again.is_none());
        assert_eq!(
            ui.toast.as_ref().unwrap().text,
            "Meclizine recorded as taken"
        );
        assert_eq!(ui.pending_count, 1);
    }

    #[test]
    fn a_backlog_item_recorded_long_ago_records_on_the_first_press() {
        let mut ui = backlog_ui(Some(RECORD_AGAIN_MS));
        assert_eq!(ui.recently_recorded("r1"), None);
        ui.complete_backlog("r1", "Meclizine", true);
        assert!(ui.confirm_again.is_none());
        assert_eq!(
            ui.toast.as_ref().unwrap().text,
            "Meclizine recorded as taken"
        );
        assert_eq!(ui.pending_count, 1);
    }

    #[test]
    fn offline_write_works_even_when_disconnected() {
        let mut ui = ui_with(ReminderKind::Medication, as_needed(), None);
        ui.connected = false;
        ui.take_as_needed("r1", "Meclizine");
        assert_eq!(
            ui.toast.as_ref().unwrap().text,
            "Meclizine recorded as taken"
        );
        assert_eq!(ui.pending_count, 1);
    }

    #[test]
    fn without_a_backend_nothing_is_written() {
        let mut ui = ui();
        ui.take_as_needed("r1", "Advil");
        assert_eq!(ui.toast.as_ref().unwrap().text, "Not signed in");
    }

    #[test]
    fn a_dose_taken_minutes_ago_on_any_device_asks_before_take_now_records_another() {
        let mut ui = ui_with(ReminderKind::Medication, as_needed(), Some(2 * 60_000));
        assert!(ui.recorded.is_empty());
        ui.take_as_needed("r1", "Meclizine");
        assert_eq!(ui.confirm_again.as_deref(), Some("r1"));
        assert!(ui.toast.is_none(), "the first press only asks");
        ui.fixed_now = Some(NOW + SETTLE_MS);
        ui.take_as_needed("r1", "Meclizine");
        assert!(ui.confirm_again.is_none());
        assert_eq!(
            ui.toast.as_ref().unwrap().text,
            "Meclizine recorded as taken"
        );
    }

    #[test]
    fn give_it_a_time_opens_on_one_item_and_starts_daily_at_nine() {
        let mut ui = backlog_ui(None);
        ui.toggle_timing("r1");
        assert_eq!(ui.timing.reminder.as_deref(), Some("r1"));
        assert_eq!(ui.timing.kind, TimingKind::Daily);
        assert_eq!(ui.timing.times, "9:00 AM");
        ui.set_timing_kind(TimingKind::Once);
        assert_eq!(ui.timing.reminder.as_deref(), Some("r1"));
        assert_eq!(ui.timing.date, "today");
        assert_eq!(ui.timing.at, "3:30 PM");
        ui.toggle_timing("r1");
        assert!(ui.timing.reminder.is_none());
    }

    #[test]
    fn an_unreadable_time_is_said_and_nothing_is_written() {
        let mut ui = backlog_ui(None);
        ui.toggle_timing("r1");
        ui.timing.times = "nine-ish".to_string();
        ui.move_to_timeline();
        assert!(
            ui.toast
                .as_ref()
                .unwrap()
                .text
                .starts_with("Type one or more times")
        );
        assert_eq!(ui.pending_count, 0);
        assert_eq!(ui.timing.reminder.as_deref(), Some("r1"));
    }

    #[test]
    fn as_needed_is_offered_for_a_medication() {
        let mut ui = backlog_ui(None);
        ui.toggle_timing("r1");
        ui.set_timing_kind(TimingKind::AsNeeded);
        assert_eq!(ui.timing.kind, TimingKind::AsNeeded);
        assert_eq!(ui.timing.gap, "4");
        assert_eq!(
            ui.timing.gap_unit,
            taskrx_desktop_service::screens::timing::GapUnit::Hours
        );
        assert_eq!(ui.timing.limit, "");
    }

    #[test]
    fn a_task_is_never_made_as_needed() {
        let mut ui = ui_with(ReminderKind::Task, ScheduleTimes::None, None);
        ui.toggle_timing("r1");
        ui.set_timing_kind(TimingKind::AsNeeded);
        assert_eq!(ui.timing.kind, TimingKind::Daily);
        ui.timing.kind = TimingKind::AsNeeded;
        ui.move_to_timeline();
        assert_eq!(
            ui.toast.as_ref().unwrap().text,
            "Only a medication can be taken as needed"
        );
    }

    #[test]
    fn a_double_click_on_a_press_twice_button_only_asks() {
        let mut ui = ui_with(ReminderKind::Medication, as_needed(), Some(60_000));
        ui.take_as_needed("r1", "Meclizine");
        ui.fixed_now = Some(NOW + 150);
        ui.take_as_needed("r1", "Meclizine");
        assert_eq!(ui.confirm_again.as_deref(), Some("r1"));
        assert!(ui.toast.is_none());
        ui.fixed_now = Some(NOW + SETTLE_MS);
        ui.take_as_needed("r1", "Meclizine");
        assert!(ui.confirm_again.is_none());
        assert_eq!(
            ui.toast.as_ref().unwrap().text,
            "Meclizine recorded as taken"
        );
    }

    #[test]
    fn a_double_click_on_stop_only_asks() {
        let mut ui = backlog_ui(None);
        assert!(!ui.stop_confirmed("r1"));
        assert_eq!(ui.confirm_stop.as_deref(), Some("r1"));
        ui.fixed_now = Some(NOW + 150);
        assert!(!ui.stop_confirmed("r1"));
        ui.fixed_now = Some(NOW + SETTLE_MS);
        assert!(ui.stop_confirmed("r1"));
        assert!(ui.confirm_stop.is_none());
    }

    #[test]
    fn remote_archive_of_active_profile_falls_back_to_self_and_clears_transient_state() {
        let mut ui = backlog_ui(None);
        ui.add_profile(Some("Mom".into()));
        let mom_id = ui
            .data
            .as_ref()
            .unwrap()
            .active_profiles()
            .into_iter()
            .find(|p| p.id != "self")
            .unwrap()
            .id
            .clone();
        ui.switch_profile(&mom_id);
        assert_eq!(ui.active_profile_id, mom_id);

        // Simulate another device archiving Mom and pushing a fresh Data snapshot.
        let mut stale = ui.data.clone().unwrap();
        for p in &mut stale.profiles {
            if p.id == mom_id {
                p.active = false;
            }
        }
        ui.editing = Some(EditingReminder {
            reminder_id: "r_mom".into(),
            profile_id: mom_id.clone(),
            kind: ReminderKind::Medication,
            name: "Aspirin".into(),
            dosage: String::new(),
            instructions: String::new(),
            schedule: form_for(TimingKind::Daily, NOW, &ui.zone),
            timezone_fixed: false,
            timezone_zone_id: String::new(),
            tags: Vec::new(),
        });

        ui.on_event(Event::Data {
            data: stale,
            pending_count: 0,
            seq: ui.last_data_seq + 1,
        });
        assert_eq!(ui.active_profile_id, "self");
        assert!(ui.editing.is_none());
        assert_eq!(ui.adding.profile_id, "self");
    }
}

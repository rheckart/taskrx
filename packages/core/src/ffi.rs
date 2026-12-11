//! UniFFI 0.29 exports exposing the unified `taskrx_core` domain rules to JVM/Kotlin and C FFI callers.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;
use serde::Deserialize;
use serde_json::Value;

use crate::adherence::{ADHERENCE_PERIOD_DAYS, AdherencePeriod, AdherenceStats};
use crate::asneeded::{AS_NEEDED_WINDOW_MS, AsNeededStatus};
use crate::backlog::BacklogCompletion;
use crate::barcode::NdcParseResult;
use crate::batch::{BatchAction, BatchText, MIN_BATCH_SIZE};
use crate::catchup::{CATCH_UP_WINDOW_MS, CatchUpDay};
use crate::domain::instance_id::INSTANCE_ID_NAMESPACE;
use crate::domain::{
    APPOINTMENT_TAG, DAYS_OF_MONTH, DEFAULT_PROFILE_NAME, InstanceAction, InstanceStatus,
    MAX_MOMENT_MS, MoveRefusal, Notice, NoticeResolution, NoticeRule, NotificationType,
    OccurrenceOverride, PauseWindow, Plan, Priority, Profile, Reminder, ReminderAction,
    ReminderInstance, ReminderKind, ReminderPhase, ScheduleTimes, SourceKind, SpacingRule,
    TimezonePolicy, WatchedSource,
};
use crate::events::store::AnswerOccurrenceInput;
use crate::events::{
    DomainEvent, EventError, EventStore, Hlc, ImportReport, IngestReport, LegacySnapshot,
    MasterKey, PushAck, ReminderEventPatch, WireEvent,
};
use crate::notices::{
    DEFAULT_NOTICE_HOUR, DEFAULT_NOTICE_MINUTE, MAX_NOTICE_SENTENCES, Proposal, ProposalRefusal,
    ReadDate, SharedMoment, UnreadReason,
};
use crate::notifications::{
    ANDROID_ALARM_DISABLED, ANDROID_ALARM_ENABLED, ANDROID_ALARM_NOT_SUPPORTED, ANSWER_ROUTE,
    ArmedNotification, EXACT_ALARM_MIN_SDK, MAX_MEDICATION_TRIGGERS, MAX_TASK_TRIGGERS,
    MEDICATION_CHANNEL_ID, MEDICATION_CHANNEL_NAME, NAG_ID_PREFIX, NOTIFICATION_AUTH_AUTHORIZED,
    NOTIFICATION_AUTH_DENIED, NOTIFICATION_AUTH_NOT_DETERMINED, NOTIFICATION_AUTH_PROVISIONAL,
    NagPolicy, NagSlot, NotificationSpec, POST_NOTIFICATIONS_MIN_SDK, ParsedNagId, PermissionGap,
    PermissionGateInput, PermissionRemedy, PermissionSeverity, PermissionSnapshot,
    PermissionSnapshotInput, PermissionStatus, RearmCause, ReschedulePlan, TASK_CHANNEL_ID,
    TASK_CHANNEL_NAME, TapOutcome, TapTarget, Tier, TierDelivery,
};
use crate::parser::{
    ParseReminderOptions, PhraseReading, ReminderDraft, ReminderParseResult, ScheduleParseResult,
};
use crate::plan::{PlanProposal, PlanProposalRefusal};
use crate::refill::{
    DEFAULT_PILLS_PER_DOSE, DEFAULT_REFILL_REMINDER_DAYS, RefillDecision, RefillProjection,
    RefillReconciliation, SupplyNeed, UnprojectableReason,
};
use crate::schedule::ScheduledOccurrence;
use crate::snooze::{DEFAULT_SNOOZE_MINUTES, SNOOZE_CHOICES_MINUTES};
use crate::spacing::SpacingStatus;
use crate::sweep::{
    GRACE_PERIOD_MS, MAX_MISSED_PER_REMINDER, MissedVerdict, PlanMissedSweepInput,
    SWEEP_LOOKBACK_MS,
};
use crate::sync::{
    BACKOFF_BASE_MS, BACKOFF_MAX_MS, ConflictInstanceFields, ConflictTimestamp, MAX_ATTEMPTS,
    QueueFailureOutcome, QueuePhase, SyncBadge, SyncWorkerStatus,
};
use crate::tasks::{
    TASK_WINDOW_MAX_OCCURRENCES, TaskRescheduleOutcome, TaskSections, TasksTabInput,
};
use crate::template::{Template, TemplateDraft};
use crate::time::LocalDayBounds;
use crate::timeline::{
    DEFAULT_MAX_OCCURRENCES_PER_REMINDER, ProjectTimelineInput, TimelineRow, TimelineWindow,
};
use crate::undo::UndoVerdict;

// ---- Error & helper types -------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum TaskRxCoreError {
    InvalidTimezone { zone_id: String },
    InvalidArgument { detail: String },
    InvalidJson { detail: String },
    Rejected { detail: String },
}

impl fmt::Display for TaskRxCoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTimezone { zone_id } => write!(f, "Invalid timezone: {zone_id}"),
            Self::InvalidArgument { detail } => write!(f, "{detail}"),
            Self::InvalidJson { detail } => write!(f, "Invalid JSON: {detail}"),
            Self::Rejected { detail } => write!(f, "{detail}"),
        }
    }
}

impl std::error::Error for TaskRxCoreError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct FfiLocalDate {
    pub year: i32,
    pub month: i32,
    pub day: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct FfiLocalTime {
    pub hour: i32,
    pub minute: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiOccurrenceKey {
    pub reminder_id: String,
    pub scheduled_time: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiOccurrenceStatus {
    pub reminder_id: String,
    pub scheduled_time: i64,
    pub status: InstanceStatus,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FfiTimelineSlot {
    pub scheduled_time: i64,
    pub rows: Vec<TimelineRow>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FfiBatchSlot {
    pub profile_id: String,
    pub scheduled_time: i64,
    pub batch_group: Option<String>,
    pub rows: Vec<TimelineRow>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct FfiAsNeededRule {
    pub min_gap_minutes: i32,
    pub max_per_24h: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FfiReadDate {
    Found {
        date: FfiLocalDate,
        time: Option<FfiLocalTime>,
        matched_text: String,
    },
    Unread {
        reason: UnreadReason,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiProposalRefusal {
    NoOccurrence,
    Move { reason: MoveRefusal },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiProposal {
    pub reminder_id: String,
    pub from: Option<i64>,
    pub to: i64,
    pub date: FfiLocalDate,
    pub time: Option<FfiLocalTime>,
    pub matched_text: String,
    pub refusal: Option<FfiProposalRefusal>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiReminderPhase {
    Active,
    Paused { window: PauseWindow },
    CourseCompleted,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiRefillProjection {
    Unprojectable {
        reason: UnprojectableReason,
    },
    Outlook {
        occurrences_remaining: i64,
        runs_out_at: Option<i64>,
        days_remaining: Option<i32>,
        warning_window_days: i32,
        needs_refill: bool,
    },
}

#[uniffi::export(callback_interface)]
pub trait FfiIdGenerator: Send + Sync {
    fn next_id(&self) -> String;
}

fn resolve_tz(zone_id: &str) -> Result<TimeZone, TaskRxCoreError> {
    crate::time::resolve_zone(zone_id).ok_or_else(|| TaskRxCoreError::InvalidTimezone {
        zone_id: zone_id.to_string(),
    })
}

fn to_date(d: FfiLocalDate) -> Result<Date, TaskRxCoreError> {
    let year = i16::try_from(d.year).map_err(|_| TaskRxCoreError::InvalidArgument {
        detail: format!("Year out of range: {}", d.year),
    })?;
    let month = i8::try_from(d.month).map_err(|_| TaskRxCoreError::InvalidArgument {
        detail: format!("Month out of range: {}", d.month),
    })?;
    let day = i8::try_from(d.day).map_err(|_| TaskRxCoreError::InvalidArgument {
        detail: format!("Day out of range: {}", d.day),
    })?;
    Date::new(year, month, day).map_err(|e| TaskRxCoreError::InvalidArgument {
        detail: e.to_string(),
    })
}

fn to_time(t: FfiLocalTime) -> Result<Time, TaskRxCoreError> {
    let hour = i8::try_from(t.hour).map_err(|_| TaskRxCoreError::InvalidArgument {
        detail: format!("Hour out of range: {}", t.hour),
    })?;
    let minute = i8::try_from(t.minute).map_err(|_| TaskRxCoreError::InvalidArgument {
        detail: format!("Minute out of range: {}", t.minute),
    })?;
    Time::new(hour, minute, 0, 0).map_err(|e| TaskRxCoreError::InvalidArgument {
        detail: e.to_string(),
    })
}

fn from_date(d: Date) -> FfiLocalDate {
    FfiLocalDate {
        year: i32::from(d.year()),
        month: i32::from(d.month()),
        day: i32::from(d.day()),
    }
}

fn from_time(t: Time) -> FfiLocalTime {
    FfiLocalTime {
        hour: i32::from(t.hour()),
        minute: i32::from(t.minute()),
    }
}

fn from_proposal(p: Proposal) -> FfiProposal {
    FfiProposal {
        reminder_id: p.reminder_id,
        from: p.from,
        to: p.to,
        date: from_date(p.date),
        time: p.time.map(from_time),
        matched_text: p.matched_text,
        refusal: p.refusal.map(|r| match r {
            ProposalRefusal::NoOccurrence => FfiProposalRefusal::NoOccurrence,
            ProposalRefusal::Move(reason) => FfiProposalRefusal::Move { reason },
        }),
    }
}

fn keys_set(keys: Vec<FfiOccurrenceKey>) -> HashSet<(String, i64)> {
    keys.into_iter()
        .map(|k| (k.reminder_id, k.scheduled_time))
        .collect()
}

// ---- domain ---------------------------------------------------------------------------------

#[uniffi::export]
pub fn default_profile_id() -> String {
    crate::domain::default_profile_id()
}

#[uniffi::export]
pub fn default_profile_name() -> String {
    DEFAULT_PROFILE_NAME.to_string()
}

#[uniffi::export]
pub fn normalize_profile_id(raw: Option<String>) -> String {
    crate::domain::normalize_profile_id(raw.as_deref())
}

#[uniffi::export]
pub fn appointment_tag() -> String {
    APPOINTMENT_TAG.to_string()
}

#[uniffi::export]
pub fn is_appointment(reminder: Reminder) -> bool {
    crate::domain::is_appointment(&reminder)
}

#[uniffi::export]
pub fn instance_id_namespace() -> String {
    INSTANCE_ID_NAMESPACE.to_string()
}

#[uniffi::export]
pub fn instance_id_for(reminder_id: String, scheduled_time: i64) -> String {
    crate::domain::instance_id_for(&reminder_id, scheduled_time)
}

#[uniffi::export]
pub fn reminder_kind_wire(kind: ReminderKind) -> String {
    kind.wire().to_string()
}

#[uniffi::export]
pub fn reminder_kind_from_wire(wire: String) -> Option<ReminderKind> {
    ReminderKind::from_wire(&wire)
}

#[uniffi::export]
pub fn priority_wire(priority: Priority) -> String {
    priority.wire().to_string()
}

#[uniffi::export]
pub fn priority_from_wire(wire: String) -> Option<Priority> {
    Priority::from_wire(&wire)
}

#[uniffi::export]
pub fn instance_status_wire(status: InstanceStatus) -> String {
    status.wire().to_string()
}

#[uniffi::export]
pub fn instance_status_from_wire(wire: String) -> Option<InstanceStatus> {
    InstanceStatus::from_wire(&wire)
}

#[uniffi::export]
pub fn source_kind_wire(kind: SourceKind) -> String {
    kind.wire().to_string()
}

#[uniffi::export]
pub fn source_kind_from_wire(wire: String) -> Option<SourceKind> {
    SourceKind::from_wire(&wire)
}

#[uniffi::export]
pub fn notice_resolution_wire(resolution: NoticeResolution) -> String {
    resolution.wire().to_string()
}

#[uniffi::export]
pub fn notice_resolution_from_wire(wire: String) -> Option<NoticeResolution> {
    NoticeResolution::from_wire(&wire)
}

#[uniffi::export]
pub fn notification_type_wire(notification_type: NotificationType) -> String {
    notification_type.wire().to_string()
}

#[uniffi::export]
pub fn notification_type_from_wire(wire: String) -> Option<NotificationType> {
    NotificationType::from_wire(&wire)
}

#[uniffi::export]
pub fn is_answerable(status: InstanceStatus) -> bool {
    crate::domain::is_answerable(status)
}

#[uniffi::export]
pub fn is_moment_answered(statuses: Vec<InstanceStatus>) -> bool {
    crate::domain::is_moment_answered(&statuses)
}

#[uniffi::export]
pub fn instance_action_wire(action: InstanceAction) -> String {
    action.wire().to_string()
}

#[uniffi::export]
pub fn instance_action_from_wire(wire: String) -> Option<InstanceAction> {
    InstanceAction::from_wire(&wire)
}

#[uniffi::export]
pub fn is_undoable(status: InstanceStatus) -> bool {
    crate::domain::is_undoable(status)
}

#[uniffi::export]
pub fn available_actions(status: InstanceStatus) -> Vec<InstanceAction> {
    crate::domain::available_actions(status)
}

#[uniffi::export]
pub fn action_target(action: InstanceAction, from: InstanceStatus) -> Option<InstanceStatus> {
    crate::domain::action_target(action, from)
}

#[uniffi::export]
pub fn allows_instance_transition(from: Option<InstanceStatus>, to: InstanceStatus) -> bool {
    crate::domain::allows_instance_transition(from, to)
}

#[uniffi::export]
pub fn instance_transition_problem(from: InstanceStatus, to: InstanceStatus) -> Option<String> {
    crate::domain::instance_transition_problem(from, to)
}

#[uniffi::export]
pub fn reminder_action_wire(action: ReminderAction) -> String {
    action.wire().to_string()
}

#[uniffi::export]
pub fn live_pause(windows: Vec<PauseWindow>, now: i64) -> Option<PauseWindow> {
    crate::domain::live_pause(&windows, now)
}

#[uniffi::export]
pub fn add_pause(
    windows: Vec<PauseWindow>,
    from: i64,
    until: Option<i64>,
    now: i64,
) -> Result<Vec<PauseWindow>, TaskRxCoreError> {
    crate::domain::add_pause(&windows, from, until, now).map_err(|e| TaskRxCoreError::Rejected {
        detail: e.0.to_string(),
    })
}

#[uniffi::export]
pub fn resume_pause(windows: Vec<PauseWindow>, now: i64) -> Vec<PauseWindow> {
    crate::domain::resume_pause(&windows, now)
}

#[uniffi::export]
pub fn is_paused_at(windows: Vec<PauseWindow>, instant: i64) -> bool {
    crate::domain::is_paused_at(&windows, instant)
}

#[uniffi::export]
pub fn reminder_phase(reminder: Reminder, now: i64) -> FfiReminderPhase {
    match crate::domain::reminder_phase(&reminder, now) {
        ReminderPhase::Active => FfiReminderPhase::Active,
        ReminderPhase::Paused(window) => FfiReminderPhase::Paused { window },
        ReminderPhase::CourseCompleted => FfiReminderPhase::CourseCompleted,
        ReminderPhase::Stopped => FfiReminderPhase::Stopped,
    }
}

#[uniffi::export]
pub fn reminder_phase_in_zone(
    reminder: Reminder,
    now: i64,
    zone_id: String,
) -> Result<FfiReminderPhase, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(
        match crate::domain::reminder_phase_in_zone(&reminder, now, &tz) {
            ReminderPhase::Active => FfiReminderPhase::Active,
            ReminderPhase::Paused(window) => FfiReminderPhase::Paused { window },
            ReminderPhase::CourseCompleted => FfiReminderPhase::CourseCompleted,
            ReminderPhase::Stopped => FfiReminderPhase::Stopped,
        },
    )
}

#[uniffi::export]
pub fn is_course_completed(
    reminder: Reminder,
    now: i64,
    zone_id: String,
) -> Result<bool, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::domain::is_course_completed(&reminder, now, &tz))
}

#[uniffi::export]
pub fn can_pause(reminder: Reminder) -> bool {
    crate::domain::can_pause(&reminder)
}

#[uniffi::export]
pub fn reminder_actions(reminder: Reminder, phase: FfiReminderPhase) -> Vec<ReminderAction> {
    let phase = match phase {
        FfiReminderPhase::Active => ReminderPhase::Active,
        FfiReminderPhase::Paused { window } => ReminderPhase::Paused(window),
        FfiReminderPhase::CourseCompleted => ReminderPhase::CourseCompleted,
        FfiReminderPhase::Stopped => ReminderPhase::Stopped,
    };
    crate::domain::reminder_actions(&reminder, phase)
}

#[uniffi::export]
pub fn move_refusal_wire(refusal: MoveRefusal) -> String {
    refusal.wire().to_string()
}

#[uniffi::export]
pub fn move_refusal(
    reminder: Reminder,
    from: i64,
    to: i64,
    now: i64,
    instances: Vec<ReminderInstance>,
) -> Option<MoveRefusal> {
    crate::domain::move_refusal(&reminder, from, to, now, &instances)
}

#[uniffi::export]
pub fn move_refusal_with_grace(
    reminder: Reminder,
    from: i64,
    to: i64,
    now: i64,
    instances: Vec<ReminderInstance>,
    grace_period_ms: i64,
) -> Option<MoveRefusal> {
    crate::domain::move_refusal_with_grace(&reminder, from, to, now, &instances, grace_period_ms)
}

#[uniffi::export]
pub fn with_override(
    overrides: Vec<OccurrenceOverride>,
    added: OccurrenceOverride,
) -> Vec<OccurrenceOverride> {
    crate::domain::with_override(&overrides, added)
}

#[uniffi::export]
pub fn without_override(overrides: Vec<OccurrenceOverride>, from: i64) -> Vec<OccurrenceOverride> {
    crate::domain::without_override(&overrides, from)
}

#[uniffi::export]
pub fn normalize_source_value(kind: SourceKind, raw: String) -> Option<String> {
    crate::domain::normalize_source_value(kind, &raw)
}

#[uniffi::export]
pub fn parse_notice_terms(text: String) -> Vec<String> {
    crate::domain::parse_notice_terms(&text)
}

#[uniffi::export]
pub fn pauses_to_json(windows: Vec<PauseWindow>) -> Result<String, TaskRxCoreError> {
    serde_json::to_string(&crate::domain::pauses_to_json(&windows)).map_err(|e| {
        TaskRxCoreError::InvalidJson {
            detail: e.to_string(),
        }
    })
}

#[uniffi::export]
pub fn pauses_from_json(json: Option<String>) -> Vec<PauseWindow> {
    let val = json.and_then(|s| serde_json::from_str::<Value>(&s).ok());
    crate::domain::pauses_from_json(val.as_ref())
}

#[uniffi::export]
pub fn overrides_to_json(overrides: Vec<OccurrenceOverride>) -> Result<String, TaskRxCoreError> {
    serde_json::to_string(&crate::domain::overrides_to_json(&overrides)).map_err(|e| {
        TaskRxCoreError::InvalidJson {
            detail: e.to_string(),
        }
    })
}

#[uniffi::export]
pub fn overrides_from_json(json: Option<String>) -> Vec<OccurrenceOverride> {
    let val = json.and_then(|s| serde_json::from_str::<Value>(&s).ok());
    crate::domain::overrides_from_json(val.as_ref())
}

#[uniffi::export]
pub fn notice_rules_to_json(rules: Vec<NoticeRule>) -> Result<String, TaskRxCoreError> {
    serde_json::to_string(&crate::domain::notice_rules_to_json(&rules)).map_err(|e| {
        TaskRxCoreError::InvalidJson {
            detail: e.to_string(),
        }
    })
}

#[uniffi::export]
pub fn notice_rules_from_json(json: Option<String>) -> Vec<NoticeRule> {
    let val = json.and_then(|s| serde_json::from_str::<Value>(&s).ok());
    crate::domain::notice_rules_from_json(val.as_ref())
}

#[uniffi::export]
pub fn serialize_schedule_times(schedule: ScheduleTimes) -> Result<String, TaskRxCoreError> {
    let val = crate::domain::serialize_schedule_times(&schedule).map_err(|detail| {
        TaskRxCoreError::InvalidArgument { detail }
    })?;
    serde_json::to_string(&val).map_err(|e| TaskRxCoreError::InvalidJson {
        detail: e.to_string(),
    })
}

#[uniffi::export]
pub fn parse_schedule_times(json: Option<String>) -> Option<ScheduleTimes> {
    let val = json.and_then(|s| serde_json::from_str::<Value>(&s).ok());
    crate::domain::parse_schedule_times(val.as_ref())
}

#[uniffi::export]
pub fn days_of_month_min() -> i32 {
    *DAYS_OF_MONTH.start() as i32
}

#[uniffi::export]
pub fn days_of_month_max() -> i32 {
    *DAYS_OF_MONTH.end() as i32
}

#[uniffi::export]
pub fn max_moment_ms() -> i64 {
    MAX_MOMENT_MS
}

// ---- adherence ------------------------------------------------------------------------------

#[uniffi::export]
pub fn adherence_period_days() -> i32 {
    ADHERENCE_PERIOD_DAYS
}

#[uniffi::export]
pub fn adherence_period(
    now: i64,
    days: i32,
    zone_id: String,
) -> Result<AdherencePeriod, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::adherence::adherence_period(now, days, &tz))
}

#[uniffi::export]
pub fn compute_adherence(
    instances: Vec<ReminderInstance>,
    from_ms: i64,
    to_ms: i64,
    zone_id: String,
) -> Result<AdherenceStats, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::adherence::compute_adherence(
        &instances, from_ms, to_ms, &tz,
    ))
}

#[uniffi::export]
pub fn compute_adherence_for_profile(
    reminders: Vec<Reminder>,
    instances: Vec<ReminderInstance>,
    profile_id: String,
    from_ms: i64,
    to_ms: i64,
    zone_id: String,
) -> Result<AdherenceStats, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::adherence::compute_adherence_for_profile(
        &reminders,
        &instances,
        &profile_id,
        from_ms,
        to_ms,
        &tz,
    ))
}

// ---- asneeded -------------------------------------------------------------------------------

#[uniffi::export]
pub fn as_needed_window_ms() -> i64 {
    AS_NEEDED_WINDOW_MS
}

#[uniffi::export]
pub fn as_needed_status(
    min_gap_minutes: i32,
    max_per_24h: Option<i32>,
    takings: Vec<i64>,
    now: i64,
) -> AsNeededStatus {
    crate::asneeded::as_needed_status(min_gap_minutes, max_per_24h, &takings, now)
}

#[uniffi::export]
pub fn as_needed_is_ready(status: AsNeededStatus, now: i64) -> bool {
    status.is_ready(now)
}

#[uniffi::export]
pub fn shows_on_today(status: AsNeededStatus, now: i64) -> bool {
    crate::asneeded::shows_on_today(&status, now)
}

#[uniffi::export]
pub fn takings(instances: Vec<ReminderInstance>, reminder_id: String) -> Vec<i64> {
    crate::asneeded::takings(&instances, &reminder_id)
}

#[uniffi::export]
pub fn as_needed_of(reminder: Reminder) -> Option<FfiAsNeededRule> {
    crate::asneeded::as_needed_of(&reminder).map(|(min_gap_minutes, max_per_24h)| FfiAsNeededRule {
        min_gap_minutes,
        max_per_24h,
    })
}

// ---- backlog --------------------------------------------------------------------------------

#[uniffi::export]
pub fn is_backlog(reminder: Reminder) -> bool {
    crate::backlog::is_backlog(&reminder)
}

#[uniffi::export]
pub fn plan_backlog_completion(
    reminder: Reminder,
    completed_at: i64,
) -> Result<BacklogCompletion, TaskRxCoreError> {
    crate::backlog::plan_backlog_completion(&reminder, completed_at)
        .map_err(|detail| TaskRxCoreError::Rejected { detail })
}

// ---- batch ----------------------------------------------------------------------------------

#[uniffi::export]
pub fn min_batch_size() -> i32 {
    MIN_BATCH_SIZE as i32
}

#[uniffi::export]
pub fn batch_action_wire(action: BatchAction) -> String {
    action.wire().to_string()
}

#[uniffi::export]
pub fn batch_action_from_wire(wire: Option<String>) -> Option<BatchAction> {
    BatchAction::from_wire(wire.as_deref())
}

#[uniffi::export]
pub fn batch_slots(rows: Vec<TimelineRow>) -> Vec<FfiBatchSlot> {
    crate::batch::batch_slots(&rows)
        .into_iter()
        .map(|slot| FfiBatchSlot {
            profile_id: slot.profile_id,
            scheduled_time: slot.scheduled_time,
            batch_group: slot.batch_group,
            rows: slot.rows,
        })
        .collect()
}

#[uniffi::export]
pub fn batch_slots_with_spacing(
    rows: Vec<TimelineRow>,
    spacing_rules: Vec<SpacingRule>,
) -> Vec<FfiBatchSlot> {
    crate::batch::batch_slots_with_spacing(&rows, &spacing_rules)
        .into_iter()
        .map(|slot| FfiBatchSlot {
            profile_id: slot.profile_id,
            scheduled_time: slot.scheduled_time,
            batch_group: slot.batch_group,
            rows: slot.rows,
        })
        .collect()
}

#[uniffi::export]
pub fn batch_notification_id(scheduled_time: i64) -> String {
    crate::batch::batch_notification_id(scheduled_time)
}

#[uniffi::export]
pub fn batch_notification_id_for_profile(profile_id: String, scheduled_time: i64) -> String {
    crate::batch::batch_notification_id_for_profile(&profile_id, scheduled_time)
}

#[uniffi::export]
pub fn batch_notification_id_for_group(
    profile_id: String,
    scheduled_time: i64,
    batch_group: Option<String>,
) -> String {
    crate::batch::batch_notification_id_for_group(
        &profile_id,
        scheduled_time,
        batch_group.as_deref(),
    )
}

#[uniffi::export]
pub fn batch_group_for_reminder(
    profile_id: String,
    reminder_id: String,
    spacing_rules: Vec<SpacingRule>,
) -> Option<String> {
    crate::spacing::batch_group_for_reminder(&profile_id, &reminder_id, &spacing_rules)
}

// ---- spacing (ADR 0024) ---------------------------------------------------------------------

#[uniffi::export]
pub fn spacing_status(
    reminder_id: String,
    profile_id: String,
    rules: Vec<SpacingRule>,
    instances: Vec<ReminderInstance>,
    now: i64,
) -> SpacingStatus {
    crate::spacing::spacing_status(&reminder_id, &profile_id, &rules, &instances, now)
}

#[uniffi::export]
pub fn spacing_is_waiting(status: SpacingStatus, now: i64) -> bool {
    status.is_waiting(now)
}

#[uniffi::export]
pub fn spacing_statuses_for_profile(
    reminders: Vec<Reminder>,
    profile_id: String,
    rules: Vec<SpacingRule>,
    instances: Vec<ReminderInstance>,
    now: i64,
) -> Vec<SpacingStatus> {
    crate::spacing::spacing_statuses_for_profile(&reminders, &profile_id, &rules, &instances, now)
}

// ---- plan (ADR 0024) ------------------------------------------------------------------------

#[uniffi::export]
pub fn plan_proposals(
    plan: Plan,
    reminders: Vec<Reminder>,
    instances: Vec<ReminderInstance>,
    now: i64,
    zone_id: String,
) -> Result<Vec<PlanProposal>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::plan::plan_proposals(
        &plan, &reminders, &instances, now, &tz,
    ))
}

#[uniffi::export]
pub fn plan_proposal_applies(proposal: PlanProposal) -> bool {
    proposal.applies()
}

#[uniffi::export]
pub fn plan_proposal_refusal_wire(refusal: PlanProposalRefusal) -> String {
    refusal.wire().to_string()
}

#[uniffi::export]
pub fn batch_text(names: Vec<String>) -> BatchText {
    crate::batch::batch_text(&names)
}

#[uniffi::export]
pub fn batch_text_for_profile(names: Vec<String>, profile_name: Option<String>) -> BatchText {
    crate::batch::batch_text_for_profile(&names, profile_name.as_deref())
}

// ---- catchup --------------------------------------------------------------------------------

#[uniffi::export]
pub fn catch_up_window_ms() -> i64 {
    CATCH_UP_WINDOW_MS
}

#[uniffi::export]
pub fn needs_catch_up(rows: Vec<TimelineRow>) -> Vec<TimelineRow> {
    crate::catchup::needs_catch_up(&rows)
}

#[uniffi::export]
pub fn catch_up_days(
    rows: Vec<TimelineRow>,
    zone_id: String,
) -> Result<Vec<CatchUpDay>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::catchup::catch_up_days(&rows, &tz))
}

#[uniffi::export]
pub fn catch_up_slots(rows: Vec<TimelineRow>) -> Vec<FfiTimelineSlot> {
    crate::catchup::catch_up_slots(&rows)
        .into_iter()
        .map(|(scheduled_time, rows)| FfiTimelineSlot {
            scheduled_time,
            rows,
        })
        .collect()
}

// ---- notices --------------------------------------------------------------------------------

#[uniffi::export]
pub fn default_notice_hour() -> i32 {
    i32::from(DEFAULT_NOTICE_HOUR)
}

#[uniffi::export]
pub fn default_notice_minute() -> i32 {
    i32::from(DEFAULT_NOTICE_MINUTE)
}

#[uniffi::export]
pub fn max_notice_sentences() -> i32 {
    MAX_NOTICE_SENTENCES as i32
}

#[uniffi::export]
pub fn unread_reason_wire(reason: UnreadReason) -> String {
    reason.wire().to_string()
}

#[uniffi::export]
pub fn proposal_refusal_wire(refusal: FfiProposalRefusal) -> String {
    match refusal {
        FfiProposalRefusal::NoOccurrence => ProposalRefusal::NoOccurrence.wire().to_string(),
        FfiProposalRefusal::Move { reason } => ProposalRefusal::Move(reason).wire().to_string(),
    }
}

#[uniffi::export]
pub fn read_notice_date(
    text: String,
    now: i64,
    zone_id: String,
) -> Result<FfiReadDate, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(match crate::notices::read_notice_date(&text, now, &tz) {
        ReadDate::Found {
            date,
            time,
            matched_text,
        } => FfiReadDate::Found {
            date: from_date(date),
            time: time.map(from_time),
            matched_text,
        },
        ReadDate::Unread(reason) => FfiReadDate::Unread { reason },
    })
}

#[uniffi::export]
pub fn read_date_moment(
    date: FfiLocalDate,
    time: Option<FfiLocalTime>,
    fallback: Option<FfiLocalTime>,
    zone_id: String,
) -> Result<i64, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    let d = to_date(date)?;
    let t = time.map(to_time).transpose()?;
    let fb = fallback.map(to_time).transpose()?;
    let rd = ReadDate::Found {
        date: d,
        time: t,
        matched_text: String::new(),
    };
    Ok(rd.moment(&tz, fb).expect("Found always yields Some"))
}

#[uniffi::export]
pub fn time_text(hour: i32, minute: i32) -> Result<String, TaskRxCoreError> {
    let t = to_time(FfiLocalTime { hour, minute })?;
    Ok(crate::notices::time_text(t))
}

#[uniffi::export]
pub fn notice_sentences(body: String) -> Vec<String> {
    crate::notices::notice_sentences(&body)
}

#[uniffi::export]
pub fn kept_notice_sentence(
    body: String,
    title: String,
    now: i64,
    zone_id: String,
) -> Result<Option<String>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::notices::kept_notice_sentence(
        &body, &title, now, &tz,
    ))
}

#[uniffi::export]
pub fn notice_text(notice: Notice) -> String {
    crate::notices::notice_text(&notice)
}

#[uniffi::export]
pub fn rule_matches(rule: NoticeRule, notice: Notice) -> bool {
    crate::notices::rule_matches(&rule, &notice)
}

#[uniffi::export]
pub fn proposals_for(
    notice: Notice,
    reminders: Vec<Reminder>,
    instances: Vec<ReminderInstance>,
    now: i64,
    zone_id: String,
) -> Result<Vec<FfiProposal>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(
        crate::notices::proposals_for(&notice, &reminders, &instances, now, &tz)
            .into_iter()
            .map(from_proposal)
            .collect(),
    )
}

#[allow(clippy::too_many_arguments)]
#[uniffi::export]
pub fn proposal_for_reading(
    reminder: Reminder,
    instances: Vec<ReminderInstance>,
    now: i64,
    zone_id: String,
    date: FfiLocalDate,
    time: Option<FfiLocalTime>,
    matched_text: String,
    source: Option<i64>,
) -> Result<FfiProposal, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    let reading = ReadDate::Found {
        date: to_date(date)?,
        time: time.map(to_time).transpose()?,
        matched_text,
    };
    let proposal =
        crate::notices::proposal_for_reading(&reminder, &instances, now, &tz, &reading, source)
            .expect("Found always yields a Proposal");
    Ok(from_proposal(proposal))
}

#[uniffi::export]
pub fn occurrence_options_around(
    reminder: Reminder,
    around: i64,
    zone_id: String,
    before: i32,
    after: i32,
) -> Result<Vec<i64>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    if before < 0 || after < 0 {
        return Ok(Vec::new());
    }
    Ok(crate::notices::occurrence_options_around(
        &reminder,
        around,
        &tz,
        before as usize,
        after as usize,
    ))
}

#[uniffi::export]
pub fn read_shared_moment(
    text: String,
    now: i64,
    zone_id: String,
) -> Result<Option<SharedMoment>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::notices::read_shared_moment(&text, now, &tz))
}

// ---- notifications --------------------------------------------------------------------------

#[uniffi::export]
pub fn tier_wire(tier: Tier) -> String {
    tier.wire().to_string()
}

#[uniffi::export]
pub fn tier_for(kind: ReminderKind) -> Tier {
    crate::notifications::tier_for(kind)
}

#[uniffi::export]
pub fn enters_medication_horizon(reminder: Reminder) -> bool {
    crate::notifications::enters_medication_horizon(&reminder)
}

#[uniffi::export]
pub fn enters_task_horizon(reminder: Reminder) -> bool {
    crate::notifications::enters_task_horizon(&reminder)
}

#[uniffi::export]
pub fn android_alarm_not_supported() -> i32 {
    ANDROID_ALARM_NOT_SUPPORTED
}

#[uniffi::export]
pub fn android_alarm_disabled() -> i32 {
    ANDROID_ALARM_DISABLED
}

#[uniffi::export]
pub fn android_alarm_enabled() -> i32 {
    ANDROID_ALARM_ENABLED
}

#[uniffi::export]
pub fn notification_auth_not_determined() -> i32 {
    NOTIFICATION_AUTH_NOT_DETERMINED
}

#[uniffi::export]
pub fn notification_auth_denied() -> i32 {
    NOTIFICATION_AUTH_DENIED
}

#[uniffi::export]
pub fn notification_auth_authorized() -> i32 {
    NOTIFICATION_AUTH_AUTHORIZED
}

#[uniffi::export]
pub fn notification_auth_provisional() -> i32 {
    NOTIFICATION_AUTH_PROVISIONAL
}

#[uniffi::export]
pub fn exact_alarm_min_sdk() -> i32 {
    EXACT_ALARM_MIN_SDK
}

#[uniffi::export]
pub fn post_notifications_min_sdk() -> i32 {
    POST_NOTIFICATIONS_MIN_SDK
}

#[uniffi::export]
pub fn permission_status_wire(status: PermissionStatus) -> String {
    status.wire().to_string()
}

#[uniffi::export]
pub fn permission_remedy_wire(remedy: PermissionRemedy) -> String {
    remedy.wire().to_string()
}

#[uniffi::export]
pub fn permission_severity_wire(severity: PermissionSeverity) -> String {
    severity.wire().to_string()
}

#[uniffi::export]
pub fn is_exact_alarm_granted(alarm: Option<i32>) -> bool {
    crate::notifications::is_exact_alarm_granted(alarm)
}

#[uniffi::export]
pub fn derive_permission_status(input: PermissionSnapshotInput) -> PermissionSnapshot {
    crate::notifications::derive_permission_status(input)
}

#[uniffi::export]
pub fn should_request_notification_permission(input: PermissionGateInput) -> bool {
    crate::notifications::should_request_notification_permission(&input)
}

#[uniffi::export]
pub fn derive_permission_gap(input: PermissionGateInput) -> Option<PermissionGap> {
    crate::notifications::derive_permission_gap(&input)
}

#[uniffi::export]
pub fn android_alarm_setting(sdk_int: i32, can_schedule_exact_alarms: bool) -> i32 {
    crate::notifications::android_alarm_setting(sdk_int, can_schedule_exact_alarms)
}

#[uniffi::export]
pub fn notification_authorization(
    sdk_int: i32,
    permission_granted: bool,
    notifications_enabled: bool,
    prompt_shown_before: bool,
) -> i32 {
    crate::notifications::notification_authorization(
        sdk_int,
        permission_granted,
        notifications_enabled,
        prompt_shown_before,
    )
}

#[uniffi::export]
pub fn medication_channel_id() -> String {
    MEDICATION_CHANNEL_ID.to_string()
}

#[uniffi::export]
pub fn medication_channel_name() -> String {
    MEDICATION_CHANNEL_NAME.to_string()
}

#[uniffi::export]
pub fn task_channel_id() -> String {
    TASK_CHANNEL_ID.to_string()
}

#[uniffi::export]
pub fn task_channel_name() -> String {
    TASK_CHANNEL_NAME.to_string()
}

#[uniffi::export]
pub fn max_medication_triggers() -> i32 {
    MAX_MEDICATION_TRIGGERS as i32
}

#[uniffi::export]
pub fn max_task_triggers() -> i32 {
    MAX_TASK_TRIGGERS as i32
}

#[uniffi::export]
pub fn medication_notification_id(reminder_id: String, scheduled_time: i64) -> String {
    crate::notifications::medication_notification_id(&reminder_id, scheduled_time)
}

#[uniffi::export]
pub fn task_id_prefix_for(reminder_id: String) -> String {
    crate::notifications::task_id_prefix_for(&reminder_id)
}

#[uniffi::export]
pub fn task_notification_id(reminder_id: String, scheduled_time: i64) -> String {
    crate::notifications::task_notification_id(&reminder_id, scheduled_time)
}

#[uniffi::export]
pub fn snooze_notification_id(
    reminder_id: String,
    scheduled_time: i64,
    snooze_until: i64,
) -> String {
    crate::notifications::snooze_notification_id(&reminder_id, scheduled_time, snooze_until)
}

#[uniffi::export]
pub fn ready_notification_id(reminder_id: String, ready_at: i64) -> String {
    crate::notifications::ready_notification_id(&reminder_id, ready_at)
}

#[uniffi::export]
pub fn belongs_to_reminder(id: String, reminder_id: String) -> bool {
    crate::notifications::belongs_to_reminder(&id, &reminder_id)
}

#[uniffi::export]
pub fn delivery_for(tier: Tier) -> TierDelivery {
    crate::notifications::delivery_for(tier)
}

#[uniffi::export]
pub fn medication_spec(occurrence: ScheduledOccurrence) -> NotificationSpec {
    crate::notifications::medication_spec(&occurrence)
}

#[uniffi::export]
pub fn task_spec(occurrence: ScheduledOccurrence) -> NotificationSpec {
    crate::notifications::task_spec(&occurrence)
}

#[uniffi::export]
pub fn as_needed_ready_spec(reminder: Reminder, ready_at: i64) -> NotificationSpec {
    crate::notifications::as_needed_ready_spec(&reminder, ready_at)
}

#[uniffi::export]
pub fn snooze_spec(
    reminder: Reminder,
    scheduled_time: i64,
    snooze_until: i64,
    now: i64,
) -> NotificationSpec {
    crate::notifications::snooze_spec(&reminder, scheduled_time, snooze_until, now)
}

#[uniffi::export]
pub fn format_profile_title(title: String, profile_name: Option<String>) -> String {
    crate::notifications::format_profile_title(&title, profile_name.as_deref())
}

#[uniffi::export]
pub fn snooze_spec_for_profiles(
    reminder: Reminder,
    profiles: Vec<Profile>,
    scheduled_time: i64,
    snooze_until: i64,
    now: i64,
) -> NotificationSpec {
    crate::notifications::snooze_spec_for_profiles(
        &reminder,
        &profiles,
        scheduled_time,
        snooze_until,
        now,
    )
}

#[uniffi::export]
pub fn snooze_spec_with_spacing(
    reminder: Reminder,
    profiles: Vec<Profile>,
    spacing_rules: Vec<SpacingRule>,
    scheduled_time: i64,
    snooze_until: i64,
    now: i64,
) -> NotificationSpec {
    crate::notifications::snooze_spec_with_spacing(
        &reminder,
        &profiles,
        &spacing_rules,
        scheduled_time,
        snooze_until,
        now,
    )
}

#[uniffi::export]
pub fn desired_notifications(
    reminders: Vec<Reminder>,
    now: i64,
    zone_id: String,
    answered: Vec<FfiOccurrenceKey>,
    takings: HashMap<String, Vec<i64>>,
) -> Result<Vec<NotificationSpec>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    let set = keys_set(answered);
    Ok(crate::notifications::desired_notifications(
        &reminders, now, &tz, &set, &takings,
    ))
}

#[uniffi::export]
pub fn desired_notifications_for_profiles(
    reminders: Vec<Reminder>,
    profiles: Vec<Profile>,
    now: i64,
    zone_id: String,
    answered: Vec<FfiOccurrenceKey>,
    takings: HashMap<String, Vec<i64>>,
) -> Result<Vec<NotificationSpec>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    let set = keys_set(answered);
    Ok(crate::notifications::desired_notifications_for_profiles(
        &reminders, &profiles, now, &tz, &set, &takings,
    ))
}

#[uniffi::export]
pub fn desired_notifications_with_spacing(
    reminders: Vec<Reminder>,
    profiles: Vec<Profile>,
    spacing_rules: Vec<SpacingRule>,
    now: i64,
    zone_id: String,
    answered: Vec<FfiOccurrenceKey>,
    takings: HashMap<String, Vec<i64>>,
) -> Result<Vec<NotificationSpec>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    let set = keys_set(answered);
    Ok(crate::notifications::desired_notifications_with_spacing(
        &reminders,
        &profiles,
        &spacing_rules,
        now,
        &tz,
        &set,
        &takings,
    ))
}

#[uniffi::export]
pub fn due_while_away(
    reminders: Vec<Reminder>,
    now: i64,
    handled: Vec<FfiOccurrenceKey>,
    zone_id: String,
) -> Result<Vec<NotificationSpec>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    let set = keys_set(handled);
    Ok(crate::notifications::due_while_away(
        &reminders, now, &set, &tz,
    ))
}

#[uniffi::export]
pub fn due_while_away_with_spacing(
    reminders: Vec<Reminder>,
    spacing_rules: Vec<SpacingRule>,
    now: i64,
    handled: Vec<FfiOccurrenceKey>,
    zone_id: String,
) -> Result<Vec<NotificationSpec>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    let set = keys_set(handled);
    Ok(crate::notifications::due_while_away_with_spacing(
        &reminders,
        &spacing_rules,
        now,
        &set,
        &tz,
    ))
}

#[uniffi::export]
pub fn plan_reschedule(
    desired: Vec<NotificationSpec>,
    armed: Vec<ArmedNotification>,
    exact_allowed: bool,
    rearm: Vec<Tier>,
) -> ReschedulePlan {
    let set: HashSet<Tier> = rearm.into_iter().collect();
    crate::notifications::plan_reschedule(&desired, &armed, exact_allowed, &set)
}

#[uniffi::export]
pub fn rearm_cause_of(action: Option<String>) -> Option<RearmCause> {
    crate::notifications::rearm_cause_of(action.as_deref())
}

#[uniffi::export]
pub fn tiers_to_rearm(cause: RearmCause) -> Vec<Tier> {
    let mut tiers: Vec<Tier> = crate::notifications::tiers_to_rearm(cause)
        .into_iter()
        .collect();
    tiers.sort();
    tiers
}

#[uniffi::export]
pub fn snoozes_to_rearm(
    stored: Vec<NotificationSpec>,
    cause: RearmCause,
    now: i64,
) -> Vec<NotificationSpec> {
    crate::notifications::snoozes_to_rearm(&stored, cause, now)
}

#[uniffi::export]
pub fn answer_route_constant() -> String {
    ANSWER_ROUTE.to_string()
}

#[uniffi::export]
pub fn answer_route(target: TapTarget) -> String {
    crate::notifications::answer_route(&target)
}

#[uniffi::export]
pub fn resolve_tap(
    is_press: bool,
    action: Option<String>,
    reminder_id: Option<String>,
    medication_id: Option<String>,
    scheduled_time: Option<String>,
) -> TapOutcome {
    crate::notifications::resolve_tap(
        is_press,
        action.as_deref(),
        reminder_id.as_deref(),
        medication_id.as_deref(),
        scheduled_time.as_deref(),
    )
}

#[uniffi::export]
pub fn tap_outcome_log_line(outcome: TapOutcome) -> String {
    outcome.log_line()
}

// ---- notifications / nag --------------------------------------------------------------------

fn statuses_map(entries: Vec<FfiOccurrenceStatus>) -> HashMap<(String, i64), InstanceStatus> {
    entries
        .into_iter()
        .map(|entry| ((entry.reminder_id, entry.scheduled_time), entry.status))
        .collect()
}

#[uniffi::export]
pub fn nag_id_prefix() -> String {
    NAG_ID_PREFIX.to_string()
}

#[uniffi::export]
pub fn default_nag_policy() -> NagPolicy {
    crate::notifications::default_nag_policy()
}

#[uniffi::export]
pub fn nag_notification_id(reminder_id: String, scheduled_time: i64, index: i32) -> String {
    crate::notifications::nag_notification_id(&reminder_id, scheduled_time, index)
}

#[uniffi::export]
pub fn parse_nag_notification_id(id: String) -> Option<ParsedNagId> {
    crate::notifications::parse_nag_notification_id(&id)
}

#[uniffi::export]
pub fn is_nag_notification_id(id: String) -> bool {
    crate::notifications::is_nag_notification_id(&id)
}

#[uniffi::export]
pub fn is_nag_for_occurrence(id: String, reminder_id: String, scheduled_time: i64) -> bool {
    crate::notifications::is_nag_for_occurrence(&id, &reminder_id, scheduled_time)
}

#[uniffi::export]
pub fn nag_plan_slots(
    occurrence: ScheduledOccurrence,
    status: Option<InstanceStatus>,
    tier: Tier,
    now: i64,
    policy: NagPolicy,
) -> Vec<NagSlot> {
    crate::notifications::nag_plan_slots(&occurrence, status, tier, now, &policy)
}

#[uniffi::export]
pub fn nag_plan(
    occurrence: ScheduledOccurrence,
    status: Option<InstanceStatus>,
    tier: Tier,
    now: i64,
    policy: NagPolicy,
) -> Vec<i64> {
    crate::notifications::nag_plan(&occurrence, status, tier, now, &policy)
}

#[uniffi::export]
pub fn nag_spec(base: NotificationSpec, fire_at: i64, index: i32, total: i32) -> NotificationSpec {
    crate::notifications::nag_spec(&base, fire_at, index, total)
}

#[uniffi::export]
pub fn expand_horizon_nags(
    horizon_specs: Vec<NotificationSpec>,
    statuses: Vec<FfiOccurrenceStatus>,
    now: i64,
    policy: NagPolicy,
) -> Vec<NotificationSpec> {
    let map = statuses_map(statuses);
    crate::notifications::expand_horizon_nags(&horizon_specs, &map, now, &policy)
}

#[uniffi::export]
pub fn with_horizon_nags(
    horizon_specs: Vec<NotificationSpec>,
    statuses: Vec<FfiOccurrenceStatus>,
    now: i64,
    policy: NagPolicy,
) -> Vec<NotificationSpec> {
    let map = statuses_map(statuses);
    crate::notifications::with_horizon_nags(&horizon_specs, &map, now, &policy)
}

// ---- barcode / NDC --------------------------------------------------------------------------

#[uniffi::export]
pub fn parse_ndc_barcode(raw: String) -> NdcParseResult {
    crate::barcode::parse_ndc_barcode(&raw)
}

#[uniffi::export]
pub fn format_ndc11(ndc11: String) -> Option<String> {
    crate::barcode::format_ndc11(&ndc11)
}

#[uniffi::export]
pub fn validate_gs1_check_digit(digits: String) -> bool {
    crate::barcode::validate_gs1_check_digit(&digits)
}

// ---- template -------------------------------------------------------------------------------

#[uniffi::export]
pub fn validate_template(template: Template) -> Result<(), TaskRxCoreError> {
    crate::template::validate_template(&template)
        .map_err(|detail| TaskRxCoreError::InvalidArgument { detail })
}

#[uniffi::export]
pub fn template_from_reminder(
    reminder: Reminder,
    id: String,
    rxcui: Option<String>,
    now_ms: i64,
) -> Template {
    crate::template::template_from_reminder(&reminder, &id, rxcui.as_deref(), now_ms)
}

#[uniffi::export]
pub fn template_to_draft(template: Template) -> TemplateDraft {
    crate::template::template_to_draft(&template)
}

#[uniffi::export]
pub fn template_to_reminder_draft(template: Template) -> ReminderDraft {
    crate::template::template_to_reminder_draft(&template)
}

// ---- parser ---------------------------------------------------------------------------------

#[uniffi::export]
pub fn js_trim(value: String) -> String {
    crate::parser::js_trim(&value).to_string()
}

#[uniffi::export]
pub fn read_phrase(phrase: String, now: i64) -> PhraseReading {
    crate::parser::read_phrase(&phrase, now)
}

#[uniffi::export]
pub fn with_kind(draft: ReminderDraft, kind: ReminderKind) -> ReminderDraft {
    crate::parser::with_kind(&draft, kind)
}

#[uniffi::export]
pub fn with_name(draft: ReminderDraft, name: String) -> ReminderDraft {
    crate::parser::with_name(&draft, &name)
}

#[uniffi::export]
pub fn is_savable_draft(draft: ReminderDraft) -> bool {
    crate::parser::is_savable_draft(&draft)
}

#[uniffi::export]
pub fn is_well_formed_schedule(schedule: ScheduleTimes) -> bool {
    crate::parser::is_well_formed_schedule(&schedule)
}

#[uniffi::export]
pub fn parse_reminder(input: String, options: ParseReminderOptions) -> ReminderParseResult {
    crate::parser::parse_reminder(&input, &options)
}

#[uniffi::export]
pub fn is_grammar_token(token: String) -> bool {
    crate::parser::is_grammar_token(&token)
}

#[uniffi::export]
pub fn parse_schedule_grammar(input: Option<String>) -> ScheduleParseResult {
    crate::parser::parse_schedule_grammar(input.as_deref())
}

// ---- refill ---------------------------------------------------------------------------------

#[uniffi::export]
pub fn default_refill_days() -> i32 {
    DEFAULT_REFILL_REMINDER_DAYS
}

#[uniffi::export]
pub fn default_pills_per_dose() -> f64 {
    DEFAULT_PILLS_PER_DOSE
}

#[uniffi::export]
pub fn unprojectable_reason_wire(reason: UnprojectableReason) -> String {
    reason.wire().to_string()
}

#[uniffi::export]
pub fn project_refill(
    reminder: Reminder,
    now: i64,
    zone_id: String,
) -> Result<FfiRefillProjection, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(match crate::refill::project_refill(&reminder, now, &tz) {
        RefillProjection::Unprojectable(reason) => FfiRefillProjection::Unprojectable { reason },
        RefillProjection::Outlook {
            occurrences_remaining,
            runs_out_at,
            days_remaining,
            warning_window_days,
            needs_refill,
        } => FfiRefillProjection::Outlook {
            occurrences_remaining,
            runs_out_at,
            days_remaining,
            warning_window_days,
            needs_refill,
        },
    })
}

#[uniffi::export]
pub fn project_supply_needed(
    reminders: Vec<Reminder>,
    from_ms: i64,
    to_ms: i64,
    zone_id: String,
) -> Result<Vec<SupplyNeed>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::refill::project_supply_needed(
        &reminders, from_ms, to_ms, &tz,
    ))
}

#[uniffi::export]
pub fn refill_reminder_name(medication: Reminder) -> String {
    crate::refill::refill_reminder_name(&medication)
}

#[uniffi::export]
pub fn plan_refill(
    medication: Reminder,
    refill_reminder_id: String,
    now: i64,
    zone_id: String,
) -> Result<RefillDecision, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::refill::plan_refill(
        &medication,
        &crate::refill::PlanRefillOptions {
            refill_reminder_id,
            now,
            zone: &tz,
        },
    ))
}

#[uniffi::export]
pub fn reconcile_refills(
    medications: Vec<Reminder>,
    standing: Vec<Reminder>,
    now: i64,
    id_generator: Box<dyn FfiIdGenerator>,
    zone_id: String,
) -> Result<RefillReconciliation, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::refill::reconcile_refills(
        crate::refill::ReconcileRefillsInput {
            medications: &medications,
            standing: &standing,
            now,
            mint_id: || id_generator.next_id(),
            zone: &tz,
        },
    ))
}

#[uniffi::export]
pub fn supply_after_dose(
    kind: ReminderKind,
    from: Option<InstanceStatus>,
    to: InstanceStatus,
    pills_remaining: Option<f64>,
    pills_per_dose: Option<f64>,
) -> Option<f64> {
    crate::refill::supply_after_dose(kind, from, to, pills_remaining, pills_per_dose)
}

#[uniffi::export]
pub fn supply_after_refill(
    kind: ReminderKind,
    pills_remaining: Option<f64>,
    added: f64,
) -> Option<f64> {
    crate::refill::supply_after_refill(kind, pills_remaining, added)
}

// ---- schedule -------------------------------------------------------------------------------

#[uniffi::export]
pub fn is_valid_timezone(zone_id: String) -> bool {
    crate::time::resolve_zone(&zone_id).is_some()
}

#[uniffi::export]
pub fn effective_zone_id(
    reminder: Reminder,
    device_zone_id: String,
) -> Result<String, TaskRxCoreError> {
    let _ = resolve_tz(&device_zone_id)?;
    match &reminder.timezone_policy {
        TimezonePolicy::FollowLocalClock => Ok(device_zone_id),
        TimezonePolicy::FixedZone { zone_id } => {
            let trimmed = zone_id.trim();
            if crate::time::resolve_zone(trimmed).is_some() {
                Ok(trimmed.to_string())
            } else {
                Ok(device_zone_id)
            }
        }
    }
}

#[uniffi::export]
pub fn next_occurrences(
    reminder: Reminder,
    from_ms: i64,
    count: i64,
    zone_id: String,
) -> Result<Vec<ScheduledOccurrence>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    crate::schedule::next_occurrences(&reminder, from_ms, count, &tz).map_err(|e| {
        TaskRxCoreError::InvalidArgument {
            detail: e.0,
        }
    })
}

#[uniffi::export]
pub fn latest_occurrence_before(
    reminder: Reminder,
    now: i64,
    zone_id: String,
) -> Result<Option<ScheduledOccurrence>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::schedule::latest_occurrence_before(
        &reminder, now, &tz,
    ))
}

#[uniffi::export]
pub fn scheduled_dose_units_at(
    reminder: Reminder,
    scheduled_time: i64,
    zone_id: String,
) -> Result<Option<f64>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::schedule::scheduled_dose_units_at(
        &reminder,
        scheduled_time,
        &tz,
    ))
}

#[uniffi::export]
pub fn select_medication_horizon(
    reminders: Vec<Reminder>,
    from_ms: i64,
    max_total: i64,
    zone_id: String,
) -> Result<Vec<ScheduledOccurrence>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::schedule::select_medication_horizon(
        &reminders, from_ms, max_total, &tz,
    ))
}

#[uniffi::export]
pub fn select_task_horizon(
    reminders: Vec<Reminder>,
    from_ms: i64,
    max_total: i64,
    zone_id: String,
) -> Result<Vec<ScheduledOccurrence>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::schedule::select_task_horizon(
        &reminders, from_ms, max_total, &tz,
    ))
}

// ---- snooze ---------------------------------------------------------------------------------

#[uniffi::export]
pub fn snooze_choices_minutes() -> Vec<i32> {
    SNOOZE_CHOICES_MINUTES.to_vec()
}

#[uniffi::export]
pub fn default_snooze_minutes() -> i32 {
    DEFAULT_SNOOZE_MINUTES
}

#[uniffi::export]
pub fn snooze_minutes_or_default(stored: Option<i32>) -> i32 {
    crate::snooze::snooze_minutes_or_default(stored)
}

#[uniffi::export]
pub fn snooze_until(now: i64, minutes: i32) -> i64 {
    crate::snooze::snooze_until(now, minutes)
}

#[uniffi::export]
pub fn reschedule_instant(
    now: i64,
    hour: i64,
    minute: i64,
    zone_id: String,
) -> Result<Option<i64>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::snooze::reschedule_instant(now, hour, minute, &tz))
}

#[uniffi::export]
pub fn can_pick_a_time_today(now: i64, zone_id: String) -> Result<bool, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::snooze::can_pick_a_time_today(now, &tz))
}

// ---- sweep ----------------------------------------------------------------------------------

#[uniffi::export]
pub fn grace_period_ms() -> i64 {
    GRACE_PERIOD_MS
}

#[uniffi::export]
pub fn sweep_lookback_ms() -> i64 {
    SWEEP_LOOKBACK_MS
}

#[uniffi::export]
pub fn max_missed_per_reminder() -> i64 {
    MAX_MISSED_PER_REMINDER
}

#[uniffi::export]
pub fn snooze_ran_out(instance: ReminderInstance, now: i64, grace_period_ms: i64) -> bool {
    crate::sweep::snooze_ran_out(&instance, now, grace_period_ms)
}

#[uniffi::export]
pub fn plan_missed_sweep(
    reminders: Vec<Reminder>,
    instances: Vec<ReminderInstance>,
    now: i64,
    grace_period_ms: i64,
    lookback_ms: i64,
    zone_id: String,
) -> Result<Vec<MissedVerdict>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::sweep::plan_missed_sweep(&PlanMissedSweepInput {
        reminders: &reminders,
        instances: &instances,
        now,
        grace_period_ms,
        lookback_ms,
        zone: &tz,
    }))
}

// ---- sync -----------------------------------------------------------------------------------

#[uniffi::export]
pub fn sync_badge(
    signed_in: bool,
    connected: Option<bool>,
    worker: SyncWorkerStatus,
    has_pending: bool,
    has_stuck: bool,
) -> SyncBadge {
    crate::sync::sync_badge(signed_in, connected, worker, has_pending, has_stuck)
}

#[uniffi::export]
pub fn should_apply_remote_timestamped(
    local: Option<ConflictTimestamp>,
    remote: ConflictTimestamp,
    local_has_unpushed_change: bool,
) -> bool {
    crate::sync::should_apply_remote_reminder(local.as_ref(), &remote, local_has_unpushed_change)
}

#[uniffi::export]
pub fn should_apply_remote_reminder_instance(
    local: Option<ConflictInstanceFields>,
    remote: ConflictInstanceFields,
    local_has_unpushed_change: bool,
) -> bool {
    crate::sync::should_apply_remote_reminder_instance(
        local.as_ref(),
        &remote,
        local_has_unpushed_change,
    )
}

#[uniffi::export]
pub fn max_attempts() -> i32 {
    MAX_ATTEMPTS
}

#[uniffi::export]
pub fn backoff_base_ms() -> i64 {
    BACKOFF_BASE_MS
}

#[uniffi::export]
pub fn backoff_max_ms() -> i64 {
    BACKOFF_MAX_MS
}

#[uniffi::export]
pub fn backoff_millis(attempts: i32) -> i64 {
    crate::sync::backoff_millis(attempts)
}

#[uniffi::export]
pub fn is_dead_letter_due(attempts_before: i32) -> bool {
    crate::sync::is_dead_letter_due(attempts_before)
}

#[uniffi::export]
pub fn queue_phase(dead_letter: bool) -> QueuePhase {
    crate::sync::queue_phase(dead_letter)
}

#[uniffi::export]
pub fn after_failure(attempts_before: i32) -> QueueFailureOutcome {
    crate::sync::after_failure(attempts_before)
}

#[uniffi::export]
pub fn schedule_to_event_json(schedule: ScheduleTimes) -> Result<String, TaskRxCoreError> {
    serde_json::to_string(&schedule).map_err(|e| TaskRxCoreError::InvalidJson {
        detail: e.to_string(),
    })
}

// ---- tasks ----------------------------------------------------------------------------------

#[uniffi::export]
pub fn task_window_max_occurrences() -> i64 {
    TASK_WINDOW_MAX_OCCURRENCES
}

#[uniffi::export]
pub fn section_tasks(
    rows: Vec<TimelineRow>,
    now: i64,
    zone_id: String,
) -> Result<TaskSections, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::tasks::section_tasks(&rows, now, &tz))
}

#[uniffi::export]
pub fn task_window(now: i64, zone_id: String) -> Result<TimelineWindow, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::tasks::task_window(now, &tz))
}

#[uniffi::export]
pub fn assemble_tasks_tab(
    reminders: Vec<Reminder>,
    instances: Vec<ReminderInstance>,
    older_instances: Vec<ReminderInstance>,
    now: i64,
    zone_id: String,
) -> Result<TaskSections, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::tasks::assemble_tasks_tab(&TasksTabInput {
        reminders: &reminders,
        instances: &instances,
        older_instances: &older_instances,
        now,
        zone: &tz,
    }))
}

#[uniffi::export]
pub fn plan_task_reschedule(
    reminder: Reminder,
    scheduled_time: i64,
    target: i64,
    now: i64,
    instances: Vec<ReminderInstance>,
    grace_period_ms: i64,
) -> TaskRescheduleOutcome {
    crate::tasks::plan_task_reschedule(
        &reminder,
        scheduled_time,
        target,
        now,
        &instances,
        grace_period_ms,
    )
}

#[uniffi::export]
pub fn tomorrow_at_same_time(
    reference_moment: i64,
    now: i64,
    zone_id: String,
) -> Result<i64, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::tasks::tomorrow_at_same_time(
        reference_moment,
        now,
        &tz,
    ))
}

#[uniffi::export]
pub fn plus_days_at_same_time(
    reference_moment: i64,
    days: i64,
    zone_id: String,
) -> Result<i64, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::tasks::plus_days_at_same_time(
        reference_moment,
        days,
        &tz,
    ))
}

// ---- time -----------------------------------------------------------------------------------

#[uniffi::export]
pub fn local_date_parts(ms: i64, zone_id: String) -> Result<FfiLocalDate, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(from_date(crate::time::local_date(ms, &tz)))
}

#[uniffi::export]
pub fn instant_at_parts(
    date: FfiLocalDate,
    hour: i32,
    minute: i32,
    second: i32,
    millisecond: i32,
    zone_id: String,
) -> Result<i64, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    let d = to_date(date)?;
    let h = i8::try_from(hour).map_err(|_| TaskRxCoreError::InvalidArgument {
        detail: format!("Hour out of range: {hour}"),
    })?;
    let min = i8::try_from(minute).map_err(|_| TaskRxCoreError::InvalidArgument {
        detail: format!("Minute out of range: {minute}"),
    })?;
    let sec = i8::try_from(second).map_err(|_| TaskRxCoreError::InvalidArgument {
        detail: format!("Second out of range: {second}"),
    })?;
    if !(0..=23).contains(&h) || !(0..=59).contains(&min) || !(0..=59).contains(&sec) || !(0..=999).contains(&millisecond) {
        return Err(TaskRxCoreError::InvalidArgument {
            detail: format!("Invalid time parts: {hour}:{minute}:{second}.{millisecond}"),
        });
    }
    Ok(crate::time::instant_at(d, h, min, sec, millisecond, &tz))
}

#[uniffi::export]
pub fn local_day_bounds(
    now: i64,
    offset_days: i32,
    zone_id: String,
) -> Result<LocalDayBounds, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::time::local_day_bounds(now, offset_days, &tz))
}

#[uniffi::export]
pub fn local_calendar_days_between(
    from_ms: i64,
    to_ms: i64,
    zone_id: String,
) -> Result<i32, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::time::local_calendar_days_between(
        from_ms, to_ms, &tz,
    ))
}

#[uniffi::export]
pub fn at_clock_time_on_day_of(
    day_ms: i64,
    hour: i32,
    minute: i32,
    zone_id: String,
) -> Result<i64, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    let t = to_time(FfiLocalTime { hour, minute })?;
    Ok(crate::time::at_clock_time_on_day_of(
        day_ms,
        t.hour(),
        t.minute(),
        &tz,
    ))
}

#[uniffi::export]
pub fn taken_at_or_null(
    scheduled_time: i64,
    hour: i32,
    minute: i32,
    now: i64,
    zone_id: String,
) -> Result<Option<i64>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    let t = to_time(FfiLocalTime { hour, minute })?;
    Ok(crate::time::taken_at_or_null(
        scheduled_time,
        t.hour(),
        t.minute(),
        now,
        &tz,
    ))
}

// ---- timeline -------------------------------------------------------------------------------

#[uniffi::export]
pub fn default_max_occurrences_per_reminder() -> i64 {
    DEFAULT_MAX_OCCURRENCES_PER_REMINDER
}

#[uniffi::export]
pub fn timeline_row_key(reminder_id: String, scheduled_time: i64) -> String {
    crate::timeline::timeline_row_key(&reminder_id, scheduled_time)
}

#[uniffi::export]
pub fn project_timeline(
    reminders: Vec<Reminder>,
    instances: Vec<ReminderInstance>,
    window: TimelineWindow,
    now: i64,
    zone_id: String,
    max_occurrences_per_reminder: i64,
) -> Result<Vec<TimelineRow>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::timeline::project_timeline(&ProjectTimelineInput {
        reminders: &reminders,
        instances: &instances,
        window,
        now,
        zone: &tz,
        max_occurrences_per_reminder,
    }))
}

// ---- undo -----------------------------------------------------------------------------------

#[uniffi::export]
pub fn undo_verdict_wire(verdict: UndoVerdict) -> String {
    verdict.wire().to_string()
}

#[uniffi::export]
pub fn is_scheduled_occurrence(
    reminder: Reminder,
    scheduled_time: i64,
    zone_id: String,
) -> Result<bool, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::undo::is_scheduled_occurrence(
        &reminder,
        scheduled_time,
        &tz,
    ))
}

#[uniffi::export]
pub fn undo_verdict(
    status: InstanceStatus,
    reminder: Reminder,
    scheduled_time: i64,
    other_open_at_moment: bool,
    zone_id: String,
) -> Result<UndoVerdict, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::undo::undo_verdict(
        status,
        &reminder,
        scheduled_time,
        other_open_at_moment,
        &tz,
    ))
}

#[uniffi::export]
pub fn undo_will_be_missed(scheduled_time: i64, now: i64, grace_period_ms: i64) -> bool {
    crate::undo::undo_will_be_missed(scheduled_time, now, grace_period_ms)
}

#[uniffi::export]
pub fn undoable_instance_ids(
    rows: Vec<TimelineRow>,
    reminders: Vec<Reminder>,
    zone_id: String,
) -> Result<Vec<String>, TaskRxCoreError> {
    let tz = resolve_tz(&zone_id)?;
    Ok(crate::undo::undoable_instance_ids(&rows, &reminders, &tz)
        .into_iter()
        .collect())
}

// ---- events (E2EE HLC SQLite store) ---------------------------------------------------------

fn event_err_to_ffi(err: EventError) -> TaskRxCoreError {
    match err {
        EventError::InvalidArgument(detail) | EventError::InvalidRecoveryKey(detail) => {
            TaskRxCoreError::InvalidArgument { detail }
        }
        EventError::Json(detail) => TaskRxCoreError::InvalidJson { detail },
        EventError::Crypto(detail)
        | EventError::Sqlite(detail)
        | EventError::NotFound(detail)
        | EventError::InvalidState(detail) => TaskRxCoreError::Rejected { detail },
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FfiAnswerOccurrenceInput {
    pub instance_id: String,
    pub reminder_id: String,
    pub user_id: String,
    pub reminder_kind: ReminderKind,
    pub scheduled_time: i64,
    pub status: InstanceStatus,
    pub completed_at: Option<i64>,
    pub snoozed_until: Option<i64>,
    pub snooze_count_delta: i32,
    pub notes: Option<String>,
    pub units_consumed: Option<f64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum FfiPushAckInput {
    Ack(PushAck),
    Id(String),
}

#[uniffi::export]
pub fn generate_recovery_key() -> String {
    crate::events::generate_recovery_key()
}

#[uniffi::export]
pub fn validate_recovery_key(recovery_key: String) -> bool {
    crate::events::validate_recovery_key(&recovery_key)
}

#[uniffi::export]
pub fn mailbox_pubkey_for_recovery_key(recovery_key: String) -> Result<String, TaskRxCoreError> {
    crate::events::mailbox_pubkey_for_recovery_key(&recovery_key).map_err(event_err_to_ffi)
}

#[uniffi::export]
pub fn seal_notice_envelope_json(
    recipient_pubkey_b64: String,
    event_id: String,
    hlc_wall_ms: i64,
    hlc_counter: i64,
    device_id: String,
    domain_event_json: String,
) -> Result<String, TaskRxCoreError> {
    let counter = u32::try_from(hlc_counter).map_err(|_| TaskRxCoreError::InvalidArgument {
        detail: format!("HLC counter out of range: {hlc_counter}"),
    })?;
    let event: DomainEvent = serde_json::from_str(&domain_event_json).map_err(|e| {
        TaskRxCoreError::InvalidJson {
            detail: e.to_string(),
        }
    })?;
    let hlc = Hlc {
        wall_ms: hlc_wall_ms,
        counter,
        device_id,
    };
    let wire = crate::events::seal_notice_envelope(&recipient_pubkey_b64, &event_id, &hlc, &event)
        .map_err(event_err_to_ffi)?;
    serde_json::to_string(&wire).map_err(|e| TaskRxCoreError::InvalidJson {
        detail: e.to_string(),
    })
}

#[derive(uniffi::Object)]
pub struct FfiEventStore {
    inner: EventStore,
}

#[uniffi::export]
impl FfiEventStore {
    #[uniffi::constructor]
    pub fn open(
        path: String,
        recovery_key: String,
        device_id: String,
    ) -> Result<Arc<Self>, TaskRxCoreError> {
        let key = MasterKey::from_recovery_key(&recovery_key).map_err(event_err_to_ffi)?;
        let store = EventStore::open(path, key, device_id).map_err(event_err_to_ffi)?;
        Ok(Arc::new(Self { inner: store }))
    }

    #[uniffi::constructor]
    pub fn open_in_memory(
        recovery_key: String,
        device_id: String,
    ) -> Result<Arc<Self>, TaskRxCoreError> {
        let key = MasterKey::from_recovery_key(&recovery_key).map_err(event_err_to_ffi)?;
        let store = EventStore::open_in_memory(key, device_id).map_err(event_err_to_ffi)?;
        Ok(Arc::new(Self { inner: store }))
    }

    pub fn mailbox_pubkey_base64(&self) -> Result<String, TaskRxCoreError> {
        self.inner.mailbox_pubkey_base64().map_err(event_err_to_ffi)
    }

    pub fn append_events_json(
        &self,
        events_json: String,
        now_ms: i64,
    ) -> Result<String, TaskRxCoreError> {
        let events: Vec<DomainEvent> = serde_json::from_str(&events_json).map_err(|e| {
            TaskRxCoreError::InvalidJson {
                detail: e.to_string(),
            }
        })?;
        let wires = self
            .inner
            .append_local_batch(events, now_ms)
            .map_err(event_err_to_ffi)?;
        serde_json::to_string(&wires).map_err(|e| TaskRxCoreError::InvalidJson {
            detail: e.to_string(),
        })
    }

    pub fn create_reminder(
        &self,
        reminder: Reminder,
        rxcui: Option<String>,
        now_ms: i64,
    ) -> Result<String, TaskRxCoreError> {
        let wire = self
            .inner
            .append_local(
                DomainEvent::ReminderCreated {
                    reminder_id: reminder.id,
                    user_id: reminder.user_id,
                    profile_id: crate::domain::normalize_profile_id(Some(&reminder.profile_id)),
                    kind: reminder.kind,
                    name: reminder.name,
                    rxcui,
                    dosage: reminder.dosage,
                    instructions: reminder.instructions,
                    schedule: reminder.schedule,
                    timezone_policy: reminder.timezone_policy,
                    priority: reminder.priority,
                    tags: reminder.tags,
                    pills_remaining: reminder.pills_remaining,
                    pills_per_dose: reminder.pills_per_dose,
                    refill_reminder_days: reminder.refill_reminder_days,
                    caregiver_ids: reminder.caregiver_ids,
                    active: reminder.active,
                    pauses: reminder.pauses,
                    overrides: reminder.overrides,
                    notice_rules: reminder.notice_rules,
                    created_at: reminder.created_at,
                    updated_at: reminder.updated_at,
                },
                now_ms,
            )
            .map_err(event_err_to_ffi)?;
        Ok(wire.event_id)
    }

    pub fn update_reminder_patch_json(
        &self,
        reminder_id: String,
        patch_json: String,
        updated_at: i64,
        now_ms: i64,
    ) -> Result<String, TaskRxCoreError> {
        let patch: ReminderEventPatch = serde_json::from_str(&patch_json).map_err(|e| {
            TaskRxCoreError::InvalidJson {
                detail: e.to_string(),
            }
        })?;
        let wire = self
            .inner
            .append_local(
                DomainEvent::ReminderFieldUpdated {
                    reminder_id,
                    patch,
                    updated_at,
                },
                now_ms,
            )
            .map_err(event_err_to_ffi)?;
        Ok(wire.event_id)
    }

    pub fn set_supply(
        &self,
        reminder_id: String,
        pills_remaining: Option<f64>,
        updated_at: i64,
        now_ms: i64,
    ) -> Result<String, TaskRxCoreError> {
        let wire = self
            .inner
            .append_local(
                DomainEvent::SupplySet {
                    reminder_id,
                    pills_remaining,
                    updated_at,
                },
                now_ms,
            )
            .map_err(event_err_to_ffi)?;
        Ok(wire.event_id)
    }

    pub fn answer_occurrence(
        &self,
        input: FfiAnswerOccurrenceInput,
        now_ms: i64,
    ) -> Result<String, TaskRxCoreError> {
        let wire = self
            .inner
            .answer_occurrence(
                AnswerOccurrenceInput {
                    instance_id: input.instance_id,
                    reminder_id: input.reminder_id,
                    user_id: input.user_id,
                    reminder_kind: input.reminder_kind,
                    scheduled_time: input.scheduled_time,
                    status: input.status,
                    completed_at: input.completed_at,
                    snoozed_until: input.snoozed_until,
                    snooze_count_delta: input.snooze_count_delta,
                    notes: input.notes,
                    units_consumed: input.units_consumed,
                    created_at: input.created_at,
                    updated_at: input.updated_at,
                },
                now_ms,
            )
            .map_err(event_err_to_ffi)?;
        Ok(wire.event_id)
    }

    pub fn reopen_occurrence(
        &self,
        instance_id: String,
        updated_at: i64,
        now_ms: i64,
    ) -> Result<String, TaskRxCoreError> {
        let wire = self
            .inner
            .reopen_occurrence(&instance_id, updated_at, now_ms)
            .map_err(event_err_to_ffi)?;
        Ok(wire.event_id)
    }

    pub fn record_notice(
        &self,
        notice: Notice,
        now_ms: i64,
    ) -> Result<String, TaskRxCoreError> {
        let wire = self
            .inner
            .append_local(
                DomainEvent::NoticeRecorded {
                    notice_id: notice.id,
                    user_id: notice.user_id,
                    source_kind: notice.source_kind,
                    source_value: notice.source_value,
                    title: notice.title,
                    sentence: notice.sentence,
                    received_at: notice.received_at,
                    external_id: notice.external_id,
                    resolution: notice.resolution,
                    resolved_at: notice.resolved_at,
                    created_at: notice.created_at,
                    updated_at: notice.updated_at,
                },
                now_ms,
            )
            .map_err(event_err_to_ffi)?;
        Ok(wire.event_id)
    }

    pub fn resolve_notice(
        &self,
        notice_id: String,
        resolution: NoticeResolution,
        resolved_at: Option<i64>,
        updated_at: i64,
        now_ms: i64,
    ) -> Result<String, TaskRxCoreError> {
        let wire = self
            .inner
            .append_local(
                DomainEvent::NoticeResolved {
                    notice_id,
                    resolution,
                    resolved_at,
                    updated_at,
                },
                now_ms,
            )
            .map_err(event_err_to_ffi)?;
        Ok(wire.event_id)
    }

    pub fn delete_notice(
        &self,
        notice_id: String,
        deleted_at: i64,
        now_ms: i64,
    ) -> Result<String, TaskRxCoreError> {
        let wire = self
            .inner
            .append_local(
                DomainEvent::NoticeDeleted {
                    notice_id,
                    deleted_at,
                },
                now_ms,
            )
            .map_err(event_err_to_ffi)?;
        Ok(wire.event_id)
    }

    pub fn upsert_watch_source(
        &self,
        source: WatchedSource,
        now_ms: i64,
    ) -> Result<String, TaskRxCoreError> {
        let wire = self
            .inner
            .append_local(
                DomainEvent::WatchedSourceUpserted {
                    source_id: source.id,
                    user_id: source.user_id,
                    kind: source.kind,
                    value: source.value,
                    label: source.label,
                    created_at: source.created_at,
                    updated_at: source.updated_at,
                },
                now_ms,
            )
            .map_err(event_err_to_ffi)?;
        Ok(wire.event_id)
    }

    pub fn delete_watch_source(
        &self,
        source_id: String,
        deleted_at: i64,
        now_ms: i64,
    ) -> Result<String, TaskRxCoreError> {
        let wire = self
            .inner
            .append_local(
                DomainEvent::WatchedSourceDeleted {
                    source_id,
                    deleted_at,
                },
                now_ms,
            )
            .map_err(event_err_to_ffi)?;
        Ok(wire.event_id)
    }

    pub fn adopt_local_user(
        &self,
        from_user_id: String,
        to_user_id: String,
        now_ms: i64,
    ) -> Result<String, TaskRxCoreError> {
        let wire = self
            .inner
            .append_local(
                DomainEvent::LocalUserAdopted {
                    from_user_id,
                    to_user_id,
                },
                now_ms,
            )
            .map_err(event_err_to_ffi)?;
        Ok(wire.event_id)
    }

    pub fn ingest_remote_events_json(
        &self,
        wire_events_json: String,
    ) -> Result<IngestReport, TaskRxCoreError> {
        let wire_events: Vec<WireEvent> = serde_json::from_str(&wire_events_json).map_err(|e| {
            TaskRxCoreError::InvalidJson {
                detail: e.to_string(),
            }
        })?;
        self.inner
            .ingest_remote(&wire_events)
            .map_err(event_err_to_ffi)
    }

    pub fn pending_events_json(&self) -> Result<String, TaskRxCoreError> {
        let pending = self.inner.pending_events().map_err(event_err_to_ffi)?;
        serde_json::to_string(&pending).map_err(|e| TaskRxCoreError::InvalidJson {
            detail: e.to_string(),
        })
    }

    pub fn pending_count(&self) -> Result<i64, TaskRxCoreError> {
        let count = self.inner.pending_count().map_err(event_err_to_ffi)?;
        Ok(i64::try_from(count).unwrap_or(i64::MAX))
    }

    pub fn mark_pushed_json(&self, acks_json: String) -> Result<i64, TaskRxCoreError> {
        let inputs: Vec<FfiPushAckInput> = serde_json::from_str(&acks_json).map_err(|e| {
            TaskRxCoreError::InvalidJson {
                detail: e.to_string(),
            }
        })?;
        let acks: Vec<PushAck> = inputs
            .into_iter()
            .map(|item| match item {
                FfiPushAckInput::Ack(ack) => ack,
                FfiPushAckInput::Id(event_id) => PushAck {
                    event_id,
                    server_seq: None,
                },
            })
            .collect();
        let updated = self.inner.mark_pushed(&acks).map_err(event_err_to_ffi)?;
        Ok(i64::try_from(updated).unwrap_or(i64::MAX))
    }

    pub fn last_server_seq(&self) -> Result<Option<i64>, TaskRxCoreError> {
        self.inner.last_server_seq().map_err(event_err_to_ffi)
    }

    pub fn set_last_server_seq(&self, seq: i64) -> Result<(), TaskRxCoreError> {
        self.inner.set_last_server_seq(seq).map_err(event_err_to_ffi)
    }

    pub fn meta_get(&self, key: String) -> Result<Option<String>, TaskRxCoreError> {
        self.inner.meta_get(&key).map_err(event_err_to_ffi)
    }

    pub fn meta_set(&self, key: String, value: String) -> Result<(), TaskRxCoreError> {
        self.inner.meta_set(&key, &value).map_err(event_err_to_ffi)
    }

    pub fn import_legacy_snapshot_json(
        &self,
        snapshot_json: String,
        now_ms: i64,
    ) -> Result<ImportReport, TaskRxCoreError> {
        let snapshot: LegacySnapshot = serde_json::from_str(&snapshot_json).map_err(|e| {
            TaskRxCoreError::InvalidJson {
                detail: e.to_string(),
            }
        })?;
        self.inner
            .import_legacy_snapshot(&snapshot, now_ms)
            .map_err(event_err_to_ffi)
    }

    pub fn upsert_profile(
        &self,
        profile: Profile,
        now_ms: i64,
    ) -> Result<String, TaskRxCoreError> {
        let wire = self
            .inner
            .upsert_profile(&profile, now_ms)
            .map_err(event_err_to_ffi)?;
        Ok(wire.event_id)
    }

    pub fn archive_profile(
        &self,
        profile_id: String,
        archived_at: i64,
        now_ms: i64,
    ) -> Result<String, TaskRxCoreError> {
        let wire = self
            .inner
            .archive_profile(&profile_id, archived_at, now_ms)
            .map_err(event_err_to_ffi)?;
        Ok(wire.event_id)
    }

    pub fn list_profiles(
        &self,
        user_id: String,
        include_archived: bool,
    ) -> Result<Vec<Profile>, TaskRxCoreError> {
        self.inner
            .list_profiles(&user_id, include_archived)
            .map_err(event_err_to_ffi)
    }

    pub fn get_profile(
        &self,
        user_id: String,
        profile_id: String,
    ) -> Result<Option<Profile>, TaskRxCoreError> {
        self.inner
            .get_profile(&user_id, &profile_id)
            .map_err(event_err_to_ffi)
    }

    pub fn list_reminders(
        &self,
        user_id: String,
        kind: Option<ReminderKind>,
        include_inactive: bool,
    ) -> Result<Vec<Reminder>, TaskRxCoreError> {
        self.inner
            .list_reminders(&user_id, kind, include_inactive)
            .map_err(event_err_to_ffi)
    }

    pub fn list_reminders_for_profile(
        &self,
        user_id: String,
        profile_id: Option<String>,
        kind: Option<ReminderKind>,
        include_inactive: bool,
    ) -> Result<Vec<Reminder>, TaskRxCoreError> {
        self.inner
            .list_reminders_for_profile(&user_id, profile_id.as_deref(), kind, include_inactive)
            .map_err(event_err_to_ffi)
    }

    pub fn get_reminder(&self, id: String) -> Result<Option<Reminder>, TaskRxCoreError> {
        self.inner.get_reminder(&id).map_err(event_err_to_ffi)
    }

    pub fn get_reminder_rxcui(&self, id: String) -> Result<Option<String>, TaskRxCoreError> {
        self.inner.get_reminder_rxcui(&id).map_err(event_err_to_ffi)
    }

    pub fn list_instances(
        &self,
        user_id: String,
        reminder_id: Option<String>,
        reminder_kind: Option<ReminderKind>,
        since: Option<i64>,
        until: Option<i64>,
        status: Option<InstanceStatus>,
    ) -> Result<Vec<ReminderInstance>, TaskRxCoreError> {
        self.inner
            .list_instances(
                &user_id,
                reminder_id.as_deref(),
                reminder_kind,
                since,
                until,
                status,
            )
            .map_err(event_err_to_ffi)
    }

    pub fn get_instance(&self, id: String) -> Result<Option<ReminderInstance>, TaskRxCoreError> {
        self.inner.get_instance(&id).map_err(event_err_to_ffi)
    }

    pub fn all_instances_for_occurrence(
        &self,
        user_id: String,
        reminder_id: String,
        scheduled_time: i64,
    ) -> Result<Vec<ReminderInstance>, TaskRxCoreError> {
        self.inner
            .all_instances_for_occurrence(&user_id, &reminder_id, scheduled_time)
            .map_err(event_err_to_ffi)
    }

    pub fn pending_instances_through(
        &self,
        user_id: String,
        through: i64,
    ) -> Result<Vec<ReminderInstance>, TaskRxCoreError> {
        self.inner
            .pending_instances_through(&user_id, through)
            .map_err(event_err_to_ffi)
    }

    pub fn last_completed_for(
        &self,
        user_id: String,
        reminder_id: String,
    ) -> Result<Option<ReminderInstance>, TaskRxCoreError> {
        self.inner
            .last_completed_for(&user_id, &reminder_id)
            .map_err(event_err_to_ffi)
    }

    pub fn active_answer_event_ids(
        &self,
        instance_id: String,
    ) -> Result<Vec<String>, TaskRxCoreError> {
        self.inner
            .active_answer_event_ids(&instance_id)
            .map_err(event_err_to_ffi)
    }

    pub fn list_notices(
        &self,
        user_id: String,
        resolution: Option<NoticeResolution>,
    ) -> Result<Vec<Notice>, TaskRxCoreError> {
        self.inner
            .list_notices(&user_id, resolution)
            .map_err(event_err_to_ffi)
    }

    pub fn get_notice(&self, id: String) -> Result<Option<Notice>, TaskRxCoreError> {
        self.inner.get_notice(&id).map_err(event_err_to_ffi)
    }

    pub fn find_notice_by_external_id(
        &self,
        user_id: String,
        external_id: String,
    ) -> Result<Option<Notice>, TaskRxCoreError> {
        self.inner
            .find_notice_by_external_id(&user_id, &external_id)
            .map_err(event_err_to_ffi)
    }

    pub fn list_watch_sources(
        &self,
        user_id: String,
    ) -> Result<Vec<WatchedSource>, TaskRxCoreError> {
        self.inner
            .list_watch_sources(&user_id)
            .map_err(event_err_to_ffi)
    }

    pub fn get_watch_source(&self, id: String) -> Result<Option<WatchedSource>, TaskRxCoreError> {
        self.inner.get_watch_source(&id).map_err(event_err_to_ffi)
    }

    pub fn watched_emails(&self, user_id: String) -> Result<Vec<String>, TaskRxCoreError> {
        self.inner.watched_emails(&user_id).map_err(event_err_to_ffi)
    }

    pub fn upsert_spacing_rule(
        &self,
        rule: SpacingRule,
        now_ms: i64,
    ) -> Result<String, TaskRxCoreError> {
        let wire = self
            .inner
            .upsert_spacing_rule(&rule, now_ms)
            .map_err(event_err_to_ffi)?;
        Ok(wire.event_id)
    }

    pub fn delete_spacing_rule(
        &self,
        rule_id: String,
        deleted_at: i64,
        now_ms: i64,
    ) -> Result<String, TaskRxCoreError> {
        let wire = self
            .inner
            .delete_spacing_rule(&rule_id, deleted_at, now_ms)
            .map_err(event_err_to_ffi)?;
        Ok(wire.event_id)
    }

    pub fn list_spacing_rules(
        &self,
        user_id: String,
        profile_id: Option<String>,
        include_inactive: bool,
    ) -> Result<Vec<SpacingRule>, TaskRxCoreError> {
        self.inner
            .list_spacing_rules(&user_id, profile_id.as_deref(), include_inactive)
            .map_err(event_err_to_ffi)
    }

    pub fn get_spacing_rule(&self, id: String) -> Result<Option<SpacingRule>, TaskRxCoreError> {
        self.inner.get_spacing_rule(&id).map_err(event_err_to_ffi)
    }

    pub fn upsert_plan(&self, plan: Plan, now_ms: i64) -> Result<String, TaskRxCoreError> {
        let wire = self
            .inner
            .upsert_plan(&plan, now_ms)
            .map_err(event_err_to_ffi)?;
        Ok(wire.event_id)
    }

    pub fn delete_plan(
        &self,
        plan_id: String,
        deleted_at: i64,
        now_ms: i64,
    ) -> Result<String, TaskRxCoreError> {
        let wire = self
            .inner
            .delete_plan(&plan_id, deleted_at, now_ms)
            .map_err(event_err_to_ffi)?;
        Ok(wire.event_id)
    }

    pub fn list_plans(
        &self,
        user_id: String,
        profile_id: Option<String>,
        include_inactive: bool,
    ) -> Result<Vec<Plan>, TaskRxCoreError> {
        self.inner
            .list_plans(&user_id, profile_id.as_deref(), include_inactive)
            .map_err(event_err_to_ffi)
    }

    pub fn get_plan(&self, id: String) -> Result<Option<Plan>, TaskRxCoreError> {
        self.inner.get_plan(&id).map_err(event_err_to_ffi)
    }

    pub fn apply_plan_proposals(
        &self,
        proposals: Vec<PlanProposal>,
        updated_at: i64,
        now_ms: i64,
    ) -> Result<Vec<String>, TaskRxCoreError> {
        let wires = self
            .inner
            .apply_plan_proposals(&proposals, updated_at, now_ms)
            .map_err(event_err_to_ffi)?;
        Ok(wires.into_iter().map(|w| w.event_id).collect())
    }

    pub fn upsert_template(
        &self,
        template: Template,
        now_ms: i64,
    ) -> Result<String, TaskRxCoreError> {
        let wire = self
            .inner
            .upsert_template(&template, now_ms)
            .map_err(event_err_to_ffi)?;
        Ok(wire.event_id)
    }

    pub fn delete_template(
        &self,
        template_id: String,
        deleted_at: i64,
        now_ms: i64,
    ) -> Result<String, TaskRxCoreError> {
        let wire = self
            .inner
            .delete_template(&template_id, deleted_at, now_ms)
            .map_err(event_err_to_ffi)?;
        Ok(wire.event_id)
    }

    pub fn list_templates(
        &self,
        user_id: String,
        kind: Option<ReminderKind>,
    ) -> Result<Vec<Template>, TaskRxCoreError> {
        self.inner
            .list_templates(&user_id, kind)
            .map_err(event_err_to_ffi)
    }

    pub fn get_template(&self, id: String) -> Result<Option<Template>, TaskRxCoreError> {
        self.inner.get_template(&id).map_err(event_err_to_ffi)
    }
}

//! Full serialized snapshot of `UiState` for the Qt6/QML frontend.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::Serialize;
use taskrx_core::batch::{batch_slots_with_spacing, batch_text};
use taskrx_core::domain::{
    DEFAULT_PROFILE_ID, DEFAULT_PROFILE_NAME, InstanceStatus, PlanStepAction, ReminderAction,
    ReminderKind, ReminderPhase, ScheduleTimes, TimezonePolicy, is_appointment, normalize_profile_id,
    reminder_actions, reminder_phase_in_zone,
};
use taskrx_core::schedule::{effective_zone, scheduled_dose_units_at};
use taskrx_core::tasks::plus_days_at_same_time;
use taskrx_core::time::{local_date, resolve_zone};
use taskrx_core::timeline::TimelineRow;
use taskrx_desktop_service::data::Data;
use taskrx_desktop_service::screens::backlog::{BacklogEntry, backlog, just_recorded};
use taskrx_desktop_service::screens::catch_up::{CatchUpDay, catch_up, total};
use taskrx_desktop_service::screens::proposals::{
    NoticeView, PlanProposalsGroup, plan_proposals_for_profile, proposals,
};
use taskrx_desktop_service::screens::timing::{
    GapUnit, IntervalUnit, TimingForm, TimingKind, in_the_past, read_form,
};
use taskrx_desktop_service::screens::today::{AsNeeded, Row, Today};

use crate::state::{
    Phase, RemindersFilter, Screen, UiState, format_tags_text, has_appointment_tag, row_key,
};
use crate::words;

/// How far ahead of `now` a "due together" batch slot surfaces inline in the scheduled list.
/// Slots further out still appear as individual scheduled rows, without a premature batch card.
pub const BATCH_DUE_SOON_MS: i64 = 60 * 60 * 1_000;

#[derive(Debug, Serialize)]
pub struct AuthSnapshot {
    pub email: String,
    pub code: String,
    pub recovery_key: String,
    pub code_sent: bool,
    pub busy: bool,
    pub problem: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Snapshot {
    pub phase: &'static str,
    pub auth_error: Option<String>,
    pub auth: AuthSnapshot,
    pub user_email: Option<String>,
    pub recovery_key: Option<String>,
    pub already_running: bool,
    pub connected: bool,
    pub pending_count: usize,
    pub connection_status: Option<String>,
    pub problem: Option<String>,
    pub auth_problem: Option<String>,
    pub has_data: bool,
    pub loading_message: String,
    pub screen: &'static str,
    pub now_ms: i64,
    pub zone: String,
    pub toast: Option<ToastSnapshot>,
    pub profiles: ProfilesSnapshot,
    pub spacing_rules: SpacingRulesSnapshot,
    pub plans: PlansSnapshot,
    pub templates: TemplatesSnapshot,
    pub badges: BadgesSnapshot,
    pub today: Option<TodaySnapshot>,
    pub catch_up: Option<CatchUpSnapshot>,
    pub backlog: Option<BacklogSnapshot>,
    pub proposals: Option<ProposalsSnapshot>,
    pub add: AddSnapshot,
    pub reminders: Option<RemindersSnapshot>,
}

#[derive(Debug, Serialize)]
pub struct ProfileItemSnapshot {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub active: bool,
}

#[derive(Debug, Serialize)]
pub struct ProfilesSnapshot {
    pub active_profile_id: String,
    pub active_profile_name: String,
    pub multi_profile: bool,
    pub panel_open: bool,
    pub draft: String,
    pub error: Option<String>,
    pub items: Vec<ProfileItemSnapshot>,
}

#[derive(Debug, Serialize)]
pub struct ToastSnapshot {
    pub text: String,
    pub failed: bool,
}

#[derive(Debug, Serialize)]
pub struct BadgesSnapshot {
    pub catch_up: usize,
    pub backlog: usize,
    pub proposals: usize,
    pub plan_proposals: usize,
    pub medications: usize,
    pub tasks: usize,
}

#[derive(Debug, Serialize)]
pub struct TimelineRowSnapshot {
    pub key: String,
    pub reminder_id: String,
    pub instance_id: Option<String>,
    pub name: String,
    pub dosage: Option<String>,
    pub kind: &'static str,
    pub scheduled_time_ms: i64,
    pub display_time_ms: i64,
    pub time_text: String,
    pub status: &'static str,
    pub shown_status: &'static str,
    pub status_text: String,
    pub status_tone: &'static str,
    pub snoozed_until_ms: Option<i64>,
    pub completed_at_ms: Option<i64>,
    pub is_next: bool,
    pub answerable: bool,
    pub undoable: bool,
    pub in_flight: bool,
    pub waiting_word: Option<&'static str>,
    pub take_label: &'static str,
    pub can_reschedule: bool,
    pub dose_units: Option<f64>,
    pub units_consumed: Option<f64>,
    pub dose_text: Option<String>,
    pub timezone_label: Option<String>,
    pub spacing_wait_text: Option<String>,
    pub spacing_ready_at_ms: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct AsNeededSnapshot {
    pub reminder_id: String,
    pub name: String,
    pub dosage: Option<String>,
    pub ready: bool,
    pub status_text: String,
    pub ready_at_ms: Option<i64>,
    pub last_taken_at_ms: Option<i64>,
    pub taken_in_24h: i32,
    pub in_flight: bool,
    pub waiting_word: Option<&'static str>,
    pub recently_recorded_at_ms: Option<i64>,
    pub recently_recorded_text: Option<String>,
    pub confirm_again: bool,
    pub take_label: &'static str,
    pub can_undo_recent: bool,
}

#[derive(Debug, Serialize)]
pub struct BatchSlotRowRef {
    pub reminder_id: String,
    pub scheduled_time_ms: i64,
    pub instance_id: Option<String>,
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct BatchSlotSnapshot {
    pub key: String,
    pub scheduled_time_ms: i64,
    pub batch_group: Option<String>,
    pub time_text: String,
    pub title: String,
    pub body: String,
    pub count: usize,
    pub in_flight: bool,
    pub waiting_word: Option<&'static str>,
    pub rows: Vec<BatchSlotRowRef>,
}

#[derive(Debug, Serialize)]
pub struct TaskDaySnapshot {
    pub day_start_ms: i64,
    pub day_text: String,
    pub rows: Vec<TimelineRowSnapshot>,
}

#[derive(Debug, Serialize)]
pub struct TodaySnapshot {
    pub tab: &'static str,
    pub opens_on: &'static str,
    pub day_offset: i32,
    pub can_go_next_day: bool,
    pub day_start_ms: i64,
    pub day_heading: String,
    pub hide_done: bool,
    pub as_needed_expanded: bool,
    pub as_needed: Vec<AsNeededSnapshot>,
    pub batch_slots: Vec<BatchSlotSnapshot>,
    pub medications: Vec<TimelineRowSnapshot>,
    pub medications_total_count: usize,
    pub medications_empty_text: Option<&'static str>,
    pub overdue: Vec<TimelineRowSnapshot>,
    pub due_today: Vec<TimelineRowSnapshot>,
    pub upcoming: Vec<TaskDaySnapshot>,
    pub tasks_empty_text: Option<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct BulkUndoSnapshot {
    pub label: String,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct CatchUpDaySnapshot {
    pub day_start_ms: i64,
    pub day_text: String,
    pub can_batch_day: bool,
    pub rows: Vec<TimelineRowSnapshot>,
}

#[derive(Debug, Serialize)]
pub struct CatchUpSnapshot {
    pub total: usize,
    pub empty_text: Option<&'static str>,
    pub batch_in_flight: bool,
    pub bulk_undo: Option<BulkUndoSnapshot>,
    pub days: Vec<CatchUpDaySnapshot>,
}

#[derive(Debug, Serialize)]
pub struct BacklogItemSnapshot {
    pub key: String,
    pub reminder_id: String,
    pub name: String,
    pub dosage: Option<String>,
    pub kind: &'static str,
    pub kind_label: &'static str,
    pub last_done_ms: Option<i64>,
    pub last_done_text: String,
    pub subtitle: String,
    pub recently_recorded_at_ms: Option<i64>,
    pub recently_recorded_text: Option<String>,
    pub confirm_again: bool,
    pub record_label: &'static str,
    pub can_undo_recent: bool,
    pub in_flight: bool,
    pub waiting_word: Option<&'static str>,
    pub timing_open: bool,
}

#[derive(Debug, Serialize)]
pub struct TimingKindOption {
    pub kind: &'static str,
    pub label: &'static str,
}

#[derive(Debug, Serialize)]
pub struct TimingUnitOption {
    pub unit: &'static str,
    pub label: &'static str,
}

#[derive(Debug, Serialize)]
pub struct PhaseDraftSnapshot {
    pub duration_days: String,
    pub times: String,
    pub dose_units: String,
    pub is_rest: bool,
}

#[derive(Debug, Serialize)]
pub struct ScheduleFormSnapshot {
    pub is_medication: bool,
    pub kind: &'static str,
    pub offered_kinds: Vec<TimingKindOption>,
    pub times: String,
    pub days_of_week: Vec<i32>,
    pub days_of_month: String,
    pub every: String,
    pub unit: &'static str,
    pub offered_units: Vec<TimingUnitOption>,
    pub date: String,
    pub at: String,
    pub gap: String,
    pub gap_unit: &'static str,
    pub offered_gap_units: Vec<TimingUnitOption>,
    pub limit: String,
    pub start_date: String,
    pub active_days: String,
    pub off_days: String,
    pub cycle_dose_units: String,
    pub phases: Vec<PhaseDraftSnapshot>,
    pub reading_text: String,
    pub reading_valid: bool,
    pub in_the_past: bool,
    pub past_warning: Option<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct TimingSnapshot {
    pub reminder_id: String,
    #[serde(flatten)]
    pub form: ScheduleFormSnapshot,
    pub submit_label: &'static str,
}

#[derive(Debug, Serialize)]
pub struct BacklogSnapshot {
    pub empty_text: Option<&'static str>,
    pub items: Vec<BacklogItemSnapshot>,
    pub timing: Option<TimingSnapshot>,
}

#[derive(Debug, Serialize)]
pub struct OfferSnapshot {
    pub key: String,
    pub reminder_id: String,
    pub task_name: String,
    pub from_ms: Option<i64>,
    pub to_ms: i64,
    pub line: String,
    pub applies: bool,
}

#[derive(Debug, Serialize)]
pub struct NoticeSnapshot {
    pub key: String,
    pub id: String,
    pub title: String,
    pub sentence: Option<String>,
    pub source_kind: &'static str,
    pub source_value: String,
    pub received_at_ms: i64,
    pub received_text: String,
    pub reading_text: String,
    pub new_task_at_ms: i64,
    pub new_task_label: String,
    pub in_flight: bool,
    pub waiting_word: Option<&'static str>,
    pub offers: Vec<OfferSnapshot>,
}

#[derive(Debug, Serialize)]
pub struct PlanProposalItemSnapshot {
    pub key: String,
    pub plan_id: String,
    pub step_id: String,
    pub reminder_id: String,
    pub reminder_name: String,
    pub reminder_kind: Option<&'static str>,
    pub label: Option<String>,
    pub line: String,
    pub applies: bool,
    pub dismissed: bool,
    pub refusal_wire: Option<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct PlanProposalGroupSnapshot {
    pub key: String,
    pub plan_id: String,
    pub plan_name: String,
    pub anchor_at_ms: i64,
    pub anchor_date: String,
    pub anchor_text: String,
    pub applicable_count: usize,
    pub proposals: Vec<PlanProposalItemSnapshot>,
}

#[derive(Debug, Serialize)]
pub struct ProposalsSnapshot {
    pub empty_text: Option<&'static str>,
    pub notices: Vec<NoticeSnapshot>,
    pub plan_proposals: Vec<PlanProposalGroupSnapshot>,
}

#[derive(Debug, Serialize)]
pub struct ReminderOptionSnapshot {
    pub id: String,
    pub name: String,
    pub kind: &'static str,
}

#[derive(Debug, Serialize)]
pub struct SpacingRuleItemSnapshot {
    pub id: String,
    pub reminder_a_id: String,
    pub reminder_a_name: String,
    pub reminder_b_id: String,
    pub reminder_b_name: String,
    pub min_gap_minutes: i32,
    pub gap_text: String,
    pub label: Option<String>,
    pub active: bool,
    pub editing: bool,
}

#[derive(Debug, Serialize)]
pub struct SpacingRuleDraftSnapshot {
    pub rule_id: Option<String>,
    pub reminder_a_id: String,
    pub reminder_b_id: String,
    pub min_gap_minutes: String,
    pub label: String,
    pub active: bool,
    pub can_save: bool,
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SpacingRulesSnapshot {
    pub open: bool,
    pub profile_name: String,
    pub active_count: usize,
    pub items: Vec<SpacingRuleItemSnapshot>,
    pub candidate_reminders: Vec<ReminderOptionSnapshot>,
    pub draft: SpacingRuleDraftSnapshot,
}

#[derive(Debug, Serialize)]
pub struct PlanStepItemSnapshot {
    pub id: String,
    pub reminder_id: String,
    pub reminder_name: String,
    pub offset_text: String,
    pub action: &'static str,
    pub label: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct PlanItemSnapshot {
    pub id: String,
    pub name: String,
    pub anchor_at_ms: i64,
    pub anchor_date: String,
    pub anchor_time: String,
    pub anchor_text: String,
    pub active: bool,
    pub editing: bool,
    pub steps: Vec<PlanStepItemSnapshot>,
    pub applicable_count: usize,
    pub proposals: Vec<PlanProposalItemSnapshot>,
}

#[derive(Debug, Serialize)]
pub struct PlanStepDraftSnapshot {
    pub id: String,
    pub reminder_id: String,
    pub offset_mode: &'static str,
    pub offset_days: String,
    pub time: String,
    pub offset_minutes: String,
    pub action: &'static str,
    pub label: String,
}

#[derive(Debug, Serialize)]
pub struct PlanDraftSnapshot {
    pub plan_id: Option<String>,
    pub name: String,
    pub anchor_date: String,
    pub anchor_time: String,
    pub steps: Vec<PlanStepDraftSnapshot>,
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct PlansSnapshot {
    pub open: bool,
    pub profile_name: String,
    pub plans_count: usize,
    pub pending_proposals_count: usize,
    pub items: Vec<PlanItemSnapshot>,
    pub candidate_reminders: Vec<ReminderOptionSnapshot>,
    pub draft: PlanDraftSnapshot,
}

#[derive(Debug, Serialize)]
pub struct TemplateItemSnapshot {
    pub id: String,
    pub name: String,
    pub kind: &'static str,
    pub kind_label: &'static str,
    pub dosage: Option<String>,
    pub instructions: Option<String>,
    pub schedule_text: String,
    pub timezone_policy: &'static str,
    pub timezone_zone_id: Option<String>,
    pub tags: Vec<String>,
    pub is_appointment: bool,
    pub pills_per_dose: Option<f64>,
    pub refill_reminder_days: Option<i32>,
    pub rxcui: Option<String>,
    pub subtitle: String,
}

#[derive(Debug, Serialize)]
pub struct TemplatesSnapshot {
    pub count: usize,
    pub items: Vec<TemplateItemSnapshot>,
}

#[derive(Debug, Serialize)]
pub struct AddSnapshot {
    pub profile_id: String,
    pub profile_name: String,
    pub selected_template_id: Option<String>,
    pub phrase: String,
    pub has_reading: bool,
    pub understood: bool,
    pub reasons: Vec<String>,
    pub warning_text: Option<String>,
    pub kind: Option<&'static str>,
    pub name: String,
    pub dosage: String,
    pub instructions: String,
    pub schedule_text: Option<String>,
    pub schedule: ScheduleFormSnapshot,
    pub timezone_policy: &'static str,
    pub timezone_zone_id: String,
    pub timezone_valid: bool,
    pub tags: Vec<String>,
    pub tags_text: String,
    pub is_appointment: bool,
    pub pills_per_dose: String,
    pub refill_reminder_days: String,
    pub rxcui: String,
    pub saving: bool,
    pub waiting_word: Option<&'static str>,
    pub can_save: bool,
    pub cannot_save_hint: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct EditReminderSnapshot {
    pub reminder_id: String,
    pub profile_id: String,
    pub profile_name: String,
    pub kind: &'static str,
    pub name: String,
    pub dosage: String,
    pub instructions: String,
    pub schedule: ScheduleFormSnapshot,
    pub timezone_policy: &'static str,
    pub timezone_zone_id: String,
    pub timezone_valid: bool,
    pub tags: Vec<String>,
    pub tags_text: String,
    pub is_appointment: bool,
    pub can_save: bool,
    pub cannot_save_hint: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ReminderActionSnapshot {
    pub action: &'static str,
    pub label: &'static str,
    pub confirming: bool,
}

#[derive(Debug, Serialize)]
pub struct ReminderItemSnapshot {
    pub key: String,
    pub id: String,
    pub name: String,
    pub dosage: Option<String>,
    pub instructions: Option<String>,
    pub title: String,
    pub kind: &'static str,
    pub schedule_text: String,
    pub timezone_policy: &'static str,
    pub timezone_zone_id: Option<String>,
    pub timezone_label: Option<String>,
    pub tags: Vec<String>,
    pub is_appointment: bool,
    pub phase: &'static str,
    pub phase_text: &'static str,
    pub paused: bool,
    pub editing: bool,
    pub in_flight: bool,
    pub waiting_word: Option<&'static str>,
    pub confirm_stop: bool,
    pub actions: Vec<ReminderActionSnapshot>,
}

#[derive(Debug, Serialize)]
pub struct RemindersFilterOptionSnapshot {
    pub filter: &'static str,
    pub label: &'static str,
    pub count: usize,
    pub active: bool,
}

#[derive(Debug, Serialize)]
pub struct SupplyNeedSnapshot {
    pub key: String,
    pub reminder_id: String,
    pub name: String,
    pub dosage: Option<String>,
    pub occurrence_count: i64,
    pub occurrences_text: String,
    pub units_needed: f64,
    pub units_needed_text: String,
    pub pills_remaining: Option<f64>,
    pub on_hand_text: String,
    pub shortfall_units: Option<f64>,
    pub status_text: String,
    pub status_tone: &'static str,
}

#[derive(Debug, Serialize)]
pub struct SupplyCheckSnapshot {
    pub open: bool,
    pub days_text: String,
    pub days: Option<i32>,
    pub days_valid: bool,
    pub error_text: Option<&'static str>,
    pub empty_text: Option<&'static str>,
    pub items: Vec<SupplyNeedSnapshot>,
}

#[derive(Debug, Serialize)]
pub struct RemindersSnapshot {
    pub tab: &'static str,
    pub filter: &'static str,
    pub medications_count: usize,
    pub tasks_count: usize,
    pub filters: Vec<RemindersFilterOptionSnapshot>,
    pub empty_text: Option<String>,
    pub items: Vec<ReminderItemSnapshot>,
    pub editing: Option<EditReminderSnapshot>,
    pub supply_check: SupplyCheckSnapshot,
}

pub fn timing_kind_wire(kind: TimingKind) -> &'static str {
    match kind {
        TimingKind::Daily => "daily",
        TimingKind::Weekly => "weekly",
        TimingKind::Monthly => "monthly",
        TimingKind::Interval => "interval",
        TimingKind::Cycle => "cycle",
        TimingKind::Phased => "phased",
        TimingKind::Once => "once",
        TimingKind::None => "none",
        TimingKind::AsNeeded => "as_needed",
    }
}

pub fn interval_unit_wire(unit: IntervalUnit) -> &'static str {
    match unit {
        IntervalUnit::Hours => "hours",
        IntervalUnit::Days => "days",
        IntervalUnit::Weeks => "weeks",
    }
}

pub fn gap_unit_wire(unit: GapUnit) -> &'static str {
    match unit {
        GapUnit::Minutes => "minutes",
        GapUnit::Hours => "hours",
    }
}

fn screen_wire(screen: Screen) -> &'static str {
    match screen {
        Screen::Today => "today",
        Screen::CatchUp => "catch_up",
        Screen::Backlog => "backlog",
        Screen::Proposals => "proposals",
        Screen::Add => "add",
        Screen::Reminders => "reminders",
    }
}

fn status_tone(status: InstanceStatus) -> &'static str {
    match status {
        InstanceStatus::Completed => "success",
        InstanceStatus::Missed => "danger",
        InstanceStatus::Snoozed => "warning",
        _ => "neutral",
    }
}

fn visible(s: &UiState, row: &Row) -> bool {
    !s.hide_done
        || !matches!(
            row.row.status,
            InstanceStatus::Completed | InstanceStatus::Skipped
        )
}

fn dose_snapshot_fields(
    s: &UiState,
    data: &Data,
    row: &TimelineRow,
) -> (Option<f64>, Option<f64>, Option<String>) {
    if row.kind == ReminderKind::Task {
        return (None, None, None);
    }
    let reminder = data.reminder(&row.reminder_id);
    let instance = row.instance_id.as_deref().and_then(|id| data.instance(id));
    let recorded_units = if row.status == InstanceStatus::Completed {
        instance
            .and_then(|i| i.units_consumed)
            .filter(|u| u.is_finite() && *u > 0.0)
    } else {
        None
    };
    let scheduled_units = reminder
        .and_then(|rem| scheduled_dose_units_at(rem, row.scheduled_time, &s.zone))
        .or_else(|| row.dose_units.filter(|u| u.is_finite() && *u > 0.0));
    let pills_per_dose = reminder
        .and_then(|rem| rem.pills_per_dose)
        .filter(|p| p.is_finite() && *p > 0.0);
    let scheduled_differs = match (scheduled_units, pills_per_dose) {
        (Some(d), Some(p)) => (d - p).abs() > 1e-9,
        (Some(_), None) => true,
        _ => false,
    };
    let dose_text = if let Some(u) = recorded_units {
        Some(format!("{} taken", words::units_with_word(u)))
    } else if row.status != InstanceStatus::Completed && scheduled_differs {
        scheduled_units.map(|u| format!("Dose: {}", words::units_with_word(u)))
    } else {
        None
    };
    let dose_units = row
        .dose_units
        .filter(|u| u.is_finite() && *u > 0.0)
        .or(scheduled_units);
    (dose_units, recorded_units, dose_text)
}

fn timezone_label_for(data: &Data, reminder_id: &str) -> Option<String> {
    match &data.reminder(reminder_id)?.timezone_policy {
        TimezonePolicy::FollowLocalClock => None,
        TimezonePolicy::FixedZone { zone_id } => {
            let trimmed = zone_id.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
    }
}

fn build_today_row(s: &UiState, data: &Data, r: &Row, task: bool) -> TimelineRowSnapshot {
    let key = row_key(&r.row.reminder_id, r.row.scheduled_time);
    let status_text = if r.shown == InstanceStatus::Snoozed {
        r.row
            .snoozed_until
            .map(|until| format!("Snoozed until {}", words::clock(until, &s.zone)))
            .unwrap_or_else(|| "Snoozed".to_string())
    } else if task {
        words::task_status(r.shown).to_string()
    } else {
        words::status(r.shown).to_string()
    };
    let display_time_ms = if task && r.shown == InstanceStatus::Snoozed {
        r.row.snoozed_until.unwrap_or(r.row.scheduled_time)
    } else {
        r.row.scheduled_time
    };
    let answerable = r.is_answerable();
    let (dose_units, units_consumed, dose_text) = dose_snapshot_fields(s, data, &r.row);
    let timezone_label = timezone_label_for(data, &r.row.reminder_id);
    let (spacing_wait_text, spacing_ready_at_ms) = match r.spacing_status.as_ref() {
        Some(status) => {
            let partner_name = status
                .active_waits
                .first()
                .and_then(|w| data.reminder(&w.partner_reminder_id))
                .map(|rem| rem.name.as_str())
                .unwrap_or("");
            (
                words::spacing_wait_line(status, partner_name, &s.zone),
                status.ready_at,
            )
        }
        None => (None, None),
    };
    TimelineRowSnapshot {
        key,
        reminder_id: r.row.reminder_id.clone(),
        instance_id: r.row.instance_id.clone(),
        name: r.row.name.clone(),
        dosage: r.row.dosage.clone(),
        kind: r.row.kind.wire(),
        scheduled_time_ms: r.row.scheduled_time,
        display_time_ms,
        time_text: words::clock(display_time_ms, &s.zone),
        status: r.row.status.wire(),
        shown_status: r.shown.wire(),
        status_text,
        status_tone: status_tone(r.shown),
        snoozed_until_ms: r.row.snoozed_until,
        completed_at_ms: r.row.completed_at,
        is_next: r.row.is_next,
        answerable,
        undoable: r.undoable,
        in_flight: false,
        waiting_word: None,
        take_label: if task { "Done" } else { "Take" },
        can_reschedule: task && answerable,
        dose_units,
        units_consumed,
        dose_text,
        timezone_label,
        spacing_wait_text,
        spacing_ready_at_ms,
    }
}

fn build_late_row(s: &UiState, data: &Data, r: &TimelineRow) -> TimelineRowSnapshot {
    let key = row_key(&r.reminder_id, r.scheduled_time);
    let task = r.kind == ReminderKind::Task;
    let (dose_units, units_consumed, dose_text) = dose_snapshot_fields(s, data, r);
    let timezone_label = timezone_label_for(data, &r.reminder_id);
    TimelineRowSnapshot {
        key,
        reminder_id: r.reminder_id.clone(),
        instance_id: r.instance_id.clone(),
        name: r.name.clone(),
        dosage: r.dosage.clone(),
        kind: r.kind.wire(),
        scheduled_time_ms: r.scheduled_time,
        display_time_ms: r.scheduled_time,
        time_text: words::clock(r.scheduled_time, &s.zone),
        status: r.status.wire(),
        shown_status: InstanceStatus::Missed.wire(),
        status_text: if task { "Overdue" } else { "Missed" }.to_string(),
        status_tone: "danger",
        snoozed_until_ms: r.snoozed_until,
        completed_at_ms: r.completed_at,
        is_next: false,
        answerable: true,
        undoable: false,
        in_flight: false,
        waiting_word: None,
        take_label: if task { "Done" } else { "Taken" },
        can_reschedule: false,
        dose_units,
        units_consumed,
        dose_text,
        timezone_label,
        spacing_wait_text: None,
        spacing_ready_at_ms: None,
    }
}

fn build_as_needed(s: &UiState, data: &Data, a: &AsNeeded, now: i64) -> AsNeededSnapshot {
    let ready = a.status.is_ready(now);
    let status_text = match (ready, a.status.ready_at, a.status.last_taken_at) {
        (false, Some(at), _) => format!("Next dose at {}", words::clock(at, &s.zone)),
        (true, _, Some(last)) => format!("Ready · last taken {}", words::clock(last, &s.zone)),
        _ => "Ready".to_string(),
    };
    let recently = s.recently_recorded(&a.reminder_id);
    let confirm_again = s.confirm_again.as_deref() == Some(a.reminder_id.as_str());
    let take_label = if recently.is_some() {
        if confirm_again {
            "Take again?"
        } else {
            "Take again"
        }
    } else {
        "Take now"
    };
    AsNeededSnapshot {
        reminder_id: a.reminder_id.clone(),
        name: a.name.clone(),
        dosage: a.dosage.clone(),
        ready,
        status_text,
        ready_at_ms: a.status.ready_at,
        last_taken_at_ms: a.status.last_taken_at,
        taken_in_24h: a.status.taken_in_24h,
        in_flight: false,
        waiting_word: None,
        recently_recorded_at_ms: recently,
        recently_recorded_text: recently.map(|at| format!("Taken {}", words::clock(at, &s.zone))),
        confirm_again,
        take_label,
        can_undo_recent: recently.is_some() && just_recorded(data, &a.reminder_id, now).is_some(),
    }
}

fn build_today(s: &UiState, data: &Data, today: &Today, now: i64) -> TodaySnapshot {
    let tab = s.tab(today);
    let as_needed = if today.day_offset == 0 {
        today
            .as_needed
            .iter()
            .map(|a| build_as_needed(s, data, a, now))
            .collect()
    } else {
        Vec::new()
    };

    let profile_id = s.resolved_active_profile_id();
    let spacing_rules = data.active_spacing_rules_for_profile(&profile_id);
    let raw_meds: Vec<TimelineRow> = today.medications.iter().map(|r| r.row.clone()).collect();
    let slots = batch_slots_with_spacing(&raw_meds, &spacing_rules)
        .into_iter()
        .filter(|slot| slot.scheduled_time <= now + BATCH_DUE_SOON_MS)
        .map(|slot| {
            let scheduled_time_ms = slot.scheduled_time;
            let batch_group = slot.batch_group;
            let key = format!(
                "batch-{scheduled_time_ms}-{}",
                batch_group.as_deref().unwrap_or("default")
            );
            let rows = slot.rows;
            let names: Vec<String> = rows.iter().map(|r| r.name.clone()).collect();
            let text = batch_text(&names);
            BatchSlotSnapshot {
                key,
                scheduled_time_ms,
                batch_group,
                time_text: words::clock(scheduled_time_ms, &s.zone),
                title: text.title,
                body: text.body,
                count: rows.len(),
                in_flight: false,
                waiting_word: None,
                rows: rows
                    .into_iter()
                    .map(|r| BatchSlotRowRef {
                        reminder_id: r.reminder_id,
                        scheduled_time_ms: r.scheduled_time,
                        instance_id: r.instance_id,
                        name: r.name,
                    })
                    .collect(),
            }
        })
        .collect();

    let medications: Vec<TimelineRowSnapshot> = today
        .medications
        .iter()
        .filter(|r| visible(s, r))
        .map(|r| build_today_row(s, data, r, false))
        .collect();
    let medications_empty_text = if medications.is_empty() {
        Some(if today.medications.is_empty() {
            "Nothing scheduled."
        } else {
            "Everything is answered."
        })
    } else {
        None
    };

    let overdue: Vec<TimelineRowSnapshot> = today
        .overdue
        .iter()
        .filter(|r| visible(s, r))
        .map(|r| build_today_row(s, data, r, true))
        .collect();
    let due_today: Vec<TimelineRowSnapshot> = today
        .due_today
        .iter()
        .filter(|r| visible(s, r))
        .map(|r| build_today_row(s, data, r, true))
        .collect();
    let upcoming: Vec<TaskDaySnapshot> = today
        .upcoming
        .iter()
        .filter_map(|day| {
            let rows: Vec<TimelineRowSnapshot> = day
                .rows
                .iter()
                .filter(|r| visible(s, r))
                .map(|r| build_today_row(s, data, r, true))
                .collect();
            if rows.is_empty() {
                None
            } else {
                Some(TaskDaySnapshot {
                    day_start_ms: day.day_start,
                    day_text: words::day(day.day_start, &s.zone),
                    rows,
                })
            }
        })
        .collect();
    let tasks_empty_text = if overdue.is_empty() && due_today.is_empty() && upcoming.is_empty() {
        Some("No tasks waiting.")
    } else {
        None
    };

    TodaySnapshot {
        tab: tab.wire(),
        opens_on: today.opens_on.wire(),
        day_offset: today.day_offset,
        can_go_next_day: today.day_offset < 0,
        day_start_ms: today.day_start,
        day_heading: words::day_heading(today.day_offset, today.day_start, &s.zone),
        hide_done: s.hide_done,
        as_needed_expanded: s.as_needed_expanded,
        as_needed,
        batch_slots: slots,
        medications,
        medications_total_count: today.medications.len(),
        medications_empty_text,
        overdue,
        due_today,
        upcoming,
        tasks_empty_text,
    }
}

fn build_catch_up(s: &UiState, data: &Data, days: &[CatchUpDay]) -> CatchUpSnapshot {
    let total_count = total(days);
    CatchUpSnapshot {
        total: total_count,
        empty_text: days.is_empty().then_some("Nothing missed in the last week."),
        batch_in_flight: false,
        bulk_undo: s.bulk_undo.as_ref().map(|u| BulkUndoSnapshot {
            label: format!("Undo: {}", u.message),
            message: u.message.clone(),
        }),
        days: days
            .iter()
            .map(|d| CatchUpDaySnapshot {
                day_start_ms: d.day_start,
                day_text: words::day(d.day_start, &s.zone),
                can_batch_day: d.rows.len() > 1,
                rows: d.rows.iter().map(|r| build_late_row(s, data, r)).collect(),
            })
            .collect(),
    }
}

fn build_schedule_form(
    form: &TimingForm,
    is_medication: bool,
    allow_none: bool,
    now: i64,
    zone: &TimeZone,
) -> ScheduleFormSnapshot {
    let reading = read_form(form, now, zone);
    let (reading_text, reading_valid, past) = match &reading {
        Ok(schedule) => (
            words::schedule(schedule, zone),
            true,
            in_the_past(schedule, now),
        ),
        Err(problem) => (problem.words().to_string(), false, false),
    };
    ScheduleFormSnapshot {
        is_medication,
        kind: timing_kind_wire(form.kind),
        offered_kinds: TimingKind::offered_for(is_medication, allow_none)
            .map(|k| TimingKindOption {
                kind: timing_kind_wire(k),
                label: k.label(),
            })
            .collect(),
        times: form.times.clone(),
        days_of_week: form.days_of_week.clone(),
        days_of_month: form.days_of_month.clone(),
        every: form.every.clone(),
        unit: interval_unit_wire(form.unit),
        offered_units: IntervalUnit::ALL
            .iter()
            .map(|&u| TimingUnitOption {
                unit: interval_unit_wire(u),
                label: u.label(),
            })
            .collect(),
        date: form.date.clone(),
        at: form.at.clone(),
        gap: form.gap.clone(),
        gap_unit: gap_unit_wire(form.gap_unit),
        offered_gap_units: GapUnit::ALL
            .iter()
            .map(|&u| TimingUnitOption {
                unit: gap_unit_wire(u),
                label: u.label(),
            })
            .collect(),
        limit: form.limit.clone(),
        start_date: form.start_date.clone(),
        active_days: form.active_days.clone(),
        off_days: form.off_days.clone(),
        cycle_dose_units: form.cycle_dose_units.clone(),
        phases: form
            .phases
            .iter()
            .map(|p| PhaseDraftSnapshot {
                duration_days: p.duration_days.clone(),
                times: p.times.clone(),
                dose_units: p.dose_units.clone(),
                is_rest: p.times.trim().is_empty(),
            })
            .collect(),
        reading_text,
        reading_valid,
        in_the_past: past,
        past_warning: past.then_some("That is in the past: nothing will fire for it."),
    }
}

fn build_timing(s: &UiState, now: i64) -> Option<TimingSnapshot> {
    let reminder_id = s.timing.reminder.as_ref()?.clone();
    let is_medication = s.timing_is_medication();
    let form = build_schedule_form(&s.timing.form(), is_medication, false, now, &s.zone);
    Some(TimingSnapshot {
        reminder_id,
        form,
        submit_label: if s.timing.kind == TimingKind::AsNeeded {
            "Make it as needed"
        } else {
            "Move to timeline"
        },
    })
}

fn build_backlog(s: &UiState, entries: &[BacklogEntry], now: i64) -> BacklogSnapshot {
    let items = entries
        .iter()
        .map(|e| {
            let r = &e.reminder;
            let key = format!("backlog-{}", r.id);
            let medication = r.kind == ReminderKind::Medication;
            let kind_label = if medication { "Medication" } else { "Task" };
            let last_done_text = e.last_done.map_or_else(
                || "never done".to_string(),
                |t| {
                    format!(
                        "last done {}, {}",
                        words::day(t, &s.zone),
                        words::clock(t, &s.zone)
                    )
                },
            );
            let subtitle = format!("{kind_label} · {last_done_text}");
            let recent = s.recently_recorded(&r.id);
            let confirm_again = s.confirm_again.as_deref() == Some(r.id.as_str());
            let record_label = if recent.is_some() {
                if confirm_again {
                    "Record again?"
                } else {
                    "Record again"
                }
            } else if medication {
                "Taken"
            } else {
                "Done"
            };
            BacklogItemSnapshot {
                key,
                reminder_id: r.id.clone(),
                name: r.name.clone(),
                dosage: r.dosage.clone(),
                kind: r.kind.wire(),
                kind_label,
                last_done_ms: e.last_done,
                last_done_text,
                subtitle,
                recently_recorded_at_ms: recent,
                recently_recorded_text: recent
                    .map(|at| format!("Recorded {}", words::clock(at, &s.zone))),
                confirm_again,
                record_label,
                can_undo_recent: recent.is_some() && e.just_recorded(now).is_some(),
                in_flight: false,
                waiting_word: None,
                timing_open: s.timing.reminder.as_deref() == Some(r.id.as_str()),
            }
        })
        .collect();
    BacklogSnapshot {
        empty_text: entries.is_empty().then_some("Nothing in the Backlog."),
        items,
        timing: build_timing(s, now),
    }
}

fn build_plan_proposal_items(
    s: &UiState,
    plan_updated_at: i64,
    group: &PlanProposalsGroup,
) -> Vec<PlanProposalItemSnapshot> {
    group
        .proposals
        .iter()
        .map(|p| {
            let dismissed =
                s.is_plan_proposal_dismissed(&group.plan.id, plan_updated_at, &p.step_id);
            PlanProposalItemSnapshot {
                key: format!("plan-prop-{}-{}", group.plan.id, p.step_id),
                plan_id: group.plan.id.clone(),
                step_id: p.step_id.clone(),
                reminder_id: p.reminder_id.clone(),
                reminder_name: p
                    .reminder_name
                    .clone()
                    .unwrap_or_else(|| p.reminder_id.clone()),
                reminder_kind: p.reminder_kind.map(ReminderKind::wire),
                label: p.label.clone(),
                line: words::plan_proposal_line(p, &s.zone),
                applies: p.applies() && !dismissed,
                dismissed,
                refusal_wire: p.refusal.map(|r| r.wire()),
            }
        })
        .collect()
}

fn build_proposals(
    s: &UiState,
    notices: &[NoticeView],
    plan_groups: &[PlanProposalsGroup],
) -> ProposalsSnapshot {
    let items = notices
        .iter()
        .map(|v| {
            let n = &v.notice;
            let key = format!("notice-{}", n.id);
            let offers = v
                .offers
                .iter()
                .map(|offer| {
                    let pr = &offer.proposal;
                    let line = match (pr.from, pr.refusal) {
                        (Some(from), None) => format!(
                            "Move {} from {}, {} to {}, {}",
                            offer.task_name,
                            words::day(from, &s.zone),
                            words::clock(from, &s.zone),
                            words::day(pr.to, &s.zone),
                            words::clock(pr.to, &s.zone)
                        ),
                        (_, Some(r)) => {
                            format!("{}: can't move, {}", offer.task_name, words::refusal_words(r))
                        }
                        (None, None) => format!("{}: nothing to move", offer.task_name),
                    };
                    OfferSnapshot {
                        key: format!("offer-{}", pr.reminder_id),
                        reminder_id: pr.reminder_id.clone(),
                        task_name: offer.task_name.clone(),
                        from_ms: pr.from,
                        to_ms: pr.to,
                        line,
                        applies: pr.applies(),
                    }
                })
                .collect();
            NoticeSnapshot {
                key,
                id: n.id.clone(),
                title: n.title.clone(),
                sentence: n.sentence.clone(),
                source_kind: n.source_kind.wire(),
                source_value: n.source_value.clone(),
                received_at_ms: n.received_at,
                received_text: format!(
                    "{} · {}",
                    n.source_value,
                    words::day(n.received_at, &s.zone)
                ),
                reading_text: words::reading_line(v),
                new_task_at_ms: v.new_task_at,
                new_task_label: format!(
                    "New task {}, {}",
                    words::day(v.new_task_at, &s.zone),
                    words::clock(v.new_task_at, &s.zone)
                ),
                in_flight: false,
                waiting_word: None,
                offers,
            }
        })
        .collect();

    let plan_proposals = plan_groups
        .iter()
        .filter_map(|group| {
            let proposals = build_plan_proposal_items(s, group.plan.updated_at, group);
            let applicable_count = proposals.iter().filter(|p| p.applies).count();
            if applicable_count == 0 {
                return None;
            }
            let anchor_date = group.plan.anchor_date.clone().unwrap_or_else(|| {
                let d = local_date(group.plan.anchor_at, &s.zone);
                format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day())
            });
            Some(PlanProposalGroupSnapshot {
                key: format!("plan-group-{}", group.plan.id),
                plan_id: group.plan.id.clone(),
                plan_name: group.plan.name.clone(),
                anchor_at_ms: group.plan.anchor_at,
                anchor_date,
                anchor_text: format!(
                    "{}, {}",
                    words::day(group.plan.anchor_at, &s.zone),
                    words::clock(group.plan.anchor_at, &s.zone)
                ),
                applicable_count,
                proposals,
            })
        })
        .collect();

    ProposalsSnapshot {
        empty_text: notices.is_empty().then_some("No notices waiting."),
        notices: items,
        plan_proposals,
    }
}

fn candidate_reminders_for_profile(data: &Data, profile_id: &str) -> Vec<ReminderOptionSnapshot> {
    let mut list: Vec<ReminderOptionSnapshot> = data
        .reminders_for_profile(profile_id)
        .into_iter()
        .filter(|r| r.active)
        .map(|r| ReminderOptionSnapshot {
            id: r.id.clone(),
            name: r.name.clone(),
            kind: r.kind.wire(),
        })
        .collect();
    list.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    list
}

fn build_spacing_rules(s: &UiState) -> SpacingRulesSnapshot {
    let Some(data) = s.data.as_ref() else {
        return SpacingRulesSnapshot {
            open: false,
            profile_name: DEFAULT_PROFILE_NAME.to_string(),
            active_count: 0,
            items: Vec::new(),
            candidate_reminders: Vec::new(),
            draft: SpacingRuleDraftSnapshot {
                rule_id: None,
                reminder_a_id: String::new(),
                reminder_b_id: String::new(),
                min_gap_minutes: "240".to_string(),
                label: String::new(),
                active: true,
                can_save: false,
                error: None,
            },
        };
    };
    let profile_id = s.resolved_active_profile_id();
    let profile_name = data.active_profile_name(&profile_id);
    let candidate_reminders = candidate_reminders_for_profile(data, &profile_id);
    let rules = data.spacing_rules_for_profile(&profile_id);
    let active_count = rules.iter().filter(|r| r.active).count();
    let editing_id = s.spacing_rule_draft.rule_id.as_deref();
    let items: Vec<SpacingRuleItemSnapshot> = rules
        .into_iter()
        .map(|r| {
            let a_name = data
                .reminder(&r.reminder_a_id)
                .map_or_else(|| r.reminder_a_id.clone(), |rem| rem.name.clone());
            let b_name = data
                .reminder(&r.reminder_b_id)
                .map_or_else(|| r.reminder_b_id.clone(), |rem| rem.name.clone());
            SpacingRuleItemSnapshot {
                id: r.id.clone(),
                reminder_a_id: r.reminder_a_id.clone(),
                reminder_a_name: a_name,
                reminder_b_id: r.reminder_b_id.clone(),
                reminder_b_name: b_name,
                min_gap_minutes: r.min_gap_minutes,
                gap_text: words::gap_minutes(r.min_gap_minutes),
                label: r.label.clone(),
                active: r.active,
                editing: editing_id == Some(r.id.as_str()),
            }
        })
        .collect();
    let d = &s.spacing_rule_draft;
    let can_save = !d.reminder_a_id.trim().is_empty()
        && !d.reminder_b_id.trim().is_empty()
        && d.reminder_a_id.trim() != d.reminder_b_id.trim()
        && d.parsed_gap_minutes().is_some();
    SpacingRulesSnapshot {
        open: s.spacing_rules_panel_open,
        profile_name,
        active_count,
        items,
        candidate_reminders,
        draft: SpacingRuleDraftSnapshot {
            rule_id: d.rule_id.clone(),
            reminder_a_id: d.reminder_a_id.clone(),
            reminder_b_id: d.reminder_b_id.clone(),
            min_gap_minutes: d.min_gap_minutes.clone(),
            label: d.label.clone(),
            active: d.active,
            can_save,
            error: d.error.clone(),
        },
    }
}

fn build_plans(s: &UiState, plan_groups: &[PlanProposalsGroup]) -> PlansSnapshot {
    let Some(data) = s.data.as_ref() else {
        return PlansSnapshot {
            open: false,
            profile_name: DEFAULT_PROFILE_NAME.to_string(),
            plans_count: 0,
            pending_proposals_count: 0,
            items: Vec::new(),
            candidate_reminders: Vec::new(),
            draft: PlanDraftSnapshot {
                plan_id: None,
                name: String::new(),
                anchor_date: String::new(),
                anchor_time: "09:00".to_string(),
                steps: Vec::new(),
                error: None,
            },
        };
    };
    let profile_id = s.resolved_active_profile_id();
    let profile_name = data.active_profile_name(&profile_id);
    let candidate_reminders = candidate_reminders_for_profile(data, &profile_id);
    let editing_id = s.plan_draft.plan_id.as_deref();
    let mut pending_proposals_count = 0usize;
    let items: Vec<PlanItemSnapshot> = data
        .plans_for_profile(&profile_id)
        .into_iter()
        .map(|plan| {
            let anchor_date = plan.anchor_date.clone().unwrap_or_else(|| {
                let d = local_date(plan.anchor_at, &s.zone);
                format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day())
            });
            let anchor_time = Timestamp::from_millisecond(plan.anchor_at)
                .map(|t| {
                    let tm = t.to_zoned(s.zone.clone()).time();
                    format!("{:02}:{:02}", tm.hour(), tm.minute())
                })
                .unwrap_or_else(|_| "09:00".to_string());
            let steps: Vec<PlanStepItemSnapshot> = plan
                .steps
                .iter()
                .map(|step| PlanStepItemSnapshot {
                    id: step.id.clone(),
                    reminder_id: step.reminder_id.clone(),
                    reminder_name: data
                        .reminder(&step.reminder_id)
                        .map_or_else(|| step.reminder_id.clone(), |r| r.name.clone()),
                    offset_text: words::plan_step_offset_text(&step.offset),
                    action: match step.action {
                        PlanStepAction::UpdateSchedule => "update_schedule",
                        PlanStepAction::OverrideOccurrence => "override_occurrence",
                    },
                    label: step.label.clone(),
                })
                .collect();
            let proposals = plan_groups
                .iter()
                .find(|g| g.plan.id == plan.id)
                .map(|g| build_plan_proposal_items(s, plan.updated_at, g))
                .unwrap_or_default();
            let applicable_count = proposals.iter().filter(|p| p.applies).count();
            pending_proposals_count += applicable_count;
            PlanItemSnapshot {
                id: plan.id.clone(),
                name: plan.name.clone(),
                anchor_at_ms: plan.anchor_at,
                anchor_date,
                anchor_time,
                anchor_text: format!(
                    "{}, {}",
                    words::day(plan.anchor_at, &s.zone),
                    words::clock(plan.anchor_at, &s.zone)
                ),
                active: plan.active,
                editing: editing_id == Some(plan.id.as_str()),
                steps,
                applicable_count,
                proposals,
            }
        })
        .collect();
    let d = &s.plan_draft;
    let draft = PlanDraftSnapshot {
        plan_id: d.plan_id.clone(),
        name: d.name.clone(),
        anchor_date: d.anchor_date.clone(),
        anchor_time: d.anchor_time.clone(),
        steps: d
            .steps
            .iter()
            .map(|step| PlanStepDraftSnapshot {
                id: step.id.clone(),
                reminder_id: step.reminder_id.clone(),
                offset_mode: step.offset_mode.wire(),
                offset_days: step.offset_days.clone(),
                time: step.time.clone(),
                offset_minutes: step.offset_minutes.clone(),
                action: match step.action {
                    PlanStepAction::UpdateSchedule => "update_schedule",
                    PlanStepAction::OverrideOccurrence => "override_occurrence",
                },
                label: step.label.clone(),
            })
            .collect(),
        error: d.error.clone(),
    };
    PlansSnapshot {
        open: s.plans_panel_open,
        profile_name,
        plans_count: items.len(),
        pending_proposals_count,
        items,
        candidate_reminders,
        draft,
    }
}

fn build_profiles(s: &UiState) -> ProfilesSnapshot {
    if let Some(data) = s.data.as_ref() {
        let active_id = s.resolved_active_profile_id();
        let active_name = data.active_profile_name(&active_id);
        let active_list = data.active_profiles();
        let multi_profile = active_list.len() > 1;
        let items = active_list
            .into_iter()
            .map(|p| ProfileItemSnapshot {
                id: p.id.clone(),
                name: p.name.clone(),
                is_default: p.id == DEFAULT_PROFILE_ID,
                active: p.id == active_id,
            })
            .collect();
        ProfilesSnapshot {
            active_profile_id: active_id,
            active_profile_name: active_name,
            multi_profile,
            panel_open: s.profiles_panel_open,
            draft: s.profile_draft.clone(),
            error: s.profile_error.clone(),
            items,
        }
    } else {
        ProfilesSnapshot {
            active_profile_id: DEFAULT_PROFILE_ID.to_string(),
            active_profile_name: DEFAULT_PROFILE_NAME.to_string(),
            multi_profile: false,
            panel_open: false,
            draft: String::new(),
            error: None,
            items: Vec::new(),
        }
    }
}

fn build_templates(s: &UiState) -> TemplatesSnapshot {
    let Some(data) = s.data.as_ref() else {
        return TemplatesSnapshot {
            count: 0,
            items: Vec::new(),
        };
    };
    let items: Vec<TemplateItemSnapshot> = data
        .templates
        .iter()
        .map(|t| {
            let (timezone_policy, timezone_zone_id, eff_zone) = match &t.timezone_policy {
                TimezonePolicy::FollowLocalClock => ("follow_local_clock", None, s.zone.clone()),
                TimezonePolicy::FixedZone { zone_id } => {
                    let trimmed = zone_id.trim();
                    let z_str = (!trimmed.is_empty()).then(|| trimmed.to_string());
                    let resolved = z_str
                        .as_deref()
                        .and_then(resolve_zone)
                        .unwrap_or_else(|| s.zone.clone());
                    ("fixed_zone", z_str, resolved)
                }
            };
            let is_appt = t.kind == ReminderKind::Task && has_appointment_tag(&t.tags);
            let kind_label = if t.kind == ReminderKind::Medication {
                "Medication"
            } else {
                "Task"
            };
            let schedule_text = words::schedule(&t.schedule, &eff_zone);
            let mut parts: Vec<String> = vec![kind_label.to_string()];
            if is_appt {
                parts.push("Appointment".to_string());
            }
            if let Some(d) = t.dosage.as_deref().filter(|d| !d.trim().is_empty()) {
                parts.push(d.to_string());
            }
            parts.push(schedule_text.clone());
            TemplateItemSnapshot {
                id: t.id.clone(),
                name: t.name.clone(),
                kind: t.kind.wire(),
                kind_label,
                dosage: t.dosage.clone(),
                instructions: t.instructions.clone(),
                schedule_text,
                timezone_policy,
                timezone_zone_id,
                tags: t.tags.clone(),
                is_appointment: is_appt,
                pills_per_dose: t.pills_per_dose,
                refill_reminder_days: t.refill_reminder_days,
                rxcui: t.rxcui.clone(),
                subtitle: parts.join(" · "),
            }
        })
        .collect();
    TemplatesSnapshot {
        count: items.len(),
        items,
    }
}

fn build_add(s: &UiState, now: i64) -> AddSnapshot {
    let a = &s.adding;
    let (profile_id, profile_name) = match s.data.as_ref() {
        Some(data) => {
            let pid = data.resolve_active_profile_id(&a.profile_id);
            let pname = data.active_profile_name(&pid);
            (pid, pname)
        }
        None => (
            DEFAULT_PROFILE_ID.to_string(),
            DEFAULT_PROFILE_NAME.to_string(),
        ),
    };
    let is_medication = a.kind == ReminderKind::Medication;
    let schedule = build_schedule_form(&a.schedule, is_medication, true, now, &s.zone);
    let (has_reading, understood, reasons, warning_text) = match &a.reading {
        Some(r) => {
            let warn = if !r.understood || !r.reasons.is_empty() {
                Some(if r.understood {
                    r.reasons.join(" ")
                } else {
                    format!("I couldn't read all of that. {}", r.reasons.join(" "))
                })
            } else {
                None
            };
            (true, r.understood, r.reasons.clone(), warn)
        }
        None => (false, false, Vec::new(), None),
    };
    let timezone_valid = a.resolved_timezone_policy().is_some();
    let can_save = s.can_save();
    let cannot_save_hint = if !can_save {
        if a.name.trim().is_empty() {
            Some("Give it a name".to_string())
        } else if !timezone_valid {
            Some("Enter a valid IANA timezone, like America/New_York".to_string())
        } else if let Err(msg) = a.parsed_pills_per_dose() {
            Some(msg.to_string())
        } else if let Err(msg) = a.parsed_refill_reminder_days() {
            Some(msg.to_string())
        } else if !schedule.reading_valid {
            Some(schedule.reading_text.clone())
        } else {
            Some("It needs a name and a time it can keep".to_string())
        }
    } else {
        None
    };
    let schedule_text = schedule
        .reading_valid
        .then(|| schedule.reading_text.clone());
    AddSnapshot {
        profile_id,
        profile_name,
        selected_template_id: a.selected_template_id.clone(),
        phrase: a.phrase.clone(),
        has_reading,
        understood,
        reasons,
        warning_text,
        kind: Some(a.kind.wire()),
        name: a.name.clone(),
        dosage: a.dosage.clone(),
        instructions: a.instructions.clone(),
        schedule_text,
        schedule,
        timezone_policy: if a.timezone_fixed {
            "fixed_zone"
        } else {
            "follow_local_clock"
        },
        timezone_zone_id: a.timezone_zone_id.clone(),
        timezone_valid,
        tags: a.tags.clone(),
        tags_text: format_tags_text(&a.tags),
        is_appointment: a.is_appointment(),
        pills_per_dose: a.pills_per_dose.clone(),
        refill_reminder_days: a.refill_reminder_days.clone(),
        rxcui: a.rxcui.clone(),
        saving: false,
        waiting_word: None,
        can_save,
        cannot_save_hint,
    }
}

fn build_edit_reminder(s: &UiState, data: &Data, now: i64) -> Option<EditReminderSnapshot> {
    let edit = s.editing.as_ref()?;
    let profile_id = normalize_profile_id(Some(&edit.profile_id));
    let profile_name = data
        .profile(&profile_id)
        .map_or_else(|| DEFAULT_PROFILE_NAME.to_string(), |p| p.name.clone());
    let is_medication = edit.kind == ReminderKind::Medication;
    let schedule = build_schedule_form(&edit.schedule, is_medication, true, now, &s.zone);
    let timezone_valid = edit.resolved_timezone_policy().is_some();
    let can_save = s.can_save_edit();
    let cannot_save_hint = if !can_save {
        if edit.name.trim().is_empty() {
            Some("Give it a name".to_string())
        } else if !timezone_valid {
            Some("Enter a valid IANA timezone, like America/New_York".to_string())
        } else if !schedule.reading_valid {
            Some(schedule.reading_text.clone())
        } else {
            Some("It needs a name and a time it can keep".to_string())
        }
    } else {
        None
    };
    Some(EditReminderSnapshot {
        reminder_id: edit.reminder_id.clone(),
        profile_id,
        profile_name,
        kind: edit.kind.wire(),
        name: edit.name.clone(),
        dosage: edit.dosage.clone(),
        instructions: edit.instructions.clone(),
        schedule,
        timezone_policy: if edit.timezone_fixed {
            "fixed_zone"
        } else {
            "follow_local_clock"
        },
        timezone_zone_id: edit.timezone_zone_id.clone(),
        timezone_valid,
        tags: edit.tags.clone(),
        tags_text: format_tags_text(&edit.tags),
        is_appointment: edit.is_appointment(),
        can_save,
        cannot_save_hint,
    })
}

fn reminders_empty_text(
    tab: ReminderKind,
    filter: RemindersFilter,
    has_any_of_kind: bool,
) -> String {
    if !has_any_of_kind {
        return match tab {
            ReminderKind::Medication => "No medications yet. Add one.".to_string(),
            ReminderKind::Task => "No tasks yet. Add one.".to_string(),
        };
    }
    match (tab, filter) {
        (ReminderKind::Task, RemindersFilter::Recurring) => {
            "No recurring tasks. Choose another filter above to see your other tasks.".to_string()
        }
        (ReminderKind::Task, RemindersFilter::Appointments) => {
            "No appointments yet. Add a task and mark it as an appointment.".to_string()
        }
        (ReminderKind::Task, RemindersFilter::Backlog) => "No backlog tasks.".to_string(),
        (ReminderKind::Task, RemindersFilter::Once) => "No one-time tasks.".to_string(),
        (ReminderKind::Medication, RemindersFilter::Recurring) => {
            "No recurring medications.".to_string()
        }
        (ReminderKind::Medication, RemindersFilter::AsNeeded) => {
            "No as-needed medications.".to_string()
        }
        (ReminderKind::Medication, RemindersFilter::Backlog) => {
            "No backlog medications.".to_string()
        }
        (ReminderKind::Medication, RemindersFilter::Once) => {
            "No one-time medications.".to_string()
        }
        _ => "No reminders yet. Add one.".to_string(),
    }
}

fn build_reminders(s: &UiState, data: &Data, profile_id: &str, now: i64) -> RemindersSnapshot {
    let tab = s.reminders_tab;
    let current_filter = s.reminders_filter();
    let active_all: Vec<_> = data
        .reminders_for_profile(profile_id)
        .into_iter()
        .filter(|r| r.active)
        .collect();
    let medications_count = active_all
        .iter()
        .filter(|r| r.kind == ReminderKind::Medication)
        .count();
    let tasks_count = active_all
        .iter()
        .filter(|r| r.kind == ReminderKind::Task)
        .count();
    let kind_reminders: Vec<_> = active_all.into_iter().filter(|r| r.kind == tab).collect();

    let count_for = |f: RemindersFilter| kind_reminders.iter().filter(|r| f.matches(r)).count();

    let candidate_filters: Vec<RemindersFilter> = match tab {
        ReminderKind::Task => vec![
            RemindersFilter::Recurring,
            RemindersFilter::Appointments,
            RemindersFilter::Backlog,
            RemindersFilter::Once,
            RemindersFilter::All,
        ],
        ReminderKind::Medication => {
            let mut opts = vec![
                RemindersFilter::All,
                RemindersFilter::Recurring,
                RemindersFilter::AsNeeded,
            ];
            if count_for(RemindersFilter::Backlog) > 0
                || current_filter == RemindersFilter::Backlog
            {
                opts.push(RemindersFilter::Backlog);
            }
            if count_for(RemindersFilter::Once) > 0 || current_filter == RemindersFilter::Once {
                opts.push(RemindersFilter::Once);
            }
            opts
        }
    };
    let filters: Vec<RemindersFilterOptionSnapshot> = candidate_filters
        .into_iter()
        .map(|f| RemindersFilterOptionSnapshot {
            filter: f.wire(),
            label: f.label(),
            count: count_for(f),
            active: f == current_filter,
        })
        .collect();

    let mut list: Vec<_> = kind_reminders
        .iter()
        .copied()
        .filter(|r| current_filter.matches(r))
        .collect();
    if matches!(
        current_filter,
        RemindersFilter::Once | RemindersFilter::Appointments
    ) {
        list.sort_by(|a, b| {
            let rank = |s: &ScheduleTimes| match s {
                ScheduleTimes::Once { at } if *at >= now => (0u8, *at),
                ScheduleTimes::Once { at } => (2u8, i64::MAX - (*at).max(0)),
                _ => (1u8, 0i64),
            };
            let (rank_a, key_a) = rank(&a.schedule);
            let (rank_b, key_b) = rank(&b.schedule);
            rank_a
                .cmp(&rank_b)
                .then_with(|| key_a.cmp(&key_b))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then_with(|| a.id.cmp(&b.id))
        });
    } else {
        list.sort_by_cached_key(|r| (r.name.to_lowercase(), r.id.clone()));
    }

    let editing_id = s.editing.as_ref().map(|e| e.reminder_id.as_str());
    let items: Vec<ReminderItemSnapshot> = list
        .into_iter()
        .map(|r| {
            let key = format!("reminder-{}", r.id);
            let phase = reminder_phase_in_zone(r, now, &s.zone);
            let (phase_wire, phase_text, paused) = match phase {
                ReminderPhase::Active => ("active", "", false),
                ReminderPhase::Paused(_) => ("paused", "Paused", true),
                ReminderPhase::CourseCompleted => ("course_completed", "Course completed", false),
                ReminderPhase::Stopped => ("stopped", "Stopped", false),
            };
            let title = match &r.dosage {
                Some(d) => format!("{} · {d}", r.name),
                None => r.name.clone(),
            };
            let confirm_stop = s.confirm_stop.as_deref() == Some(r.id.as_str());
            let actions = reminder_actions(r, phase)
                .into_iter()
                .map(|action| {
                    let confirming = action == ReminderAction::Stop && confirm_stop;
                    let label = match action {
                        ReminderAction::Pause => "Pause",
                        ReminderAction::Resume => "Resume",
                        ReminderAction::Stop if confirming => "Stop for good?",
                        ReminderAction::Stop => "Stop",
                    };
                    ReminderActionSnapshot {
                        action: action.wire(),
                        label,
                        confirming,
                    }
                })
                .collect();
            let (timezone_policy, timezone_zone_id, timezone_label) = match &r.timezone_policy {
                TimezonePolicy::FollowLocalClock => ("follow_local_clock", None, None),
                TimezonePolicy::FixedZone { zone_id } => {
                    let trimmed = zone_id.trim();
                    let z = (!trimmed.is_empty()).then(|| trimmed.to_string());
                    ("fixed_zone", z.clone(), z)
                }
            };
            let eff_zone = effective_zone(r, &s.zone);
            ReminderItemSnapshot {
                key,
                id: r.id.clone(),
                name: r.name.clone(),
                dosage: r.dosage.clone(),
                instructions: r.instructions.clone(),
                title,
                kind: r.kind.wire(),
                schedule_text: words::schedule(&r.schedule, &eff_zone),
                timezone_policy,
                timezone_zone_id,
                timezone_label,
                tags: r.tags.clone(),
                is_appointment: is_appointment(r),
                phase: phase_wire,
                phase_text,
                paused,
                editing: editing_id == Some(r.id.as_str()),
                in_flight: false,
                waiting_word: None,
                confirm_stop,
                actions,
            }
        })
        .collect();
    let empty_text = items
        .is_empty()
        .then(|| reminders_empty_text(tab, current_filter, !kind_reminders.is_empty()));
    RemindersSnapshot {
        tab: tab.wire(),
        filter: current_filter.wire(),
        medications_count,
        tasks_count,
        filters,
        empty_text,
        items,
        editing: build_edit_reminder(s, data, now),
        supply_check: build_supply_check(s, data, profile_id, tab, now),
    }
}

pub const MAX_SUPPLY_CHECK_DAYS: i32 = 365;

fn build_supply_check(
    s: &UiState,
    data: &Data,
    profile_id: &str,
    tab: ReminderKind,
    now: i64,
) -> SupplyCheckSnapshot {
    let parsed_days = s
        .supply_check_days
        .trim()
        .parse::<i32>()
        .ok()
        .filter(|&d| (1..=MAX_SUPPLY_CHECK_DAYS).contains(&d));
    let days_valid = parsed_days.is_some();
    let error_text = (!days_valid).then_some("Type a whole number of days from 1 to 365");

    let items = if s.supply_check_open && tab == ReminderKind::Medication {
        if let Some(days) = parsed_days {
            let from_ms = now;
            let to_ms = plus_days_at_same_time(now, i64::from(days), &s.zone)
                .saturating_sub(1)
                .max(from_ms);
            data.supply_needed_for_profile(profile_id, from_ms, to_ms, &s.zone)
                .into_iter()
                .map(|n| {
                    let occurrences_text = if n.occurrence_count == 1 {
                        "1 occurrence".to_string()
                    } else {
                        format!("{} occurrences", n.occurrence_count)
                    };
                    let units_needed_text = format!("{} needed", words::units_with_word(n.units_needed));
                    let on_hand_text = n.pills_remaining.map_or_else(
                        || "Supply not tracked".to_string(),
                        |rem| format!("{} on hand", words::units(rem)),
                    );
                    let (status_text, status_tone) = match n.shortfall_units {
                        None => ("Not tracked".to_string(), "neutral"),
                        Some(short) if short <= 1e-9 => ("Enough".to_string(), "success"),
                        Some(short) => (format!("Short {}", words::units(short)), "danger"),
                    };
                    SupplyNeedSnapshot {
                        key: format!("supply-{}", n.reminder_id),
                        reminder_id: n.reminder_id,
                        name: n.name,
                        dosage: n.dosage,
                        occurrence_count: n.occurrence_count,
                        occurrences_text,
                        units_needed: n.units_needed,
                        units_needed_text,
                        pills_remaining: n.pills_remaining,
                        on_hand_text,
                        shortfall_units: n.shortfall_units,
                        status_text,
                        status_tone,
                    }
                })
                .collect()
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    let empty_text = (s.supply_check_open
        && tab == ReminderKind::Medication
        && days_valid
        && items.is_empty())
    .then_some("No scheduled medications due in this window.");

    SupplyCheckSnapshot {
        open: s.supply_check_open && tab == ReminderKind::Medication,
        days_text: s.supply_check_days.clone(),
        days: parsed_days,
        days_valid,
        error_text,
        empty_text,
        items,
    }
}

fn connection_status_text(s: &UiState) -> Option<String> {
    if !s.connected {
        let msg = match s.pending_count {
            0 => "Offline — changes save locally and sync when reconnected".to_string(),
            1 => "Offline — 1 pending change will sync when reconnected".to_string(),
            n => format!("Offline — {n} pending changes will sync when reconnected"),
        };
        return Some(msg);
    }
    if s.pending_count > 0 {
        return Some(if s.pending_count == 1 {
            "Syncing 1 pending change…".to_string()
        } else {
            format!("Syncing {} pending changes…", s.pending_count)
        });
    }
    None
}

impl Snapshot {
    pub fn from_state(s: &UiState) -> Snapshot {
        let now = s.now();
        let (phase, phase_problem) = match &s.phase {
            Phase::Starting => ("starting", None),
            Phase::SignedOut { problem } => ("signed_out", problem.clone()),
            Phase::SignedIn => ("signed_in", None),
        };
        let auth_error = s.auth.problem.clone().or(phase_problem);
        let connection_status = connection_status_text(s);
        let loading_message = s
            .problem
            .clone()
            .unwrap_or_else(|| "Opening local encrypted store…".to_string());

        let (
            badges,
            today_snap,
            catch_up_snap,
            backlog_snap,
            proposals_snap,
            reminders_snap,
            plans_snap,
        ) = if let Some(data) = s.data.as_ref() {
            let profile_id = s.resolved_active_profile_id();
            let today_data = s.today().expect("data is decoded");
            let late = catch_up(data, &profile_id, now, &s.zone);
            let loose = backlog(data, &profile_id);
            let notices = proposals(data, &profile_id, now, &s.zone);
            let plan_groups = plan_proposals_for_profile(data, &profile_id, now, &s.zone);
            let plans_snap = build_plans(s, &plan_groups);
            let plan_proposals_count = plans_snap.pending_proposals_count;
            let badges = BadgesSnapshot {
                catch_up: total(&late),
                backlog: loose.len(),
                proposals: notices.len() + plan_proposals_count,
                plan_proposals: plan_proposals_count,
                medications: today_data.to_do(ReminderKind::Medication),
                tasks: today_data.to_do(ReminderKind::Task),
            };
            (
                badges,
                Some(build_today(s, data, &today_data, now)),
                Some(build_catch_up(s, data, &late)),
                Some(build_backlog(s, &loose, now)),
                Some(build_proposals(s, &notices, &plan_groups)),
                Some(build_reminders(s, data, &profile_id, now)),
                plans_snap,
            )
        } else {
            (
                BadgesSnapshot {
                    catch_up: 0,
                    backlog: 0,
                    proposals: 0,
                    plan_proposals: 0,
                    medications: 0,
                    tasks: 0,
                },
                None,
                None,
                None,
                None,
                None,
                build_plans(s, &[]),
            )
        };

        Snapshot {
            phase,
            auth_error: auth_error.clone(),
            auth: AuthSnapshot {
                email: s.auth.email.clone(),
                code: s.auth.code.clone(),
                recovery_key: s.auth.recovery_key.clone(),
                code_sent: s.auth.code_sent,
                busy: s.auth.busy,
                problem: auth_error,
            },
            user_email: s.user_email.clone(),
            recovery_key: s.recovery_key.clone(),
            already_running: s.already_running,
            connected: s.connected,
            pending_count: s.pending_count,
            connection_status,
            problem: s.problem.clone().or_else(|| s.sync_warning.clone()),
            auth_problem: s.sync_warning.clone(),
            has_data: s.data.is_some(),
            loading_message,
            screen: screen_wire(s.screen),
            now_ms: now,
            zone: s.zone.iana_name().unwrap_or("UTC").to_string(),
            toast: s.toast.as_ref().map(|t| ToastSnapshot {
                text: t.text.clone(),
                failed: t.failed,
            }),
            profiles: build_profiles(s),
            spacing_rules: build_spacing_rules(s),
            plans: plans_snap,
            templates: build_templates(s),
            badges,
            today: today_snap,
            catch_up: catch_up_snap,
            backlog: backlog_snap,
            proposals: proposals_snap,
            add: build_add(s, now),
            reminders: reminders_snap,
        }
    }
}

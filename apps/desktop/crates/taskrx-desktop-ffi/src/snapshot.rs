//! Full serialized snapshot of `UiState` for the Qt6/QML frontend.

use serde::Serialize;
use taskrx_core::batch::{batch_slots, batch_text};
use taskrx_core::domain::{
    InstanceStatus, ReminderAction, ReminderKind, ReminderPhase, reminder_actions, reminder_phase,
};
use taskrx_core::timeline::TimelineRow;
use taskrx_desktop_service::data::Data;
use taskrx_desktop_service::screens::backlog::{BacklogEntry, backlog, just_recorded};
use taskrx_desktop_service::screens::catch_up::{CatchUpDay, catch_up, total};
use taskrx_desktop_service::screens::proposals::{NoticeView, proposals};
use taskrx_desktop_service::screens::timing::{
    GapUnit, IntervalUnit, TimingKind, in_the_past, read_form,
};
use taskrx_desktop_service::screens::today::{AsNeeded, Row, Today};

use crate::state::{Phase, Screen, UiState, row_key};
use crate::words;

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
    pub badges: BadgesSnapshot,
    pub today: Option<TodaySnapshot>,
    pub catch_up: Option<CatchUpSnapshot>,
    pub backlog: Option<BacklogSnapshot>,
    pub proposals: Option<ProposalsSnapshot>,
    pub add: AddSnapshot,
    pub reminders: Option<RemindersSnapshot>,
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
    pub scheduled_time_ms: i64,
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
pub struct TimingSnapshot {
    pub reminder_id: String,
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
    pub reading_text: String,
    pub reading_valid: bool,
    pub in_the_past: bool,
    pub past_warning: Option<&'static str>,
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
pub struct ProposalsSnapshot {
    pub empty_text: Option<&'static str>,
    pub notices: Vec<NoticeSnapshot>,
}

#[derive(Debug, Serialize)]
pub struct AddSnapshot {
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
    pub saving: bool,
    pub waiting_word: Option<&'static str>,
    pub can_save: bool,
    pub cannot_save_hint: Option<&'static str>,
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
    pub title: String,
    pub kind: &'static str,
    pub schedule_text: String,
    pub phase: &'static str,
    pub phase_text: &'static str,
    pub paused: bool,
    pub in_flight: bool,
    pub waiting_word: Option<&'static str>,
    pub confirm_stop: bool,
    pub actions: Vec<ReminderActionSnapshot>,
}

#[derive(Debug, Serialize)]
pub struct RemindersSnapshot {
    pub empty_text: Option<&'static str>,
    pub items: Vec<ReminderItemSnapshot>,
}

pub fn timing_kind_wire(kind: TimingKind) -> &'static str {
    match kind {
        TimingKind::Daily => "daily",
        TimingKind::Weekly => "weekly",
        TimingKind::Monthly => "monthly",
        TimingKind::Interval => "interval",
        TimingKind::Once => "once",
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

fn build_today_row(s: &UiState, r: &Row, task: bool) -> TimelineRowSnapshot {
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
    }
}

fn build_late_row(s: &UiState, r: &TimelineRow) -> TimelineRowSnapshot {
    let key = row_key(&r.reminder_id, r.scheduled_time);
    let task = r.kind == ReminderKind::Task;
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

    let raw_meds: Vec<TimelineRow> = today.medications.iter().map(|r| r.row.clone()).collect();
    let slots = batch_slots(&raw_meds)
        .into_iter()
        .map(|(scheduled_time_ms, rows)| {
            let names: Vec<String> = rows.iter().map(|r| r.name.clone()).collect();
            let text = batch_text(&names);
            BatchSlotSnapshot {
                scheduled_time_ms,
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
        .map(|r| build_today_row(s, r, false))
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
        .map(|r| build_today_row(s, r, true))
        .collect();
    let due_today: Vec<TimelineRowSnapshot> = today
        .due_today
        .iter()
        .filter(|r| visible(s, r))
        .map(|r| build_today_row(s, r, true))
        .collect();
    let upcoming: Vec<TaskDaySnapshot> = today
        .upcoming
        .iter()
        .filter_map(|day| {
            let rows: Vec<TimelineRowSnapshot> = day
                .rows
                .iter()
                .filter(|r| visible(s, r))
                .map(|r| build_today_row(s, r, true))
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

fn build_catch_up(s: &UiState, days: &[CatchUpDay]) -> CatchUpSnapshot {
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
                rows: d.rows.iter().map(|r| build_late_row(s, r)).collect(),
            })
            .collect(),
    }
}

fn build_timing(s: &UiState, now: i64) -> Option<TimingSnapshot> {
    let reminder_id = s.timing.reminder.as_ref()?.clone();
    let is_medication = s.timing_is_medication();
    let t = &s.timing;
    let reading = read_form(&t.form(), now, &s.zone);
    let (reading_text, reading_valid, past) = match &reading {
        Ok(schedule) => (
            words::schedule(schedule, &s.zone),
            true,
            in_the_past(schedule, now),
        ),
        Err(problem) => (problem.words().to_string(), false, false),
    };
    Some(TimingSnapshot {
        reminder_id,
        is_medication,
        kind: timing_kind_wire(t.kind),
        offered_kinds: TimingKind::offered(is_medication)
            .map(|k| TimingKindOption {
                kind: timing_kind_wire(k),
                label: k.label(),
            })
            .collect(),
        times: t.times.clone(),
        days_of_week: t.days_of_week.clone(),
        days_of_month: t.days_of_month.clone(),
        every: t.every.clone(),
        unit: interval_unit_wire(t.unit),
        offered_units: IntervalUnit::ALL
            .iter()
            .map(|&u| TimingUnitOption {
                unit: interval_unit_wire(u),
                label: u.label(),
            })
            .collect(),
        date: t.date.clone(),
        at: t.at.clone(),
        gap: t.gap.clone(),
        gap_unit: gap_unit_wire(t.gap_unit),
        offered_gap_units: GapUnit::ALL
            .iter()
            .map(|&u| TimingUnitOption {
                unit: gap_unit_wire(u),
                label: u.label(),
            })
            .collect(),
        limit: t.limit.clone(),
        reading_text,
        reading_valid,
        in_the_past: past,
        past_warning: past.then_some("That is in the past: nothing will fire for it."),
        submit_label: if t.kind == TimingKind::AsNeeded {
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

fn build_proposals(s: &UiState, notices: &[NoticeView]) -> ProposalsSnapshot {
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
    ProposalsSnapshot {
        empty_text: notices.is_empty().then_some("No notices waiting."),
        notices: items,
    }
}

fn build_add(s: &UiState) -> AddSnapshot {
    let a = &s.adding;
    let draft = s.draft();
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
    let can_save = s.can_save();
    let cannot_save_hint = if has_reading && !can_save {
        Some("It needs a name and a time it can keep")
    } else {
        None
    };
    AddSnapshot {
        phrase: a.phrase.clone(),
        has_reading,
        understood,
        reasons,
        warning_text,
        kind: draft.as_ref().map(|d| d.kind.wire()),
        name: a.name.clone(),
        dosage: a.dosage.clone(),
        instructions: a.instructions.clone(),
        schedule_text: draft.as_ref().map(|d| words::schedule(&d.schedule, &s.zone)),
        saving: false,
        waiting_word: None,
        can_save,
        cannot_save_hint,
    }
}

fn build_reminders(s: &UiState, data: &Data, now: i64) -> RemindersSnapshot {
    let mut list: Vec<_> = data.reminders.iter().filter(|r| r.active).collect();
    list.sort_by_cached_key(|r| (r.kind == ReminderKind::Task, r.name.to_lowercase()));
    let items = list
        .into_iter()
        .map(|r| {
            let key = format!("reminder-{}", r.id);
            let phase = reminder_phase(r, now);
            let (phase_wire, phase_text, paused) = match phase {
                ReminderPhase::Active => ("active", "", false),
                ReminderPhase::Paused(_) => ("paused", "Paused", true),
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
            ReminderItemSnapshot {
                key,
                id: r.id.clone(),
                name: r.name.clone(),
                dosage: r.dosage.clone(),
                title,
                kind: r.kind.wire(),
                schedule_text: words::schedule(&r.schedule, &s.zone),
                phase: phase_wire,
                phase_text,
                paused,
                in_flight: false,
                waiting_word: None,
                confirm_stop,
                actions,
            }
        })
        .collect();
    RemindersSnapshot {
        empty_text: data
            .reminders
            .iter()
            .all(|r| !r.active)
            .then_some("No reminders yet. Add one."),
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

        let (badges, today_snap, catch_up_snap, backlog_snap, proposals_snap, reminders_snap) =
            if let Some(data) = s.data.as_ref() {
                let today_data = s.today().expect("data is decoded");
                let late = catch_up(data, now, &s.zone);
                let loose = backlog(data);
                let notices = proposals(data, now, &s.zone);
                let badges = BadgesSnapshot {
                    catch_up: total(&late),
                    backlog: loose.len(),
                    proposals: notices.len(),
                    medications: today_data.to_do(ReminderKind::Medication),
                    tasks: today_data.to_do(ReminderKind::Task),
                };
                (
                    badges,
                    Some(build_today(s, data, &today_data, now)),
                    Some(build_catch_up(s, &late)),
                    Some(build_backlog(s, &loose, now)),
                    Some(build_proposals(s, &notices)),
                    Some(build_reminders(s, data, now)),
                )
            } else {
                (
                    BadgesSnapshot {
                        catch_up: 0,
                        backlog: 0,
                        proposals: 0,
                        medications: 0,
                        tasks: 0,
                    },
                    None,
                    None,
                    None,
                    None,
                    None,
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
            badges,
            today: today_snap,
            catch_up: catch_up_snap,
            backlog: backlog_snap,
            proposals: proposals_snap,
            add: build_add(s),
            reminders: reminders_snap,
        }
    }
}

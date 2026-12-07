//! All 14 deterministic headless scenes, backed by an in-memory encrypted `EventStore`.

use serde::Deserialize;
use taskrx_core::domain::{InstanceStatus, ReminderKind};
use taskrx_core::events::{
    LegacyInstance, LegacyNotice, LegacyReminder, LegacySnapshot, MasterKey,
};
use taskrx_desktop_service::connection::Event;
use taskrx_desktop_service::screens::timing::TimingKind;

use crate::host::SceneBackend;
use crate::state::{AuthState, Phase, Screen, UiState};

const SCENE_DAY: &str = include_str!("../scenes/day.json");
const SCENE_EMAIL: &str = "alex@example.com";

pub const SCENE_NAMES: [&str; 14] = [
    "day",
    "all",
    "tasks",
    "catch-up",
    "backlog",
    "backlog-again",
    "backlog-time",
    "backlog-as-needed",
    "today-taken",
    "notices",
    "add",
    "reminders",
    "signed-out",
    "offline",
];

#[derive(Deserialize)]
struct SceneDayFile {
    now: i64,
    zone: Option<String>,
    #[serde(default)]
    reminders: Vec<LegacyReminder>,
    #[serde(default)]
    instances: Vec<LegacyInstance>,
    #[serde(default)]
    notices: Vec<LegacyNotice>,
}

fn scene_recovery_key() -> String {
    MasterKey::from_bytes([0x42; 32]).to_recovery_key()
}

pub fn load_scene(s: &mut UiState, name: &str) -> bool {
    let f: fn(&mut UiState) = match name {
        "day" => scene_day,
        "all" => scene_all,
        "tasks" => scene_tasks,
        "catch-up" => scene_catch_up,
        "backlog" => scene_backlog,
        "backlog-again" => scene_backlog_again,
        "backlog-time" => scene_backlog_time,
        "backlog-as-needed" => scene_backlog_as_needed,
        "today-taken" => scene_today_taken,
        "notices" => scene_notices,
        "add" => scene_add,
        "reminders" => scene_reminders,
        "signed-out" => scene_signed_out,
        "offline" => scene_offline,
        _ => return false,
    };
    s.reset_for_scene();
    f(s);
    s.drawn_tick = s.now() / 30_000;
    true
}

fn load_day_with_extra_instance(s: &mut UiState, extra: Option<LegacyInstance>) {
    let parsed: SceneDayFile = serde_json::from_str(SCENE_DAY).expect("the scene's JSON");
    s.fixed_now = Some(parsed.now);
    if let Some(zone) = parsed
        .zone
        .as_deref()
        .and_then(|z| jiff::tz::TimeZone::get(z).ok())
    {
        s.zone = zone;
    }

    let mut instances = parsed.instances;
    if let Some(inst) = extra {
        instances.push(inst);
    }

    let snapshot = LegacySnapshot {
        reminders: parsed.reminders,
        instances,
        notices: parsed.notices,
        watch_sources: Vec::new(),
    };
    let rk = scene_recovery_key();
    let (backend, initial) = SceneBackend::from_snapshot(
        "user_scene",
        SCENE_EMAIL,
        rk.clone(),
        &snapshot,
        parsed.now,
    )
    .expect("scene EventStore initializes");

    s.backend = Some(backend);
    s.phase = Phase::SignedIn;
    s.user_email = Some(SCENE_EMAIL.to_string());
    s.recovery_key = Some(rk);
    s.on_event(Event::Connected(true));
    s.on_event(Event::Data {
        data: initial.data,
        pending_count: initial.pending_count,
        seq: initial.seq,
    });
}

/// The made-up day the headless scenes draw: signed in, connected, in-memory `EventStore`.
fn scene_day(s: &mut UiState) {
    load_day_with_extra_instance(s, None);
}

fn scene_tasks(s: &mut UiState) {
    scene_day(s);
    s.kind = Some(ReminderKind::Task);
}

fn scene_all(s: &mut UiState) {
    scene_day(s);
    s.hide_done = false;
}

fn scene_catch_up(s: &mut UiState) {
    scene_day(s);
    s.screen = Screen::CatchUp;
}

fn scene_backlog(s: &mut UiState) {
    scene_day(s);
    s.screen = Screen::Backlog;
}

/// Backlog with Record again pressed once on the item recorded two minutes ago.
fn scene_backlog_again(s: &mut UiState) {
    scene_backlog(s);
    s.confirm_again = Some("r8".to_string());
}

/// Backlog with "Give it a time" open on the task, set to weekly.
fn scene_backlog_time(s: &mut UiState) {
    scene_backlog(s);
    s.toggle_timing("r7");
    s.set_timing_kind(TimingKind::Weekly);
}

/// Backlog with "Give it a time" open on the medication, set to As needed.
fn scene_backlog_as_needed(s: &mut UiState) {
    scene_backlog(s);
    s.toggle_timing("r8");
    s.set_timing_kind(TimingKind::AsNeeded);
}

/// Today with an Ibuprofen dose taken a minute ago, on any device: Take now's place says so.
fn scene_today_taken(s: &mut UiState) {
    let parsed: SceneDayFile = serde_json::from_str(SCENE_DAY).expect("the scene's JSON");
    let at = parsed.now - 60_000;
    load_day_with_extra_instance(
        s,
        Some(LegacyInstance {
            id: "i_r3_taken".into(),
            reminder_id: "r3".into(),
            user_id: "user_scene".into(),
            reminder_kind: ReminderKind::Medication,
            scheduled_time: at,
            status: InstanceStatus::Completed,
            completed_at: Some(at),
            snoozed_until: None,
            snooze_count: 0,
            notes: None,
            units_consumed: None,
            created_at: at,
            updated_at: at,
        }),
    );
    s.as_needed_expanded = true;
}

fn scene_notices(s: &mut UiState) {
    scene_day(s);
    s.screen = Screen::Proposals;
}

fn scene_add(s: &mut UiState) {
    scene_day(s);
    s.screen = Screen::Add;
    s.adding.phrase = "Amoxicillin 500mg three times a day for 10 days".to_string();
    s.read_phrase();
}

fn scene_reminders(s: &mut UiState) {
    scene_day(s);
    s.screen = Screen::Reminders;
}

fn scene_signed_out(s: &mut UiState) {
    s.phase = Phase::SignedOut { problem: None };
    s.auth = AuthState::default();
}

fn scene_offline(s: &mut UiState) {
    scene_day(s);
    s.on_event(Event::Connected(false));
}

//! All 14 deterministic headless scenes, matching the original desktop Companion scenes.

use serde_json::Value;
use taskrx_desktop_core::domain::ReminderKind;
use taskrx_desktop_service::connection::{Event, Table};
use taskrx_desktop_service::screens::timing::TimingKind;

use crate::state::{Phase, Screen, UiState};

const SCENE_DAY: &str = include_str!("../scenes/day.json");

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

/// The made-up day the headless scenes draw: signed in, connected, no host.
fn scene_day(s: &mut UiState) {
    let day: Value = serde_json::from_str(SCENE_DAY).expect("the scene's JSON");
    s.fixed_now = day["now"].as_i64();
    if let Some(zone) = day["zone"]
        .as_str()
        .and_then(|z| jiff::tz::TimeZone::get(z).ok())
    {
        s.zone = zone;
    }
    s.phase = Phase::SignedIn;
    s.on_event(Event::Connected(true));
    s.on_event(Event::List(Table::Reminders, day["reminders"].clone()));
    s.on_event(Event::List(Table::Instances, day["instances"].clone()));
    s.on_event(Event::List(Table::Notices, day["notices"].clone()));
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
    scene_day(s);
    let day: Value = serde_json::from_str(SCENE_DAY).expect("the scene's JSON");
    let at = day["now"].as_i64().unwrap_or_default() - 60_000;
    let mut instances = day["instances"].as_array().cloned().unwrap_or_default();
    instances.push(serde_json::json!({
        "_id": "srv_i_r3_taken", "localId": "i_r3_taken", "userId": "user_scene",
        "reminderId": "srv_r3", "reminderKind": "medication", "scheduledTime": at,
        "status": "completed", "completedAt": at, "snoozeCount": 0, "createdAt": at,
        "updatedAt": at
    }));
    s.on_event(Event::List(Table::Instances, Value::Array(instances)));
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
}

fn scene_offline(s: &mut UiState) {
    scene_day(s);
    s.on_event(Event::Connected(false));
}

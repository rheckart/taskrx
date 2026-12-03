use std::ffi::{CStr, CString, c_void};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use taskrx_desktop_core::sync::push::{PushCall, Wire, functions};
use taskrx_desktop_ffi::host::Backend;
use taskrx_desktop_ffi::scenes::SCENE_NAMES;
use taskrx_desktop_ffi::state::SETTLE_MS;
use taskrx_desktop_ffi::{
    TaskRxApp, taskrx_app_dispatch_json, taskrx_app_free, taskrx_app_list_scenes_json,
    taskrx_app_load_scene, taskrx_app_new, taskrx_app_set_notify, taskrx_app_snapshot_json,
    taskrx_app_tick, taskrx_string_free,
};
use taskrx_desktop_service::connection::{Event, Table};

#[derive(Default)]
struct FakeBackend {
    calls: Mutex<Vec<(u64, PushCall)>>,
    next_ticket: AtomicU64,
    user: Mutex<Option<String>>,
}

impl FakeBackend {
    fn signed_in(user: &str) -> Arc<Self> {
        Arc::new(FakeBackend {
            calls: Mutex::new(Vec::new()),
            next_ticket: AtomicU64::new(1),
            user: Mutex::new(Some(user.to_string())),
        })
    }

    fn take_calls(&self) -> Vec<(u64, PushCall)> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }
}

impl Backend for FakeBackend {
    fn user_id(&self) -> Option<String> {
        self.user.lock().unwrap().clone()
    }

    fn write(&self, call: PushCall) -> Option<u64> {
        let ticket = self.next_ticket.fetch_add(1, Ordering::SeqCst);
        self.calls.lock().unwrap().push((ticket, call));
        Some(ticket)
    }

    fn cancel_sign_in(&self) {}
    fn sign_in(&self) {}
    fn sign_out(&self) {}
    fn disconnect(&self) {}
}

fn call_arg<'a>(call: &'a PushCall, key: &str) -> Option<&'a Wire> {
    call.args.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

unsafe fn take_c_string(ptr: *mut std::ffi::c_char) -> String {
    assert!(!ptr.is_null(), "expected non-null C string");
    let s = unsafe { CStr::from_ptr(ptr) }.to_str().unwrap().to_string();
    unsafe { taskrx_string_free(ptr) };
    s
}

unsafe fn snapshot(app: *mut TaskRxApp) -> Value {
    let raw = unsafe { take_c_string(taskrx_app_snapshot_json(app)) };
    serde_json::from_str(&raw).expect("valid snapshot JSON")
}

unsafe fn dispatch(app: *mut TaskRxApp, action: Value) {
    let c = CString::new(action.to_string()).unwrap();
    unsafe { taskrx_app_dispatch_json(app, c.as_ptr()) };
}

unsafe fn load_scene(app: *mut TaskRxApp, name: &str) -> bool {
    let c = CString::new(name).unwrap();
    unsafe { taskrx_app_load_scene(app, c.as_ptr()) }
}

unsafe fn attach_backend(app: *mut TaskRxApp, backend: Arc<FakeBackend>) {
    let app_ref = unsafe { &*app };
    app_ref.inner.state.lock().unwrap().backend = Some(backend);
}

unsafe fn emit_event(app: *mut TaskRxApp, event: Event) {
    let app_ref = unsafe { &*app };
    app_ref.inner.update(|s| s.on_event(event));
}

#[test]
fn c_abi_null_safety_and_notify_callback_without_deadlock() {
    unsafe {
        taskrx_app_free(std::ptr::null_mut());
        taskrx_string_free(std::ptr::null_mut());
        taskrx_app_tick(std::ptr::null_mut());
        taskrx_app_dispatch_json(std::ptr::null_mut(), std::ptr::null());
        assert!(taskrx_app_snapshot_json(std::ptr::null_mut()).is_null());
        assert!(!taskrx_app_load_scene(std::ptr::null_mut(), std::ptr::null()));

        let app = taskrx_app_new();
        assert!(!app.is_null());
        assert!(!taskrx_app_load_scene(app, std::ptr::null()));
        assert!(!load_scene(app, "does-not-exist"));

        struct Ctx {
            app: *mut TaskRxApp,
            calls: AtomicUsize,
        }
        unsafe extern "C" fn on_notify(user_data: *mut c_void) {
            let ctx = unsafe { &*(user_data as *const Ctx) };
            ctx.calls.fetch_add(1, Ordering::SeqCst);
            // Calling snapshot_json synchronously inside notify must NOT deadlock.
            let snap = unsafe { snapshot(ctx.app) };
            assert!(snap.get("phase").is_some());
        }

        let ctx = Box::new(Ctx {
            app,
            calls: AtomicUsize::new(0),
        });
        let ctx_ptr = &*ctx as *const Ctx as *mut c_void;
        taskrx_app_set_notify(app, Some(on_notify), ctx_ptr);

        assert!(load_scene(app, "day"));
        assert_eq!(ctx.calls.load(Ordering::SeqCst), 1);

        // Invalid JSON triggers error toast and notify without panicking.
        let bad = CString::new("{not valid").unwrap();
        taskrx_app_dispatch_json(app, bad.as_ptr());
        assert_eq!(ctx.calls.load(Ordering::SeqCst), 2);
        let snap = snapshot(app);
        assert_eq!(snap["toast"]["failed"], true);

        taskrx_app_set_notify(app, None, std::ptr::null_mut());
        taskrx_app_free(app);
    }
}

#[test]
fn list_scenes_and_all_14_scenes_load_with_valid_snapshots() {
    unsafe {
        let list_raw = take_c_string(taskrx_app_list_scenes_json());
        let list: Vec<String> = serde_json::from_str(&list_raw).unwrap();
        assert_eq!(list.len(), 14);
        for name in SCENE_NAMES {
            assert!(list.contains(&name.to_string()), "missing scene {name}");
        }

        let app = taskrx_app_new();
        for name in &list {
            assert!(load_scene(app, name), "failed to load {name}");
            let snap = snapshot(app);
            assert!(snap["now_ms"].is_i64(), "{name}: now_ms");
            assert!(snap["zone"].is_string(), "{name}: zone");
            assert!(snap["add"].is_object(), "{name}: add");
        }

        // Spot-check key scenes against expected state.
        assert!(load_scene(app, "day"));
        let day = snapshot(app);
        assert_eq!(day["phase"], "signed_in");
        assert_eq!(day["connected"], true);
        assert_eq!(day["has_data"], true);
        assert_eq!(day["screen"], "today");
        assert_eq!(day["today"]["tab"], "medication");
        assert_eq!(day["today"]["hide_done"], true);
        assert_eq!(day["today"]["as_needed"].as_array().unwrap().len(), 1);
        assert_eq!(day["badges"]["backlog"], 2);
        assert_eq!(day["badges"]["proposals"], 2);
        assert!(day["badges"]["catch_up"].as_u64().unwrap() > 0);
        assert!(day["today"]["medications"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["is_next"] == true));

        assert!(load_scene(app, "all"));
        let all = snapshot(app);
        assert_eq!(all["today"]["hide_done"], false);
        assert!(
            all["today"]["medications"].as_array().unwrap().len()
                > day["today"]["medications"].as_array().unwrap().len()
        );

        assert!(load_scene(app, "tasks"));
        let tasks = snapshot(app);
        assert_eq!(tasks["today"]["tab"], "task");
        assert!(!tasks["today"]["overdue"].as_array().unwrap().is_empty());

        assert!(load_scene(app, "catch-up"));
        let cu = snapshot(app);
        assert_eq!(cu["screen"], "catch_up");
        assert!(!cu["catch_up"]["days"].as_array().unwrap().is_empty());

        assert!(load_scene(app, "backlog"));
        let bl = snapshot(app);
        assert_eq!(bl["screen"], "backlog");
        assert_eq!(bl["backlog"]["items"].as_array().unwrap().len(), 2);
        assert!(bl["backlog"]["timing"].is_null());

        assert!(load_scene(app, "backlog-again"));
        let ba = snapshot(app);
        assert!(
            ba["backlog"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["reminder_id"] == "r8" && i["confirm_again"] == true)
        );

        assert!(load_scene(app, "backlog-time"));
        let bt = snapshot(app);
        assert_eq!(bt["backlog"]["timing"]["reminder_id"], "r7");
        assert_eq!(bt["backlog"]["timing"]["kind"], "weekly");
        assert_eq!(bt["backlog"]["timing"]["reading_valid"], true);

        assert!(load_scene(app, "backlog-as-needed"));
        let ban = snapshot(app);
        assert_eq!(ban["backlog"]["timing"]["reminder_id"], "r8");
        assert_eq!(ban["backlog"]["timing"]["kind"], "as_needed");
        assert_eq!(ban["backlog"]["timing"]["gap"], "4");

        assert!(load_scene(app, "today-taken"));
        let tt = snapshot(app);
        assert_eq!(tt["today"]["as_needed"][0]["take_label"], "Take again");
        assert_eq!(tt["today"]["as_needed"][0]["can_undo_recent"], true);

        assert!(load_scene(app, "notices"));
        let notices = snapshot(app);
        assert_eq!(notices["screen"], "proposals");
        assert_eq!(notices["proposals"]["notices"].as_array().unwrap().len(), 2);

        assert!(load_scene(app, "add"));
        let add = snapshot(app);
        assert_eq!(add["screen"], "add");
        assert_eq!(add["add"]["has_reading"], true);
        assert_eq!(add["add"]["understood"], true);
        assert_eq!(add["add"]["kind"], "medication");
        assert_eq!(add["add"]["name"], "Amoxicillin");
        assert_eq!(add["add"]["dosage"], "500mg");
        assert_eq!(add["add"]["can_save"], true);

        assert!(load_scene(app, "reminders"));
        let rem = snapshot(app);
        assert_eq!(rem["screen"], "reminders");
        assert_eq!(rem["reminders"]["items"].as_array().unwrap().len(), 8);

        assert!(load_scene(app, "signed-out"));
        let so = snapshot(app);
        assert_eq!(so["phase"], "signed_out");
        assert_eq!(so["has_data"], false);
        assert_eq!(so["connected"], false);

        assert!(load_scene(app, "offline"));
        let off = snapshot(app);
        assert_eq!(off["phase"], "signed_in");
        assert_eq!(off["connected"], false);
        assert_eq!(off["connection_status"], "Reconnecting to the server…");

        taskrx_app_free(app);
    }
}

#[test]
fn dispatch_switch_screen_answer_and_batch_answer_round_trips() {
    unsafe {
        let app = taskrx_app_new();
        assert!(load_scene(app, "day"));
        let backend = FakeBackend::signed_in("user_scene");
        attach_backend(app, Arc::clone(&backend));

        // 1. switch_screen + switch_tab + change_day + toggle_hide_done
        dispatch(app, json!({ "type": "switch_screen", "screen": "backlog" }));
        assert_eq!(snapshot(app)["screen"], "backlog");
        dispatch(app, json!({ "type": "switch_screen", "screen": "today" }));
        assert_eq!(snapshot(app)["screen"], "today");

        dispatch(app, json!({ "type": "switch_tab", "tab": "task" }));
        assert_eq!(snapshot(app)["today"]["tab"], "task");
        dispatch(app, json!({ "type": "switch_tab", "tab": "medication" }));
        dispatch(app, json!({ "type": "change_day", "delta": -1 }));
        assert_eq!(snapshot(app)["today"]["day_offset"], -1);
        assert_eq!(snapshot(app)["today"]["day_heading"], "Yesterday");
        assert_eq!(snapshot(app)["today"]["can_go_next_day"], true);
        dispatch(app, json!({ "type": "change_day", "delta": 1 }));
        assert_eq!(snapshot(app)["today"]["day_offset"], 0);

        dispatch(app, json!({ "type": "toggle_hide_done" }));
        assert_eq!(snapshot(app)["today"]["hide_done"], false);
        dispatch(app, json!({ "type": "toggle_hide_done" }));
        assert_eq!(snapshot(app)["today"]["hide_done"], true);

        // 2. answer (Take Vitamin D 09:00)
        let snap = snapshot(app);
        let vit_d = snap["today"]["medications"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["reminder_id"] == "r2")
            .unwrap()
            .clone();
        dispatch(
            app,
            json!({
                "type": "answer",
                "reminder_id": "r2",
                "scheduled_time_ms": vit_d["scheduled_time_ms"],
                "action": "take"
            }),
        );
        let calls = backend.take_calls();
        assert_eq!(calls.len(), 1);
        let (ticket, call) = &calls[0];
        assert_eq!(call.function, functions::INSTANCES_CREATE);
        assert_eq!(call_arg(call, "status"), Some(&Wire::Text("completed".into())));
        assert_eq!(snapshot(app)["today"]["medications"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["reminder_id"] == "r2")
            .unwrap()["in_flight"], true);

        emit_event(
            app,
            Event::Wrote {
                ticket: *ticket,
                result: Ok(()),
            },
        );
        assert_eq!(snapshot(app)["toast"]["text"], "Vitamin D taken");
        dispatch(app, json!({ "type": "dismiss_toast" }));
        assert!(snapshot(app)["toast"].is_null());

        // 3. batch_answer: add two daily medications sharing 09:00 and answer together
        let base_now = snapshot(app)["now_ms"].as_i64().unwrap();
        emit_event(
            app,
            Event::List(
                Table::Reminders,
                json!([
                    {
                        "_id": "srv_m1", "localId": "m1", "userId": "user_scene", "kind": "medication",
                        "name": "Aspirin", "schedule": { "type": "daily", "times": ["09:00"] },
                        "priority": "normal", "active": true, "createdAt": 1793000000000.0, "updatedAt": 1793000000000.0
                    },
                    {
                        "_id": "srv_m2", "localId": "m2", "userId": "user_scene", "kind": "medication",
                        "name": "Zinc", "schedule": { "type": "daily", "times": ["09:00"] },
                        "priority": "normal", "active": true, "createdAt": 1793000000000.0, "updatedAt": 1793000000000.0
                    }
                ]),
            ),
        );
        emit_event(app, Event::List(Table::Instances, json!([])));
        let batch_snap = snapshot(app);
        let slots = batch_snap["today"]["batch_slots"].as_array().unwrap();
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0]["title"], "2 doses due");
        assert_eq!(slots[0]["body"], "Aspirin, Zinc");
        let slot_ms = slots[0]["scheduled_time_ms"].as_i64().unwrap();
        assert!(slot_ms < base_now);

        dispatch(
            app,
            json!({
                "type": "batch_answer",
                "scheduled_time_ms": slot_ms,
                "action": "take"
            }),
        );
        let batch_calls = backend.take_calls();
        assert_eq!(batch_calls.len(), 2);
        assert_eq!(snapshot(app)["today"]["batch_slots"][0]["in_flight"], true);
        emit_event(
            app,
            Event::Wrote {
                ticket: batch_calls[0].0,
                result: Ok(()),
            },
        );
        assert!(snapshot(app)["toast"].is_null(), "toast waits for last ticket");
        emit_event(
            app,
            Event::Wrote {
                ticket: batch_calls[1].0,
                result: Ok(()),
            },
        );
        assert_eq!(snapshot(app)["toast"]["text"], "2 taken");
        assert_eq!(snapshot(app)["toast"]["failed"], false);

        taskrx_app_free(app);
    }
}

#[test]
fn dispatch_parse_phrase_timing_pause_resume_stop_and_proposals() {
    unsafe {
        let app = taskrx_app_new();
        assert!(load_scene(app, "day"));
        let backend = FakeBackend::signed_in("user_scene");
        attach_backend(app, Arc::clone(&backend));

        // 1. parse_phrase -> save_add
        dispatch(app, json!({ "type": "switch_screen", "screen": "add" }));
        dispatch(
            app,
            json!({ "type": "parse_phrase", "phrase": "Lisinopril 10mg every day at 8am" }),
        );
        let add_snap = snapshot(app);
        assert_eq!(add_snap["add"]["understood"], true);
        assert_eq!(add_snap["add"]["name"], "Lisinopril");
        assert_eq!(add_snap["add"]["dosage"], "10mg");
        assert_eq!(add_snap["add"]["can_save"], true);

        dispatch(app, json!({ "type": "save_add" }));
        let add_calls = backend.take_calls();
        assert_eq!(add_calls.len(), 1);
        assert_eq!(add_calls[0].1.function, functions::REMINDERS_CREATE);
        emit_event(
            app,
            Event::Wrote {
                ticket: add_calls[0].0,
                result: Ok(()),
            },
        );
        let after_save = snapshot(app);
        assert_eq!(after_save["screen"], "today");
        assert_eq!(after_save["toast"]["text"], "Lisinopril added");
        assert_eq!(after_save["add"]["has_reading"], false);

        // 2. toggle_timing -> set_timing_kind -> toggle_timing_day -> set_timing_field -> commit_timing
        dispatch(app, json!({ "type": "switch_screen", "screen": "backlog" }));
        dispatch(app, json!({ "type": "toggle_timing", "reminder_id": "r7" }));
        assert_eq!(snapshot(app)["backlog"]["timing"]["reminder_id"], "r7");
        dispatch(app, json!({ "type": "set_timing_kind", "kind": "weekly" }));
        dispatch(app, json!({ "type": "toggle_timing_day", "day": 6 }));
        dispatch(
            app,
            json!({ "type": "set_timing_field", "field": "times", "value": "8:00 AM" }),
        );
        assert_eq!(snapshot(app)["backlog"]["timing"]["reading_valid"], true);
        dispatch(app, json!({ "type": "commit_timing" }));
        let timing_calls = backend.take_calls();
        assert_eq!(timing_calls.len(), 1);
        assert_eq!(timing_calls[0].1.function, functions::REMINDERS_UPDATE);
        assert!(snapshot(app)["backlog"]["timing"].is_null());
        emit_event(
            app,
            Event::Wrote {
                ticket: timing_calls[0].0,
                result: Ok(()),
            },
        );
        assert_eq!(
            snapshot(app)["toast"]["text"],
            "Call the pharmacy about refills moved to your timeline"
        );

        // 3. pause / resume / stop (press-twice confirmation on stop)
        dispatch(app, json!({ "type": "switch_screen", "screen": "reminders" }));
        dispatch(app, json!({ "type": "pause", "reminder_id": "r1" }));
        let pause_calls = backend.take_calls();
        assert_eq!(pause_calls.len(), 1);
        assert_eq!(pause_calls[0].1.function, functions::REMINDERS_UPDATE);
        assert!(call_arg(&pause_calls[0].1, "pauses").is_some());
        emit_event(
            app,
            Event::Wrote {
                ticket: pause_calls[0].0,
                result: Ok(()),
            },
        );
        assert_eq!(snapshot(app)["toast"]["text"], "Lisinopril paused");

        // Update server reminders with the pause so Resume becomes available.
        let now_ms = snapshot(app)["now_ms"].as_i64().unwrap();
        let mut day_val: Value = serde_json::from_str(include_str!("../scenes/day.json")).unwrap();
        day_val["reminders"][0]["pauses"] = json!([{ "from": now_ms }]);
        emit_event(
            app,
            Event::List(Table::Reminders, day_val["reminders"].clone()),
        );
        let rem_snap = snapshot(app);
        let r1 = rem_snap["reminders"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == "r1")
            .unwrap();
        assert_eq!(r1["paused"], true);
        assert_eq!(r1["phase"], "paused");

        dispatch(app, json!({ "type": "resume", "reminder_id": "r1" }));
        let resume_calls = backend.take_calls();
        assert_eq!(resume_calls.len(), 1);
        emit_event(
            app,
            Event::Wrote {
                ticket: resume_calls[0].0,
                result: Ok(()),
            },
        );
        assert_eq!(snapshot(app)["toast"]["text"], "Lisinopril resumed");

        // First press on Stop arms confirmation only; second press after SETTLE_MS stops.
        dispatch(app, json!({ "type": "stop", "reminder_id": "r1" }));
        assert!(backend.take_calls().is_empty());
        {
            let app_ref = &*app;
            let mut st = app_ref.inner.state.lock().unwrap();
            assert_eq!(st.confirm_stop.as_deref(), Some("r1"));
            st.fixed_now = Some(now_ms + SETTLE_MS);
        }
        dispatch(app, json!({ "type": "stop", "reminder_id": "r1" }));
        let stop_calls = backend.take_calls();
        assert_eq!(stop_calls.len(), 1);
        assert_eq!(call_arg(&stop_calls[0].1, "active"), Some(&Wire::Bool(false)));
        emit_event(
            app,
            Event::Wrote {
                ticket: stop_calls[0].0,
                result: Ok(()),
            },
        );
        assert_eq!(snapshot(app)["toast"]["text"], "Lisinopril stopped");

        // 4. proposal_apply & dismiss
        dispatch(app, json!({ "type": "switch_screen", "screen": "proposals" }));
        dispatch(
            app,
            json!({ "type": "proposal_apply", "notice_id": "n1", "reminder_id": "r6" }),
        );
        let apply_calls = backend.take_calls();
        assert_eq!(apply_calls.len(), 1);
        assert_eq!(apply_calls[0].1.function, functions::REMINDERS_UPDATE);
        assert!(call_arg(&apply_calls[0].1, "overrides").is_some());
        // Completing the first write automatically emits the follow-up notices:update.
        emit_event(
            app,
            Event::Wrote {
                ticket: apply_calls[0].0,
                result: Ok(()),
            },
        );
        let followup_calls = backend.take_calls();
        assert_eq!(followup_calls.len(), 1);
        assert_eq!(followup_calls[0].1.function, functions::NOTICES_UPDATE);
        assert_eq!(
            call_arg(&followup_calls[0].1, "resolution"),
            Some(&Wire::Text("applied".into()))
        );
        emit_event(
            app,
            Event::Wrote {
                ticket: followup_calls[0].0,
                result: Ok(()),
            },
        );
        assert_eq!(snapshot(app)["toast"]["text"], "Take out recycling moved");

        // Dismiss alias test ("dismiss" and "proposal_dismiss")
        dispatch(app, json!({ "type": "dismiss", "notice_id": "n2" }));
        let dismiss_calls = backend.take_calls();
        assert_eq!(dismiss_calls.len(), 1);
        assert_eq!(dismiss_calls[0].1.function, functions::NOTICES_UPDATE);
        assert_eq!(
            call_arg(&dismiss_calls[0].1, "resolution"),
            Some(&Wire::Text("dismissed".into()))
        );
        emit_event(
            app,
            Event::Wrote {
                ticket: dismiss_calls[0].0,
                result: Ok(()),
            },
        );
        assert_eq!(snapshot(app)["toast"]["text"], "Notice dismissed");

        // 5. reschedule_task (future override + overdue defer)
        dispatch(app, json!({ "type": "switch_screen", "screen": "today" }));
        dispatch(app, json!({ "type": "switch_tab", "tab": "task" }));
        let tasks_snap = snapshot(app);
        let overdue_task = &tasks_snap["today"]["overdue"][0];
        assert_eq!(overdue_task["can_reschedule"], true);
        dispatch(
            app,
            json!({
                "type": "reschedule_task",
                "reminder_id": overdue_task["reminder_id"],
                "scheduled_time_ms": overdue_task["scheduled_time_ms"],
                "preset": "tomorrow_same_time"
            }),
        );
        let defer_calls = backend.take_calls();
        assert_eq!(defer_calls.len(), 1);
        assert_eq!(defer_calls[0].1.function, functions::INSTANCES_CREATE);
        assert_eq!(
            call_arg(&defer_calls[0].1, "status"),
            Some(&Wire::Text("snoozed".into()))
        );
        emit_event(
            app,
            Event::Wrote {
                ticket: defer_calls[0].0,
                result: Ok(()),
            },
        );

        let upcoming_task = tasks_snap["today"]["upcoming"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|d| d["rows"].as_array().unwrap().iter())
            .find(|r| r["reminder_id"] == "r6")
            .unwrap();
        assert_eq!(upcoming_task["reminder_id"], "r6");
        // Moving a future recurring occurrence earlier (to tomorrow when it's due in 2 days) is refused.
        dispatch(
            app,
            json!({
                "type": "reschedule_task",
                "reminder_id": upcoming_task["reminder_id"],
                "scheduled_time_ms": upcoming_task["scheduled_time_ms"],
                "preset": "tomorrow_same_time"
            }),
        );
        assert!(backend.take_calls().is_empty());
        assert_eq!(
            snapshot(app)["toast"]["text"],
            "Recurring tasks can't be moved earlier"
        );

        // Moving it later via next_week_same_time sends reminders:update with overrides.
        dispatch(
            app,
            json!({
                "type": "reschedule_task",
                "reminder_id": upcoming_task["reminder_id"],
                "scheduled_time_ms": upcoming_task["scheduled_time_ms"],
                "preset": "next_week_same_time"
            }),
        );
        let move_calls = backend.take_calls();
        assert_eq!(move_calls.len(), 1);
        assert_eq!(move_calls[0].1.function, functions::REMINDERS_UPDATE);
        assert!(call_arg(&move_calls[0].1, "overrides").is_some());

        // 6. tick() expires toast after TOAST_SECONDS
        {
            let app_ref = &*app;
            let mut st = app_ref.inner.state.lock().unwrap();
            st.say("Temporary toast", false);
            st.toast.as_mut().unwrap().until = -1.0;
        }
        taskrx_app_tick(app);
        assert!(snapshot(app)["toast"].is_null());

        taskrx_app_free(app);
    }
}

#[test]
fn dispatch_catch_up_as_needed_backlog_and_proposal_new_task_round_trips() {
    unsafe {
        let app = taskrx_app_new();
        assert!(load_scene(app, "catch-up"));
        let backend = FakeBackend::signed_in("user_scene");
        attach_backend(app, Arc::clone(&backend));

        // Catch up: answer a single row, then answer all, then undo_late
        let cu = snapshot(app);
        let first_day = &cu["catch_up"]["days"][0];
        let first_row = &first_day["rows"][0];
        dispatch(
            app,
            json!({
                "type": "catch_up_answer",
                "scope": "row",
                "take": true,
                "reminder_id": first_row["reminder_id"],
                "scheduled_time_ms": first_row["scheduled_time_ms"]
            }),
        );
        let row_calls = backend.take_calls();
        assert_eq!(row_calls.len(), 1);
        assert_eq!(row_calls[0].1.function, functions::INSTANCES_CREATE);
        assert_eq!(
            call_arg(&row_calls[0].1, "completedAt"),
            Some(&Wire::Number(
                first_row["scheduled_time_ms"].as_i64().unwrap() as f64
            ))
        );
        emit_event(
            app,
            Event::Wrote {
                ticket: row_calls[0].0,
                result: Ok(()),
            },
        );
        assert!(snapshot(app)["catch_up"]["bulk_undo"].is_object());

        // Simulate server returning that instance as completed, then undo_late
        let day_val: Value = serde_json::from_str(include_str!("../scenes/day.json")).unwrap();
        let sched = first_row["scheduled_time_ms"].as_i64().unwrap();
        let mut instances = day_val["instances"].as_array().cloned().unwrap();
        instances.push(json!({
            "_id": "srv_cu_1",
            "localId": "cu_1",
            "userId": "user_scene",
            "reminderId": format!("srv_{}", first_row["reminder_id"].as_str().unwrap()),
            "reminderKind": first_row["kind"],
            "scheduledTime": sched as f64,
            "status": "completed",
            "completedAt": sched as f64,
            "snoozeCount": 0.0,
            "createdAt": sched as f64,
            "updatedAt": sched as f64
        }));
        emit_event(app, Event::List(Table::Instances, Value::Array(instances)));
        dispatch(app, json!({ "type": "undo_late" }));
        let undo_calls = backend.take_calls();
        assert_eq!(undo_calls.len(), 1);
        assert_eq!(undo_calls[0].1.function, functions::INSTANCES_REOPEN);
        emit_event(
            app,
            Event::Wrote {
                ticket: undo_calls[0].0,
                result: Ok(()),
            },
        );
        assert_eq!(snapshot(app)["toast"]["text"], "Taken back");

        // Catch up day / all
        dispatch(
            app,
            json!({ "type": "catch_up_answer", "scope": "all", "take": false }),
        );
        let all_calls = backend.take_calls();
        assert!(!all_calls.is_empty());
        for (ticket, _) in all_calls {
            emit_event(app, Event::Wrote { ticket, result: Ok(()) });
        }
        assert!(
            snapshot(app)["toast"]["text"]
                .as_str()
                .unwrap()
                .ends_with("skipped")
        );

        // Today-taken: undo_recent on as_needed, then take_as_needed
        assert!(load_scene(app, "today-taken"));
        attach_backend(app, Arc::clone(&backend));
        dispatch(
            app,
            json!({ "type": "undo_recent", "reminder_id": "r3", "source": "as_needed" }),
        );
        let reopen_calls = backend.take_calls();
        assert_eq!(reopen_calls.len(), 1);
        assert_eq!(reopen_calls[0].1.function, functions::INSTANCES_REOPEN);
        emit_event(
            app,
            Event::Wrote {
                ticket: reopen_calls[0].0,
                result: Ok(()),
            },
        );
        let skip_calls = backend.take_calls();
        assert_eq!(skip_calls.len(), 1);
        assert_eq!(skip_calls[0].1.function, functions::INSTANCES_MARK_SKIPPED);
        emit_event(
            app,
            Event::Wrote {
                ticket: skip_calls[0].0,
                result: Ok(()),
            },
        );
        assert_eq!(snapshot(app)["toast"]["text"], "Ibuprofen taken back");

        // Backlog record
        assert!(load_scene(app, "backlog"));
        attach_backend(app, Arc::clone(&backend));
        dispatch(app, json!({ "type": "backlog_record", "reminder_id": "r7" }));
        let bl_calls = backend.take_calls();
        assert_eq!(bl_calls.len(), 1);
        assert_eq!(bl_calls[0].1.function, functions::INSTANCES_CREATE);
        emit_event(
            app,
            Event::Wrote {
                ticket: bl_calls[0].0,
                result: Ok(()),
            },
        );
        assert_eq!(
            snapshot(app)["toast"]["text"],
            "Call the pharmacy about refills recorded as done"
        );

        // Proposals: new task
        assert!(load_scene(app, "notices"));
        attach_backend(app, Arc::clone(&backend));
        dispatch(app, json!({ "type": "proposal_new_task", "notice_id": "n2" }));
        let nt_calls = backend.take_calls();
        assert_eq!(nt_calls.len(), 1);
        assert_eq!(nt_calls[0].1.function, functions::REMINDERS_CREATE);
        emit_event(
            app,
            Event::Wrote {
                ticket: nt_calls[0].0,
                result: Ok(()),
            },
        );
        let res_calls = backend.take_calls();
        assert_eq!(res_calls.len(), 1);
        assert_eq!(res_calls[0].1.function, functions::NOTICES_UPDATE);
        assert_eq!(
            call_arg(&res_calls[0].1, "resolution"),
            Some(&Wire::Text("newTask".into()))
        );
        emit_event(
            app,
            Event::Wrote {
                ticket: res_calls[0].0,
                result: Ok(()),
            },
        );
        assert_eq!(snapshot(app)["toast"]["text"], "Task added");

        taskrx_app_free(app);
    }
}

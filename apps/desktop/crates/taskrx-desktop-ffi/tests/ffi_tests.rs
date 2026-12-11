use std::ffi::{CStr, CString, c_void};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use taskrx_core::domain::{
    InstanceStatus, NoticeResolution, Priority, ReminderKind, ScheduleTimes, TimezonePolicy,
    default_profile_id,
};
use taskrx_core::events::{LegacyReminder, LegacySnapshot, MasterKey, generate_recovery_key};
use taskrx_desktop_ffi::host::{Backend, SceneBackend, WriteOutcome};
use taskrx_desktop_ffi::scenes::SCENE_NAMES;
use taskrx_desktop_ffi::state::SETTLE_MS;
use taskrx_desktop_ffi::{
    TaskRxApp, taskrx_app_dispatch_json, taskrx_app_free, taskrx_app_list_scenes_json,
    taskrx_app_load_scene, taskrx_app_new, taskrx_app_set_notify, taskrx_app_snapshot_json,
    taskrx_app_tick, taskrx_string_free,
};
use taskrx_desktop_service::connection::Event;
use taskrx_desktop_service::writes::WriteAction;

struct RecordingBackend {
    inner: Arc<SceneBackend>,
    writes: Mutex<Vec<Vec<WriteAction>>>,
    auth_calls: Mutex<Vec<String>>,
}

impl RecordingBackend {
    fn from_snapshot(snap: LegacySnapshot, now: i64) -> Arc<Self> {
        let rk = generate_recovery_key();
        let (inner, _) =
            SceneBackend::from_snapshot("user_scene", "alex@example.com", rk, &snap, now).unwrap();
        Arc::new(Self {
            inner,
            writes: Mutex::new(Vec::new()),
            auth_calls: Mutex::new(Vec::new()),
        })
    }

    fn take_writes(&self) -> Vec<Vec<WriteAction>> {
        std::mem::take(&mut *self.writes.lock().unwrap())
    }

    fn take_auth_calls(&self) -> Vec<String> {
        std::mem::take(&mut *self.auth_calls.lock().unwrap())
    }
}

impl Backend for RecordingBackend {
    fn user_id(&self) -> Option<String> {
        self.inner.user_id()
    }

    fn user_email(&self) -> Option<String> {
        self.inner.user_email()
    }

    fn recovery_key(&self) -> Option<String> {
        self.inner.recovery_key()
    }

    fn write(&self, writes: Vec<WriteAction>, now: i64) -> Result<WriteOutcome, String> {
        self.writes.lock().unwrap().push(writes.clone());
        self.inner.write(writes, now)
    }

    fn send_code(&self, email: String) {
        self.auth_calls.lock().unwrap().push(format!("send_code:{email}"));
    }

    fn verify_code(&self, email: String, code: String, recovery_key: Option<String>) {
        self.auth_calls.lock().unwrap().push(format!(
            "verify_code:{email}:{code}:{}",
            recovery_key.unwrap_or_default()
        ));
    }

    fn cancel_sign_in(&self) {
        self.auth_calls.lock().unwrap().push("cancel_sign_in".into());
    }

    fn sign_out(&self) {
        self.auth_calls.lock().unwrap().push("sign_out".into());
    }

    fn disconnect(&self) {}
    fn sync_now(&self) {}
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

unsafe fn attach_recording(app: *mut TaskRxApp, snapshot: LegacySnapshot, now: i64) -> Arc<RecordingBackend> {
    let backend = RecordingBackend::from_snapshot(snapshot, now);
    let app_ref = unsafe { &*app };
    let initial_data =
        taskrx_desktop_service::data::Data::from_store(&backend.inner.store, "user_scene").unwrap();
    let mut guard = app_ref.inner.state.lock().unwrap();
    guard.backend = Some(Arc::clone(&backend) as Arc<dyn Backend>);
    guard.data = Some(initial_data);
    guard.pending_count = 0;
    backend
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
            assert!(snap["auth"].is_object(), "{name}: auth");
        }

        assert!(load_scene(app, "day"));
        let day = snapshot(app);
        assert_eq!(day["phase"], "signed_in");
        assert_eq!(day["connected"], true);
        assert_eq!(day["pending_count"], 0);
        assert_eq!(day["has_data"], true);
        assert_eq!(day["user_email"], "alex@example.com");
        assert!(MasterKey::from_recovery_key(day["recovery_key"].as_str().unwrap()).is_ok());
        assert_eq!(day["screen"], "today");
        assert_eq!(day["today"]["tab"], "medication");
        assert_eq!(day["today"]["hide_done"], true);
        assert_eq!(day["today"]["as_needed_expanded"], false);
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
        assert_eq!(tt["today"]["as_needed_expanded"], true);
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
        assert_eq!(rem["reminders"]["tab"], "medication");
        assert_eq!(rem["reminders"]["filter"], "all");
        assert_eq!(rem["reminders"]["medications_count"], 5);
        assert_eq!(rem["reminders"]["tasks_count"], 3);
        assert_eq!(rem["reminders"]["items"].as_array().unwrap().len(), 5);

        assert!(load_scene(app, "signed-out"));
        let so = snapshot(app);
        assert_eq!(so["phase"], "signed_out");
        assert_eq!(so["has_data"], false);
        assert_eq!(so["connected"], false);

        assert!(load_scene(app, "offline"));
        let off = snapshot(app);
        assert_eq!(off["phase"], "signed_in");
        assert_eq!(off["connected"], false);
        assert_eq!(off["pending_count"], 0);
        assert_eq!(
            off["connection_status"],
            "Offline — changes save locally and sync when reconnected"
        );

        taskrx_app_free(app);
    }
}

#[test]
fn offline_first_writes_apply_immediately_and_track_pending_count() {
    unsafe {
        let app = taskrx_app_new();
        assert!(load_scene(app, "offline"));
        let off = snapshot(app);
        assert_eq!(off["connected"], false);
        assert_eq!(off["pending_count"], 0);

        let vit_d = off["today"]["medications"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["reminder_id"] == "r2")
            .unwrap()
            .clone();

        // Answer offline -> succeeds immediately in <1ms, updates toast & pending_count!
        dispatch(
            app,
            json!({
                "type": "answer",
                "reminder_id": "r2",
                "scheduled_time_ms": vit_d["scheduled_time_ms"],
                "action": "take"
            }),
        );
        let after_one = snapshot(app);
        assert_eq!(after_one["toast"]["text"], "Vitamin D taken");
        assert_eq!(after_one["toast"]["failed"], false);
        assert_eq!(after_one["pending_count"], 1);
        assert_eq!(
            after_one["connection_status"],
            "Offline — 1 pending change will sync when reconnected"
        );

        // Create a reminder offline -> immediately saved, returns to Today, pending_count=2.
        dispatch(app, json!({ "type": "switch_screen", "screen": "add" }));
        dispatch(
            app,
            json!({ "type": "parse_phrase", "phrase": "Aspirin 81mg daily at 9am" }),
        );
        dispatch(app, json!({ "type": "save_add" }));
        let after_two = snapshot(app);
        assert_eq!(after_two["screen"], "today");
        assert_eq!(after_two["toast"]["text"], "Aspirin added");
        assert_eq!(after_two["pending_count"], 2);
        assert_eq!(
            after_two["connection_status"],
            "Offline — 2 pending changes will sync when reconnected"
        );

        taskrx_app_free(app);
    }
}

#[test]
fn auth_actions_update_state_validate_recovery_key_and_delegate_to_backend() {
    unsafe {
        let app = taskrx_app_new();
        assert!(load_scene(app, "signed-out"));
        let backend = RecordingBackend::from_snapshot(LegacySnapshot::default(), 1000);
        {
            let app_ref = &*app;
            app_ref.inner.state.lock().unwrap().backend =
                Some(Arc::clone(&backend) as Arc<dyn Backend>);
        }

        dispatch(
            app,
            json!({ "type": "set_auth_field", "field": "email", "value": "alex@example.com" }),
        );
        dispatch(app, json!({ "type": "send_code" }));
        assert_eq!(
            backend.take_auth_calls(),
            vec!["send_code:alex@example.com".to_string()]
        );
        assert_eq!(snapshot(app)["auth"]["busy"], true);

        // Simulate code sent response.
        {
            let app_ref = &*app;
            app_ref.inner.update(|s| {
                s.auth.busy = false;
                s.auth.code_sent = true;
            });
        }

        // Bad recovery key fails locally before hitting backend.
        dispatch(
            app,
            json!({ "type": "set_auth_field", "field": "code", "value": "123456" }),
        );
        dispatch(
            app,
            json!({ "type": "set_auth_field", "field": "recovery_key", "value": "TRXK-BAD" }),
        );
        dispatch(app, json!({ "type": "verify_code" }));
        assert!(backend.take_auth_calls().is_empty());
        assert!(snapshot(app)["auth"]["problem"].is_string());

        // Valid recovery key delegates to backend.verify_code.
        let valid_rk = generate_recovery_key();
        dispatch(
            app,
            json!({ "type": "set_auth_field", "field": "recovery_key", "value": valid_rk }),
        );
        dispatch(app, json!({ "type": "verify_code" }));
        let calls = backend.take_auth_calls();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].starts_with("verify_code:alex@example.com:123456:TRXK-"));

        // change_email cancels auth and returns to step 1.
        dispatch(app, json!({ "type": "change_email" }));
        assert_eq!(backend.take_auth_calls(), vec!["cancel_sign_in".to_string()]);
        assert_eq!(snapshot(app)["auth"]["code_sent"], false);
        assert_eq!(snapshot(app)["auth"]["code"], "");

        // copy_recovery_key emits toast when signed in.
        assert!(load_scene(app, "day"));
        dispatch(app, json!({ "type": "copy_recovery_key" }));
        assert_eq!(snapshot(app)["toast"]["text"], "Recovery key copied");

        taskrx_app_free(app);
    }
}

#[test]
fn dispatch_switch_screen_answer_and_batch_answer_round_trips() {
    unsafe {
        let app = taskrx_app_new();
        assert!(load_scene(app, "day"));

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

        assert_eq!(snapshot(app)["today"]["as_needed_expanded"], false);
        dispatch(app, json!({ "type": "toggle_as_needed" }));
        assert_eq!(snapshot(app)["today"]["as_needed_expanded"], true);
        dispatch(app, json!({ "type": "toggle_as_needed" }));
        assert_eq!(snapshot(app)["today"]["as_needed_expanded"], false);

        // Answer Vitamin D 09:00 -> immediately applied and removed from pending medications.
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
        assert_eq!(snapshot(app)["toast"]["text"], "Vitamin D taken");
        assert!(
            snapshot(app)["today"]["medications"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["reminder_id"] != "r2")
        );
        dispatch(app, json!({ "type": "dismiss_toast" }));
        assert!(snapshot(app)["toast"].is_null());

        // Batch answer: two daily medications sharing 09:00 (past due), two sharing 15:00 (within 1h of 14:30),
        // and two sharing 20:00 (hours later -> excluded from batch_slots, still listed in medications).
        let base_now = snapshot(app)["now_ms"].as_i64().unwrap();
        let make_daily_med = |id: &str, name: &str, time: &str| LegacyReminder {
            id: id.into(),
            user_id: "user_scene".into(),
            profile_id: default_profile_id(),
            kind: ReminderKind::Medication,
            name: name.into(),
            rxcui: None,
            dosage: None,
            instructions: None,
            schedule: ScheduleTimes::Daily {
                times: vec![time.into()],
            },
            timezone_policy: TimezonePolicy::default(),
            priority: Priority::Normal,
            tags: Vec::new(),
            pills_remaining: None,
            pills_per_dose: None,
            refill_reminder_days: None,
            caregiver_ids: Vec::new(),
            active: true,
            created_at: 1_793_000_000_000,
            updated_at: 1_793_000_000_000,
            pauses: Vec::new(),
            overrides: Vec::new(),
            notice_rules: Vec::new(),
        };
        let batch_snap_seed = LegacySnapshot {
            reminders: vec![
                make_daily_med("m1", "Aspirin", "09:00"),
                make_daily_med("m2", "Zinc", "09:00"),
                make_daily_med("m3", "Calcium", "15:00"),
                make_daily_med("m4", "Iron", "15:00"),
                make_daily_med("m5", "Magnesium", "20:00"),
                make_daily_med("m6", "Melatonin", "20:00"),
            ],
            ..LegacySnapshot::default()
        };
        let backend = attach_recording(app, batch_snap_seed, base_now);
        let batch_snap = snapshot(app);
        let slots = batch_snap["today"]["batch_slots"].as_array().unwrap();
        assert_eq!(slots.len(), 2);
        assert_eq!(slots[0]["title"], "2 doses due");
        assert_eq!(slots[0]["body"], "Aspirin, Zinc");
        assert_eq!(slots[1]["body"], "Calcium, Iron");
        // The 20:00 doses are still scheduled in today.medications, just not surfaced as a premature batch slot.
        assert_eq!(batch_snap["today"]["medications"].as_array().unwrap().len(), 6);
        let slot_ms = slots[0]["scheduled_time_ms"].as_i64().unwrap();

        dispatch(
            app,
            json!({
                "type": "batch_answer",
                "scheduled_time_ms": slot_ms,
                "action": "take"
            }),
        );
        let batch_writes = backend.take_writes();
        assert_eq!(batch_writes.len(), 1);
        assert_eq!(batch_writes[0].len(), 2);
        assert_eq!(snapshot(app)["toast"]["text"], "2 taken");
        assert_eq!(snapshot(app)["toast"]["failed"], false);
        assert_eq!(snapshot(app)["today"]["batch_slots"].as_array().unwrap().len(), 1);
        assert_eq!(snapshot(app)["today"]["batch_slots"][0]["body"], "Calcium, Iron");

        taskrx_app_free(app);
    }
}

#[test]
fn dispatch_parse_phrase_timing_pause_resume_stop_and_proposals() {
    unsafe {
        let app = taskrx_app_new();
        assert!(load_scene(app, "day"));

        // 1. parse_phrase -> save_add
        dispatch(app, json!({ "type": "switch_screen", "screen": "add" }));
        dispatch(
            app,
            json!({ "type": "parse_phrase", "phrase": "Ibuprofen 400mg every day at 8am" }),
        );
        let add_snap = snapshot(app);
        assert_eq!(add_snap["add"]["understood"], true);
        assert_eq!(add_snap["add"]["name"], "Ibuprofen");
        assert_eq!(add_snap["add"]["dosage"], "400mg");
        assert_eq!(add_snap["add"]["can_save"], true);

        dispatch(app, json!({ "type": "save_add" }));
        let after_save = snapshot(app);
        assert_eq!(after_save["screen"], "today");
        assert_eq!(after_save["toast"]["text"], "Ibuprofen added");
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
        assert!(snapshot(app)["backlog"]["timing"].is_null());
        assert_eq!(
            snapshot(app)["toast"]["text"],
            "Call the pharmacy about refills moved to your timeline"
        );
        assert_eq!(snapshot(app)["backlog"]["items"].as_array().unwrap().len(), 1);

        // 3. pause / resume / stop (press-twice confirmation on stop)
        dispatch(app, json!({ "type": "switch_screen", "screen": "reminders" }));
        dispatch(app, json!({ "type": "pause", "reminder_id": "r1" }));
        assert_eq!(snapshot(app)["toast"]["text"], "Lisinopril paused");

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
        assert_eq!(snapshot(app)["toast"]["text"], "Lisinopril resumed");

        let now_ms = snapshot(app)["now_ms"].as_i64().unwrap();
        dispatch(app, json!({ "type": "stop", "reminder_id": "r1" }));
        {
            let app_ref = &*app;
            let mut st = app_ref.inner.state.lock().unwrap();
            assert_eq!(st.confirm_stop.as_deref(), Some("r1"));
            st.fixed_now = Some(now_ms + SETTLE_MS);
        }
        dispatch(app, json!({ "type": "stop", "reminder_id": "r1" }));
        assert_eq!(snapshot(app)["toast"]["text"], "Lisinopril stopped");
        assert!(
            snapshot(app)["reminders"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["id"] != "r1")
        );

        // 4. proposal_apply & dismiss (atomic offline-first EventStore writes)
        dispatch(app, json!({ "type": "switch_screen", "screen": "proposals" }));
        dispatch(
            app,
            json!({ "type": "proposal_apply", "notice_id": "n1", "reminder_id": "r6" }),
        );
        assert_eq!(snapshot(app)["toast"]["text"], "Take out recycling moved");
        assert_eq!(snapshot(app)["proposals"]["notices"].as_array().unwrap().len(), 1);

        dispatch(app, json!({ "type": "dismiss", "notice_id": "n2" }));
        assert_eq!(snapshot(app)["toast"]["text"], "Notice dismissed");
        assert_eq!(snapshot(app)["proposals"]["notices"].as_array().unwrap().len(), 0);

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
        assert!(
            snapshot(app)["toast"]["text"]
                .as_str()
                .unwrap()
                .contains("moved to")
        );

        let upcoming_task = tasks_snap["today"]["upcoming"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|d| d["rows"].as_array().unwrap().iter())
            .find(|r| r["reminder_id"] == "r6")
            .unwrap();
        assert_eq!(upcoming_task["reminder_id"], "r6");
        dispatch(
            app,
            json!({
                "type": "reschedule_task",
                "reminder_id": upcoming_task["reminder_id"],
                "scheduled_time_ms": upcoming_task["scheduled_time_ms"],
                "preset": "tomorrow_same_time"
            }),
        );
        assert_eq!(
            snapshot(app)["toast"]["text"],
            "Recurring tasks can't be moved earlier"
        );

        dispatch(
            app,
            json!({
                "type": "reschedule_task",
                "reminder_id": upcoming_task["reminder_id"],
                "scheduled_time_ms": upcoming_task["scheduled_time_ms"],
                "preset": "next_week_same_time"
            }),
        );
        assert_eq!(snapshot(app)["toast"]["failed"], false);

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

        // Catch up: answer a single row, then undo_late, then skip all
        let cu = snapshot(app);
        let before_total = cu["catch_up"]["total"].as_u64().unwrap();
        let first_row = &cu["catch_up"]["days"][0]["rows"][0];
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
        assert!(snapshot(app)["catch_up"]["bulk_undo"].is_object());
        assert_eq!(snapshot(app)["catch_up"]["total"].as_u64().unwrap(), before_total - 1);

        dispatch(app, json!({ "type": "undo_late" }));
        assert_eq!(snapshot(app)["toast"]["text"], "Taken back");
        assert_eq!(snapshot(app)["catch_up"]["total"].as_u64().unwrap(), before_total);

        dispatch(
            app,
            json!({ "type": "catch_up_answer", "scope": "all", "take": false }),
        );
        assert!(
            snapshot(app)["toast"]["text"]
                .as_str()
                .unwrap()
                .ends_with("skipped")
        );
        assert_eq!(snapshot(app)["catch_up"]["total"], 0);

        // Today-taken: undo_recent on as_needed
        assert!(load_scene(app, "today-taken"));
        dispatch(
            app,
            json!({ "type": "undo_recent", "reminder_id": "r3", "source": "as_needed" }),
        );
        assert_eq!(snapshot(app)["toast"]["text"], "Ibuprofen taken back");
        assert_eq!(
            snapshot(app)["today"]["as_needed"][0]["take_label"],
            "Take now"
        );

        // Backlog record
        assert!(load_scene(app, "backlog"));
        dispatch(app, json!({ "type": "backlog_record", "reminder_id": "r7" }));
        assert_eq!(
            snapshot(app)["toast"]["text"],
            "Call the pharmacy about refills recorded as done"
        );

        // Proposals: new task
        assert!(load_scene(app, "notices"));
        dispatch(app, json!({ "type": "proposal_new_task", "notice_id": "n2" }));
        assert_eq!(snapshot(app)["toast"]["text"], "Task added");
        assert_eq!(snapshot(app)["proposals"]["notices"].as_array().unwrap().len(), 1);

        // Ensure DomainEvent / NoticeResolution imports are exercised cleanly.
        let _ = (InstanceStatus::Completed, NoticeResolution::NewTask);

        // Also verify SyncWarning surfaces in snapshot.problem.
        emit_event(
            app,
            Event::SyncWarning(Some("Could not decrypt 1 synced event(s)".into())),
        );
        assert_eq!(
            snapshot(app)["problem"],
            "Could not decrypt 1 synced event(s)"
        );

        taskrx_app_free(app);
    }
}

#[test]
fn add_manual_one_time_task_override_parsed_schedule_and_edit_existing_reminder() {
    unsafe {
        let app = taskrx_app_new();
        assert!(load_scene(app, "day"));

        // 1. Add a one-time task manually without typing any phrase.
        dispatch(app, json!({ "type": "switch_screen", "screen": "add" }));
        let fresh_add = snapshot(app);
        assert_eq!(fresh_add["add"]["has_reading"], false);
        assert_eq!(fresh_add["add"]["can_save"], false);
        assert_eq!(fresh_add["add"]["schedule"]["kind"], "daily");

        dispatch(app, json!({ "type": "set_add_kind", "kind": "task" }));
        // Task never offers as_needed, does offer once and none.
        let task_add_snap = snapshot(app);
        let task_kinds: Vec<&str> = task_add_snap["add"]["schedule"]["offered_kinds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k["kind"].as_str().unwrap())
            .collect();
        assert!(task_kinds.contains(&"once"));
        assert!(task_kinds.contains(&"none"));
        assert!(!task_kinds.contains(&"as_needed"));

        dispatch(
            app,
            json!({ "type": "set_add_field", "field": "name", "value": "Finish Truist Bank application" }),
        );
        dispatch(
            app,
            json!({ "type": "set_add_field", "field": "instructions", "value": "For Valerie" }),
        );
        dispatch(app, json!({ "type": "set_add_schedule_kind", "kind": "once" }));
        dispatch(
            app,
            json!({ "type": "set_add_schedule_field", "field": "date", "value": "Dec 5, 2026" }),
        );
        dispatch(
            app,
            json!({ "type": "set_add_schedule_field", "field": "at", "value": "7pm" }),
        );

        let before_save = snapshot(app);
        assert_eq!(before_save["add"]["can_save"], true);
        assert_eq!(before_save["add"]["schedule"]["kind"], "once");
        assert_eq!(
            before_save["add"]["schedule"]["reading_text"],
            "Once, Saturday, December 5 at 7:00 PM"
        );

        dispatch(app, json!({ "type": "save_add" }));
        let after_save = snapshot(app);
        assert_eq!(after_save["screen"], "today");
        assert_eq!(after_save["toast"]["text"], "Task added");

        // Confirm the saved one-time task is hidden under Tasks -> Recurring by default,
        // and visible when filtering to One-time.
        dispatch(app, json!({ "type": "switch_screen", "screen": "reminders" }));
        dispatch(app, json!({ "type": "switch_reminders_tab", "tab": "task" }));
        let recurring_snap = snapshot(app);
        assert_eq!(recurring_snap["reminders"]["tab"], "task");
        assert_eq!(recurring_snap["reminders"]["filter"], "recurring");
        assert!(
            recurring_snap["reminders"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["name"] != "Finish Truist Bank application")
        );

        dispatch(app, json!({ "type": "set_reminders_filter", "filter": "once" }));
        let rem_snap = snapshot(app);
        let created = rem_snap["reminders"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == "Finish Truist Bank application")
            .expect("created one-time task is listed under Once filter")
            .clone();
        assert_eq!(created["kind"], "task");
        assert_eq!(
            created["schedule_text"],
            "Once, Saturday, December 5 at 7:00 PM"
        );
        assert_eq!(created["instructions"], "For Valerie");

        // 2. Edit that existing task: rename it, clear notes, and change schedule to Weekly Mon/Wed at 8:00 AM.
        let created_id = created["id"].as_str().unwrap().to_string();
        dispatch(
            app,
            json!({ "type": "toggle_edit_reminder", "reminder_id": created_id }),
        );
        let editing = snapshot(app);
        assert_eq!(editing["reminders"]["editing"]["reminder_id"], created_id);
        assert_eq!(editing["reminders"]["editing"]["schedule"]["kind"], "once");
        assert_eq!(editing["reminders"]["editing"]["schedule"]["date"], "Dec 5, 2026");
        assert_eq!(editing["reminders"]["editing"]["schedule"]["at"], "7:00 PM");

        dispatch(
            app,
            json!({ "type": "set_edit_field", "field": "name", "value": "Follow up on Truist Bank application" }),
        );
        dispatch(
            app,
            json!({ "type": "set_edit_field", "field": "instructions", "value": "" }),
        );
        dispatch(
            app,
            json!({ "type": "set_edit_schedule_kind", "kind": "weekly" }),
        );
        // Default weekly is Mon..Fri (1..=5); toggle off Tue(2), Thu(4), Fri(5) -> Mon, Wed.
        for day in [2, 4, 5] {
            dispatch(app, json!({ "type": "toggle_edit_schedule_day", "day": day }));
        }
        dispatch(
            app,
            json!({ "type": "set_edit_schedule_field", "field": "times", "value": "8:00 AM" }),
        );
        assert_eq!(
            snapshot(app)["reminders"]["editing"]["schedule"]["reading_text"],
            "Mon, Wed at 8:00 AM"
        );
        dispatch(app, json!({ "type": "save_edit_reminder" }));

        let after_edit = snapshot(app);
        assert!(after_edit["reminders"]["editing"].is_null());
        assert_eq!(
            after_edit["toast"]["text"],
            "Follow up on Truist Bank application saved"
        );
        // Now that it's Weekly, it moves out of One-time and into Recurring.
        assert!(after_edit["reminders"]["items"].as_array().unwrap().is_empty());
        dispatch(app, json!({ "type": "set_reminders_filter", "filter": "recurring" }));
        let recurring_after = snapshot(app);
        let updated = recurring_after["reminders"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == created_id)
            .unwrap();
        assert_eq!(updated["name"], "Follow up on Truist Bank application");
        assert!(updated["instructions"].is_null());
        assert_eq!(updated["schedule_text"], "Mon, Wed at 8:00 AM");

        // 3. Phrase parser output can be overridden to Once / Task before saving.
        dispatch(app, json!({ "type": "switch_screen", "screen": "add" }));
        dispatch(
            app,
            json!({
                "type": "parse_phrase",
                "phrase": "Valerie needs to finish the Truist Bank application December 5 7pm one time"
            }),
        );
        assert_eq!(snapshot(app)["add"]["schedule"]["kind"], "daily");
        dispatch(app, json!({ "type": "set_add_kind", "kind": "task" }));
        dispatch(app, json!({ "type": "set_add_schedule_kind", "kind": "none" }));
        assert_eq!(
            snapshot(app)["add"]["schedule"]["reading_text"],
            "No set time (Backlog)"
        );
        assert_eq!(snapshot(app)["add"]["can_save"], true);

        // 4. Switching Medication (as_needed) -> Task clears dosage and drops as_needed to none.
        dispatch(app, json!({ "type": "set_add_kind", "kind": "medication" }));
        dispatch(
            app,
            json!({ "type": "set_add_field", "field": "dosage", "value": "200mg" }),
        );
        dispatch(
            app,
            json!({ "type": "set_add_schedule_kind", "kind": "as_needed" }),
        );
        assert_eq!(snapshot(app)["add"]["schedule"]["kind"], "as_needed");
        dispatch(app, json!({ "type": "set_add_kind", "kind": "task" }));
        assert_eq!(snapshot(app)["add"]["dosage"], "");
        assert_eq!(snapshot(app)["add"]["schedule"]["kind"], "none");

        taskrx_app_free(app);
    }
}

#[test]
fn reminders_tabs_and_schedule_filters_hide_one_time_tasks_by_default() {
    unsafe {
        let app = taskrx_app_new();
        assert!(load_scene(app, "reminders"));
        let now = snapshot(app)["now_ms"].as_i64().unwrap();
        let make = |id: &str, kind: ReminderKind, name: &str, schedule: ScheduleTimes| LegacyReminder {
            id: id.into(),
            user_id: "user_scene".into(),
            profile_id: default_profile_id(),
            kind,
            name: name.into(),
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
            created_at: now - 86_400_000,
            updated_at: now - 86_400_000,
            pauses: Vec::new(),
            overrides: Vec::new(),
            notice_rules: Vec::new(),
        };
        let seed = LegacySnapshot {
            reminders: vec![
                make("m1", ReminderKind::Medication, "Lisinopril", ScheduleTimes::Daily { times: vec!["08:00".into()] }),
                make("m2", ReminderKind::Medication, "Ibuprofen", ScheduleTimes::AsNeeded { min_gap_minutes: 240, max_per_24h: Some(4) }),
                make("t_rec", ReminderKind::Task, "Water plants", ScheduleTimes::Daily { times: vec!["10:00".into()] }),
                make("t_bl", ReminderKind::Task, "Call pharmacy", ScheduleTimes::None),
                make("t_once_past_old", ReminderKind::Task, "Old errand", ScheduleTimes::Once { at: now - 7_200_000 }),
                make("t_once_past_recent", ReminderKind::Task, "Recent errand", ScheduleTimes::Once { at: now - 3_600_000 }),
                make("t_once_soon", ReminderKind::Task, "Soon errand", ScheduleTimes::Once { at: now + 3_600_000 }),
                make("t_once_later", ReminderKind::Task, "Later errand", ScheduleTimes::Once { at: now + 7_200_000 }),
            ],
            ..LegacySnapshot::default()
        };
        let _backend = attach_recording(app, seed, now);

        // Medications tab defaults to All and shows both medications.
        let med_snap = snapshot(app);
        assert_eq!(med_snap["reminders"]["tab"], "medication");
        assert_eq!(med_snap["reminders"]["filter"], "all");
        let med_names: Vec<&str> = med_snap["reminders"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap())
            .collect();
        assert_eq!(med_names, vec!["Ibuprofen", "Lisinopril"]);

        // Medications As needed filter isolates Ibuprofen.
        dispatch(app, json!({ "type": "set_reminders_filter", "filter": "as_needed" }));
        let as_needed_snap = snapshot(app);
        let as_needed_names: Vec<&str> = as_needed_snap["reminders"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap())
            .collect();
        assert_eq!(as_needed_names, vec!["Ibuprofen"]);

        // Tasks tab defaults to Recurring -> hides all one-time and backlog tasks.
        dispatch(app, json!({ "type": "switch_reminders_tab", "tab": "task" }));
        let task_snap = snapshot(app);
        assert_eq!(task_snap["reminders"]["tab"], "task");
        assert_eq!(task_snap["reminders"]["filter"], "recurring");
        let rec_names: Vec<&str> = task_snap["reminders"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap())
            .collect();
        assert_eq!(rec_names, vec!["Water plants"]);

        // Counts are reported accurately on each filter option.
        let filter_counts: Vec<(&str, u64)> = task_snap["reminders"]["filters"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| (f["filter"].as_str().unwrap(), f["count"].as_u64().unwrap()))
            .collect();
        assert_eq!(
            filter_counts,
            vec![
                ("recurring", 1),
                ("appointments", 0),
                ("backlog", 1),
                ("once", 4),
                ("all", 6)
            ]
        );

        // Backlog filter shows only backlog tasks.
        dispatch(app, json!({ "type": "set_reminders_filter", "filter": "backlog" }));
        let bl_snap = snapshot(app);
        let bl_names: Vec<&str> = bl_snap["reminders"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap())
            .collect();
        assert_eq!(bl_names, vec!["Call pharmacy"]);

        // One-time filter sorts upcoming soonest-first, then past most-recent-first.
        dispatch(app, json!({ "type": "set_reminders_filter", "filter": "once" }));
        let once_snap = snapshot(app);
        let once_names: Vec<&str> = once_snap["reminders"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            once_names,
            vec!["Soon errand", "Later errand", "Recent errand", "Old errand"]
        );

        // All filter shows every active task alphabetically.
        dispatch(app, json!({ "type": "set_reminders_filter", "filter": "all" }));
        assert_eq!(snapshot(app)["reminders"]["items"].as_array().unwrap().len(), 6);

        // Ignoring invalid as_needed filter on Tasks tab keeps current filter intact.
        dispatch(app, json!({ "type": "set_reminders_filter", "filter": "as_needed" }));
        assert_eq!(snapshot(app)["reminders"]["filter"], "all");

        // Switching back to Medications remembers its independent As needed filter.
        dispatch(app, json!({ "type": "switch_reminders_tab", "tab": "medication" }));
        assert_eq!(snapshot(app)["reminders"]["filter"], "as_needed");

        taskrx_app_free(app);
    }
}

#[test]
fn ffi_variable_units_consumed_deducts_and_reopens_supply() {
    unsafe {
        let app = taskrx_app_new();
        assert!(load_scene(app, "day"));
        let now = snapshot(app)["now_ms"].as_i64().unwrap();
        let scheduled = now - 1_800_000;

        let make_med = |id: &str, name: &str, schedule: ScheduleTimes, remaining: f64, per_dose: f64| {
            LegacyReminder {
                id: id.into(),
                user_id: "user_scene".into(),
                profile_id: default_profile_id(),
                kind: ReminderKind::Medication,
                name: name.into(),
                rxcui: None,
                dosage: Some("10mg".into()),
                instructions: None,
                schedule,
                timezone_policy: TimezonePolicy::default(),
                priority: Priority::Normal,
                tags: Vec::new(),
                pills_remaining: Some(remaining),
                pills_per_dose: Some(per_dose),
                refill_reminder_days: Some(7),
                caregiver_ids: Vec::new(),
                active: true,
                created_at: now - 86_400_000,
                updated_at: now - 86_400_000,
                pauses: Vec::new(),
                overrides: Vec::new(),
                notice_rules: Vec::new(),
            }
        };

        let sched_clock = {
            let z = jiff::Timestamp::from_millisecond(scheduled)
                .unwrap()
                .to_zoned(jiff::tz::TimeZone::get("America/New_York").unwrap());
            format!("{:02}:{:02}", z.hour(), z.minute())
        };

        let seed = LegacySnapshot {
            reminders: vec![
                make_med(
                    "m_sched",
                    "Prednisone",
                    ScheduleTimes::Daily {
                        times: vec![sched_clock],
                    },
                    10.0,
                    2.5,
                ),
                make_med(
                    "m_prn",
                    "Ibuprofen",
                    ScheduleTimes::AsNeeded {
                        min_gap_minutes: 240,
                        max_per_24h: Some(4),
                    },
                    6.0,
                    1.5,
                ),
            ],
            ..LegacySnapshot::default()
        };
        let backend = attach_recording(app, seed, now);

        // Take scheduled dose -> deducts 2.5 (remaining = 7.5).
        dispatch(
            app,
            json!({
                "type": "answer",
                "reminder_id": "m_sched",
                "scheduled_time_ms": scheduled,
                "action": "take"
            }),
        );
        let data = taskrx_desktop_service::data::Data::from_store(&backend.inner.store, "user_scene").unwrap();
        assert_eq!(data.reminder("m_sched").unwrap().pills_remaining, Some(7.5));
        assert_eq!(data.instances.len(), 1);
        assert_eq!(data.instances[0].units_consumed, Some(2.5));

        // Reopen scheduled dose -> refunds 2.5 (remaining = 10.0).
        dispatch(
            app,
            json!({
                "type": "answer",
                "reminder_id": "m_sched",
                "scheduled_time_ms": scheduled,
                "action": "reopen"
            }),
        );
        let data = taskrx_desktop_service::data::Data::from_store(&backend.inner.store, "user_scene").unwrap();
        assert_eq!(data.reminder("m_sched").unwrap().pills_remaining, Some(10.0));
        assert_eq!(data.instances[0].units_consumed, None);

        // Take as-needed dose -> deducts 1.5 (remaining = 4.5); undo_recent refunds 1.5 (remaining = 6.0).
        dispatch(app, json!({ "type": "take_as_needed", "reminder_id": "m_prn" }));
        let data = taskrx_desktop_service::data::Data::from_store(&backend.inner.store, "user_scene").unwrap();
        assert_eq!(data.reminder("m_prn").unwrap().pills_remaining, Some(4.5));

        dispatch(
            app,
            json!({ "type": "undo_recent", "reminder_id": "m_prn", "source": "as_needed" }),
        );
        let data = taskrx_desktop_service::data::Data::from_store(&backend.inner.store, "user_scene").unwrap();
        assert_eq!(data.reminder("m_prn").unwrap().pills_remaining, Some(6.0));

        taskrx_app_free(app);
    }
}

#[test]
fn ffi_cycle_and_phased_editing_and_course_completed_lifecycle() {
    unsafe {
        let app = taskrx_app_new();
        assert!(load_scene(app, "day"));
        let now = snapshot(app)["now_ms"].as_i64().unwrap();
        let backend = attach_recording(app, LegacySnapshot::default(), now);

        // 1. Add a Cycle medication on Add screen.
        dispatch(app, json!({ "type": "switch_screen", "screen": "add" }));
        dispatch(
            app,
            json!({ "type": "set_add_field", "field": "name", "value": "Hormone Cycle" }),
        );
        dispatch(app, json!({ "type": "set_add_schedule_kind", "kind": "cycle" }));
        dispatch(
            app,
            json!({ "type": "set_add_schedule_field", "field": "start_date", "value": "2026-11-24" }),
        );
        dispatch(
            app,
            json!({ "type": "set_add_schedule_field", "field": "active_days", "value": "21" }),
        );
        dispatch(
            app,
            json!({ "type": "set_add_schedule_field", "field": "off_days", "value": "7" }),
        );
        dispatch(
            app,
            json!({ "type": "set_add_schedule_field", "field": "times", "value": "8:00 AM" }),
        );
        dispatch(
            app,
            json!({ "type": "set_add_schedule_field", "field": "cycle_dose_units", "value": "2" }),
        );
        let before_cycle = snapshot(app);
        assert_eq!(before_cycle["add"]["can_save"], true);
        assert_eq!(
            before_cycle["add"]["schedule"]["reading_text"],
            "21d on / 7d off at 8:00 AM · 2 units · from Nov 24, 2026"
        );
        dispatch(app, json!({ "type": "save_add" }));
        assert_eq!(snapshot(app)["toast"]["text"], "Hormone Cycle added");

        // 2. Add a Phased medication with a rest stage + remove_phase action.
        dispatch(app, json!({ "type": "switch_screen", "screen": "add" }));
        dispatch(
            app,
            json!({ "type": "set_add_field", "field": "name", "value": "Prednisone Taper" }),
        );
        dispatch(app, json!({ "type": "set_add_schedule_kind", "kind": "phased" }));
        dispatch(
            app,
            json!({ "type": "set_add_schedule_field", "field": "start_date", "value": "2026-11-24" }),
        );
        dispatch(
            app,
            json!({ "type": "set_phase_field", "target": "add", "index": 0, "field": "duration_days", "value": "5" }),
        );
        dispatch(
            app,
            json!({ "type": "set_phase_field", "target": "add", "index": 0, "field": "times", "value": "9:00 AM" }),
        );
        dispatch(
            app,
            json!({ "type": "set_phase_field", "target": "add", "index": 0, "field": "dose_units", "value": "3" }),
        );
        dispatch(app, json!({ "type": "add_phase", "target": "add" }));
        dispatch(
            app,
            json!({ "type": "set_phase_field", "target": "add", "index": 1, "field": "duration_days", "value": "2" }),
        );
        dispatch(
            app,
            json!({ "type": "set_phase_field", "target": "add", "index": 1, "field": "times", "value": "" }),
        );
        dispatch(app, json!({ "type": "add_phase", "target": "add" }));
        dispatch(
            app,
            json!({ "type": "set_phase_field", "target": "add", "index": 2, "field": "duration_days", "value": "4" }),
        );
        dispatch(
            app,
            json!({ "type": "set_phase_field", "target": "add", "index": 2, "field": "dose_units", "value": "1" }),
        );
        // Remove the extra rest stage, then verify 2 stages remain.
        dispatch(app, json!({ "type": "remove_phase", "target": "add", "index": 1 }));
        let before_phased = snapshot(app);
        assert_eq!(before_phased["add"]["schedule"]["phases"].as_array().unwrap().len(), 2);
        assert_eq!(before_phased["add"]["can_save"], true);
        dispatch(app, json!({ "type": "save_add" }));
        assert_eq!(snapshot(app)["toast"]["text"], "Prednisone Taper added");

        // Both Cycle and Phased appear under Reminders -> Medications -> Recurring filter.
        dispatch(app, json!({ "type": "switch_screen", "screen": "reminders" }));
        dispatch(app, json!({ "type": "set_reminders_filter", "filter": "recurring" }));
        let rem_names: Vec<String> = snapshot(app)["reminders"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(rem_names, vec!["Hormone Cycle", "Prednisone Taper"]);

        // Edit Prednisone Taper and confirm phase stages round-trip into editor.
        let pred_id = snapshot(app)["reminders"]["items"][1]["id"]
            .as_str()
            .unwrap()
            .to_string();
        dispatch(
            app,
            json!({ "type": "toggle_edit_reminder", "reminder_id": pred_id }),
        );
        let edit_snap = snapshot(app);
        assert_eq!(edit_snap["reminders"]["editing"]["schedule"]["kind"], "phased");
        assert_eq!(
            edit_snap["reminders"]["editing"]["schedule"]["phases"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            edit_snap["reminders"]["editing"]["schedule"]["phases"][0]["dose_units"],
            "3"
        );
        assert_eq!(
            edit_snap["reminders"]["editing"]["schedule"]["phases"][1]["duration_days"],
            "4"
        );
        let _ = backend.take_writes();

        // 3. CourseCompleted snapshot state: finished Phased emits course_completed + Stop only,
        // while a Phased course with a future live override remains active.
        let seed_finished = LegacySnapshot {
            reminders: vec![
                LegacyReminder {
                    id: "p_done".into(),
                    user_id: "user_scene".into(),
                    profile_id: default_profile_id(),
                    kind: ReminderKind::Medication,
                    name: "Finished Taper".into(),
                    rxcui: None,
                    dosage: None,
                    instructions: None,
                    schedule: ScheduleTimes::Phased {
                        anchor_date: "2026-11-01".into(),
                        phases: vec![taskrx_core::domain::PhaseRule {
                            duration_days: 5,
                            times: vec!["09:00".into()],
                            dose_units: Some(2.0),
                        }],
                    },
                    timezone_policy: TimezonePolicy::default(),
                    priority: Priority::Normal,
                    tags: Vec::new(),
                    pills_remaining: None,
                    pills_per_dose: None,
                    refill_reminder_days: None,
                    caregiver_ids: Vec::new(),
                    active: true,
                    created_at: now - 30 * 86_400_000,
                    updated_at: now - 30 * 86_400_000,
                    pauses: Vec::new(),
                    overrides: Vec::new(),
                    notice_rules: Vec::new(),
                },
                LegacyReminder {
                    id: "p_override".into(),
                    user_id: "user_scene".into(),
                    profile_id: default_profile_id(),
                    kind: ReminderKind::Medication,
                    name: "Moved Final Dose".into(),
                    rxcui: None,
                    dosage: None,
                    instructions: None,
                    schedule: ScheduleTimes::Phased {
                        anchor_date: "2026-11-01".into(),
                        phases: vec![taskrx_core::domain::PhaseRule {
                            duration_days: 5,
                            times: vec!["09:00".into()],
                            dose_units: Some(2.0),
                        }],
                    },
                    timezone_policy: TimezonePolicy::default(),
                    priority: Priority::Normal,
                    tags: Vec::new(),
                    pills_remaining: None,
                    pills_per_dose: None,
                    refill_reminder_days: None,
                    caregiver_ids: Vec::new(),
                    active: true,
                    created_at: now - 30 * 86_400_000,
                    updated_at: now - 30 * 86_400_000,
                    pauses: Vec::new(),
                    overrides: vec![taskrx_core::domain::OccurrenceOverride {
                        from: "2026-11-05T09:00[America/New_York]"
                            .parse::<jiff::Zoned>()
                            .unwrap()
                            .timestamp()
                            .as_millisecond(),
                        to: now + 86_400_000,
                        notice_id: None,
                    }],
                    notice_rules: Vec::new(),
                },
            ],
            ..LegacySnapshot::default()
        };
        let _backend2 = attach_recording(app, seed_finished, now);
        dispatch(app, json!({ "type": "set_reminders_filter", "filter": "all" }));
        let lifecycle_snap = snapshot(app);
        let items = lifecycle_snap["reminders"]["items"].as_array().unwrap();
        let done_item = items.iter().find(|r| r["id"] == "p_done").unwrap();
        assert_eq!(done_item["phase"], "course_completed");
        assert_eq!(done_item["phase_text"], "Course completed");
        let done_actions: Vec<&str> = done_item["actions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["action"].as_str().unwrap())
            .collect();
        assert_eq!(done_actions, vec!["stop"]);

        let override_item = items.iter().find(|r| r["id"] == "p_override").unwrap();
        assert_eq!(override_item["phase"], "active");

        // Attempting to pause a course-completed reminder is refused.
        dispatch(app, json!({ "type": "pause", "reminder_id": "p_done" }));
        assert_eq!(snapshot(app)["toast"]["failed"], true);

        taskrx_app_free(app);
    }
}

#[test]
fn ffi_supply_check_and_custom_dose_override_surface_correctly() {
    unsafe {
        let app = taskrx_app_new();
        assert!(load_scene(app, "day"));
        let now = snapshot(app)["now_ms"].as_i64().unwrap();
        let scheduled = now - 1_800_000;
        let zone = jiff::tz::TimeZone::get("America/New_York").unwrap();
        let z = jiff::Timestamp::from_millisecond(scheduled)
            .unwrap()
            .to_zoned(zone);
        let sched_clock = format!("{:02}:{:02}", z.hour(), z.minute());
        let anchor_date = z.date().to_string();

        let make_med = |id: &str, name: &str, schedule: ScheduleTimes, rem: Option<f64>, per_dose: Option<f64>| {
            LegacyReminder {
                id: id.into(),
                user_id: "user_scene".into(),
                profile_id: default_profile_id(),
                kind: ReminderKind::Medication,
                name: name.into(),
                rxcui: None,
                dosage: Some("10mg".into()),
                instructions: None,
                schedule,
                timezone_policy: TimezonePolicy::default(),
                priority: Priority::Normal,
                tags: Vec::new(),
                pills_remaining: rem,
                pills_per_dose: per_dose,
                refill_reminder_days: Some(7),
                caregiver_ids: Vec::new(),
                active: true,
                created_at: now - 86_400_000,
                updated_at: now - 86_400_000,
                pauses: Vec::new(),
                overrides: Vec::new(),
                notice_rules: Vec::new(),
            }
        };

        let seed = LegacySnapshot {
            reminders: vec![
                make_med(
                    "m_taper",
                    "Prednisone",
                    ScheduleTimes::Phased {
                        anchor_date,
                        phases: vec![taskrx_core::domain::PhaseRule {
                            duration_days: 5,
                            times: vec![sched_clock.clone()],
                            dose_units: Some(3.0),
                        }],
                    },
                    Some(10.0),
                    Some(1.0),
                ),
                make_med(
                    "m_daily",
                    "Aspirin",
                    ScheduleTimes::Daily {
                        times: vec![sched_clock],
                    },
                    Some(30.0),
                    Some(2.0),
                ),
                make_med(
                    "m_untracked",
                    "Vitamin C",
                    ScheduleTimes::Daily {
                        times: vec!["22:00".into()],
                    },
                    None,
                    Some(1.0),
                ),
            ],
            ..LegacySnapshot::default()
        };
        let _backend = attach_recording(app, seed, now);

        // 1. Today rows surface scheduled dose_units when it differs from pills_per_dose.
        let today_snap = snapshot(app);
        let meds = today_snap["today"]["medications"].as_array().unwrap();
        let taper_row = meds.iter().find(|r| r["reminder_id"] == "m_taper").unwrap();
        assert_eq!(taper_row["dose_units"], 3.0);
        assert_eq!(taper_row["dose_text"], "Dose: 3 units");

        let daily_row = meds.iter().find(|r| r["reminder_id"] == "m_daily").unwrap();
        assert_eq!(daily_row["dose_units"], 2.0);
        assert!(daily_row["dose_text"].is_null());

        // Invalid custom units_consumed is refused with error toast.
        dispatch(
            app,
            json!({
                "type": "answer",
                "reminder_id": "m_daily",
                "scheduled_time_ms": scheduled,
                "action": "take",
                "units_consumed": -1.0
            }),
        );
        assert_eq!(snapshot(app)["toast"]["failed"], true);

        // Custom dose override freezes explicit 1.5 instead of 2.0 and surfaces on completed row.
        dispatch(
            app,
            json!({
                "type": "answer",
                "reminder_id": "m_daily",
                "scheduled_time_ms": scheduled,
                "action": "take",
                "units_consumed": 1.5
            }),
        );
        assert_eq!(snapshot(app)["toast"]["text"], "Aspirin taken (1.5 units)");

        // 1-click Take on Phased row freezes scheduled_dose_units_at (3.0) rather than pills_per_dose (1.0).
        dispatch(
            app,
            json!({
                "type": "answer",
                "reminder_id": "m_taper",
                "scheduled_time_ms": scheduled,
                "action": "take"
            }),
        );
        assert_eq!(snapshot(app)["toast"]["text"], "Prednisone taken");

        dispatch(app, json!({ "type": "toggle_hide_done" }));
        let done_snap = snapshot(app);
        let done_meds = done_snap["today"]["medications"].as_array().unwrap();
        let done_daily = done_meds.iter().find(|r| r["reminder_id"] == "m_daily").unwrap();
        assert_eq!(done_daily["units_consumed"], 1.5);
        assert_eq!(done_daily["dose_text"], "1.5 units taken");

        let done_taper = done_meds.iter().find(|r| r["reminder_id"] == "m_taper").unwrap();
        assert_eq!(done_taper["units_consumed"], 3.0);
        assert_eq!(done_taper["dose_text"], "3 units taken");

        // 2. Supply check on Reminders -> Medications tab.
        dispatch(app, json!({ "type": "switch_screen", "screen": "reminders" }));
        assert_eq!(snapshot(app)["reminders"]["supply_check"]["open"], false);
        dispatch(app, json!({ "type": "toggle_supply_check" }));
        dispatch(app, json!({ "type": "set_supply_check_days", "days": "14" }));

        let sc_snap = snapshot(app);
        let sc = &sc_snap["reminders"]["supply_check"];
        assert_eq!(sc["open"], true);
        assert_eq!(sc["days"], 14);
        assert_eq!(sc["days_valid"], true);
        let sc_items = sc["items"].as_array().unwrap();
        assert_eq!(sc_items.len(), 3);

        // Sorted alphabetically: Aspirin (28.5 remaining, 28 needed -> Enough),
        // Prednisone (7 remaining, 12 needed -> Short 5),
        // Vitamin C (untracked -> Not tracked).
        assert_eq!(sc_items[0]["name"], "Aspirin");
        assert_eq!(sc_items[0]["status_text"], "Enough");
        assert_eq!(sc_items[1]["name"], "Prednisone");
        assert_eq!(sc_items[1]["occurrence_count"], 4);
        assert_eq!(sc_items[1]["units_needed"], 12.0);
        assert_eq!(sc_items[1]["status_text"], "Short 5");
        assert_eq!(sc_items[2]["name"], "Vitamin C");
        assert_eq!(sc_items[2]["status_text"], "Not tracked");

        // Invalid custom days surfaces error_text and empties items.
        dispatch(app, json!({ "type": "set_supply_check_days", "days": "0" }));
        let bad_sc = snapshot(app);
        assert_eq!(bad_sc["reminders"]["supply_check"]["days_valid"], false);
        assert!(bad_sc["reminders"]["supply_check"]["error_text"].is_string());
        assert!(bad_sc["reminders"]["supply_check"]["items"].as_array().unwrap().is_empty());

        taskrx_app_free(app);
    }
}

#[test]
fn ffi_multi_profile_lifecycle_isolation_and_defaults() {
    unsafe {
        let app = taskrx_app_new();
        assert!(load_scene(app, "day"));
        let now = snapshot(app)["now_ms"].as_i64().unwrap();
        let zone = jiff::tz::TimeZone::get("America/New_York").unwrap();
        let soon_z = jiff::Timestamp::from_millisecond(now + 1_800_000)
            .unwrap()
            .to_zoned(zone);
        let soon_clock = format!("{:02}:{:02}", soon_z.hour(), soon_z.minute());

        let make_rem = |id: &str, profile_id: &str, kind: ReminderKind, name: &str, schedule: ScheduleTimes, remaining: Option<f64>| {
            LegacyReminder {
                id: id.into(),
                user_id: "user_scene".into(),
                profile_id: profile_id.into(),
                kind,
                name: name.into(),
                rxcui: None,
                dosage: None,
                instructions: None,
                schedule,
                timezone_policy: TimezonePolicy::default(),
                priority: Priority::Normal,
                tags: Vec::new(),
                pills_remaining: remaining,
                pills_per_dose: (kind == ReminderKind::Medication).then_some(1.0),
                refill_reminder_days: None,
                caregiver_ids: Vec::new(),
                active: true,
                created_at: now - 3 * 86_400_000,
                updated_at: now - 3 * 86_400_000,
                pauses: Vec::new(),
                overrides: Vec::new(),
                notice_rules: Vec::new(),
            }
        };

        let seed = LegacySnapshot {
            reminders: vec![
                make_rem(
                    "self_med_1",
                    "self",
                    ReminderKind::Medication,
                    "Calcium",
                    ScheduleTimes::Daily {
                        times: vec![soon_clock.clone()],
                    },
                    Some(20.0),
                ),
                make_rem(
                    "self_med_2",
                    "self",
                    ReminderKind::Medication,
                    "Iron",
                    ScheduleTimes::Daily {
                        times: vec![soon_clock.clone()],
                    },
                    Some(20.0),
                ),
                make_rem("self_bl", "self", ReminderKind::Task, "Self backlog", ScheduleTimes::None, None),
            ],
            ..LegacySnapshot::default()
        };
        let backend = attach_recording(app, seed, now);

        // 1. Single-profile default: multi_profile is false, only "self" ("Me") is present.
        let s0 = snapshot(app);
        assert_eq!(s0["profiles"]["active_profile_id"], "self");
        assert_eq!(s0["profiles"]["active_profile_name"], "Me");
        assert_eq!(s0["profiles"]["multi_profile"], false);
        assert_eq!(s0["profiles"]["panel_open"], false);
        assert_eq!(s0["profiles"]["items"].as_array().unwrap().len(), 1);
        assert_eq!(s0["profiles"]["items"][0]["is_default"], true);
        assert_eq!(s0["profiles"]["items"][0]["active"], true);
        assert_eq!(s0["today"]["batch_slots"].as_array().unwrap().len(), 1);

        // 2. Toggle panel, refuse empty name & archiving "self", then add "Mom" and rename "self".
        dispatch(app, json!({ "type": "toggle_profiles_panel" }));
        assert_eq!(snapshot(app)["profiles"]["panel_open"], true);

        dispatch(app, json!({ "type": "add_profile", "name": "   " }));
        assert_eq!(snapshot(app)["toast"]["failed"], true);
        assert!(snapshot(app)["profiles"]["error"].is_string());

        dispatch(app, json!({ "type": "archive_profile", "profile_id": "self" }));
        assert_eq!(snapshot(app)["toast"]["failed"], true);

        dispatch(app, json!({ "type": "add_profile", "name": "Mom" }));
        dispatch(app, json!({ "type": "rename_profile", "profile_id": "self", "name": "Alex" }));

        let s1 = snapshot(app);
        assert_eq!(s1["profiles"]["multi_profile"], true);
        assert_eq!(s1["profiles"]["active_profile_name"], "Alex");
        assert!(s1["profiles"]["error"].is_null());
        let items = s1["profiles"]["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        let mom_id = items
            .iter()
            .find(|p| p["name"] == "Mom")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        // 3. Add a scheduled medication for Mom via set_add_profile while active profile is still "self",
        //    then add a backlog med after switching to Mom.
        dispatch(app, json!({ "type": "switch_screen", "screen": "add" }));
        dispatch(app, json!({ "type": "set_add_profile", "profile_id": mom_id }));
        dispatch(app, json!({ "type": "set_add_field", "field": "name", "value": "Atorvastatin" }));
        dispatch(app, json!({ "type": "set_add_schedule_kind", "kind": "daily" }));
        dispatch(app, json!({ "type": "set_add_schedule_field", "field": "times", "value": "8:00 AM" }));
        dispatch(app, json!({ "type": "save_add" }));

        // Active profile stayed "self": Today/Backlog/Reminders/Supply check only show "self".
        let s_self = snapshot(app);
        assert_eq!(s_self["profiles"]["active_profile_id"], "self");
        assert_eq!(s_self["badges"]["backlog"], 1);
        assert_eq!(s_self["reminders"]["items"].as_array().unwrap().len(), 2);
        assert!(!s_self["reminders"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["name"] == "Atorvastatin"));

        // Switch to Mom: Today, Catch up, Backlog, Reminders, Supply check, and badges isolate to Mom.
        dispatch(app, json!({ "type": "switch_profile", "profile_id": mom_id }));
        dispatch(app, json!({ "type": "switch_screen", "screen": "add" }));
        assert_eq!(snapshot(app)["add"]["profile_id"], mom_id);
        dispatch(app, json!({ "type": "set_add_field", "field": "name", "value": "Mom PRN" }));
        dispatch(app, json!({ "type": "set_add_schedule_kind", "kind": "none" }));
        dispatch(app, json!({ "type": "save_add" }));

        dispatch(app, json!({ "type": "switch_screen", "screen": "reminders" }));
        dispatch(app, json!({ "type": "toggle_supply_check" }));
        let s_mom = snapshot(app);
        assert_eq!(s_mom["profiles"]["active_profile_id"], mom_id);
        assert_eq!(s_mom["profiles"]["active_profile_name"], "Mom");
        assert_eq!(s_mom["badges"]["backlog"], 1);
        assert_eq!(s_mom["backlog"]["items"][0]["name"], "Mom PRN");
        // No cross-profile batch slot leakage: Mom has 0 batch slots while self had 1.
        assert!(s_mom["today"]["batch_slots"].as_array().unwrap().is_empty());
        assert_eq!(s_mom["reminders"]["items"].as_array().unwrap().len(), 2);
        let sc_items = s_mom["reminders"]["supply_check"]["items"].as_array().unwrap();
        assert_eq!(sc_items.len(), 1);
        assert_eq!(sc_items[0]["name"], "Atorvastatin");

        // 4. Edit reminder surfaces read-only profile_id / profile_name and keeps profile_id immutable.
        let atorv_id = s_mom["reminders"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == "Atorvastatin")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        dispatch(app, json!({ "type": "toggle_edit_reminder", "reminder_id": atorv_id }));
        let edit_snap = snapshot(app);
        assert_eq!(edit_snap["reminders"]["editing"]["profile_id"], mom_id);
        assert_eq!(edit_snap["reminders"]["editing"]["profile_name"], "Mom");
        dispatch(app, json!({ "type": "set_edit_field", "field": "name", "value": "Atorvastatin Calcium" }));
        dispatch(app, json!({ "type": "save_edit_reminder" }));

        let stored = taskrx_desktop_service::data::Data::from_store(&backend.inner.store, "user_scene").unwrap();
        assert_eq!(stored.reminder(&atorv_id).unwrap().profile_id, mom_id);
        assert_eq!(stored.reminder(&atorv_id).unwrap().name, "Atorvastatin Calcium");

        // 5. Archiving the currently active profile falls back to "self" and returns multi_profile=false.
        dispatch(app, json!({ "type": "archive_profile", "profile_id": mom_id }));
        let s_after_arch = snapshot(app);
        assert_eq!(s_after_arch["profiles"]["active_profile_id"], "self");
        assert_eq!(s_after_arch["profiles"]["active_profile_name"], "Alex");
        assert_eq!(s_after_arch["profiles"]["multi_profile"], false);
        assert_eq!(s_after_arch["profiles"]["items"].as_array().unwrap().len(), 1);

        taskrx_app_free(app);
    }
}

#[test]
fn phase4_fixed_zone_spacing_split_batches_and_anchored_plan_proposals() {
    let now = "2026-11-18T08:00[America/New_York]"
        .parse::<jiff::Zoned>()
        .unwrap()
        .timestamp()
        .as_millisecond();
    let make_med = |id: &str, name: &str, time: &str, tz_policy: TimezonePolicy| LegacyReminder {
        id: id.into(),
        user_id: "user_scene".into(),
        profile_id: default_profile_id(),
        kind: ReminderKind::Medication,
        name: name.into(),
        rxcui: None,
        dosage: Some("10mg".into()),
        instructions: None,
        schedule: ScheduleTimes::Daily {
            times: vec![time.into()],
        },
        timezone_policy: tz_policy,
        priority: Priority::Normal,
        tags: Vec::new(),
        pills_remaining: Some(30.0),
        pills_per_dose: Some(1.0),
        refill_reminder_days: Some(7),
        caregiver_ids: Vec::new(),
        active: true,
        created_at: now - 30 * 86_400_000,
        updated_at: now - 30 * 86_400_000,
        pauses: Vec::new(),
        overrides: Vec::new(),
        notice_rules: Vec::new(),
    };
    let make_task = |id: &str, name: &str| LegacyReminder {
        id: id.into(),
        user_id: "user_scene".into(),
        profile_id: default_profile_id(),
        kind: ReminderKind::Task,
        name: name.into(),
        rxcui: None,
        dosage: None,
        instructions: None,
        schedule: ScheduleTimes::Daily {
            times: vec!["09:00".into()],
        },
        timezone_policy: TimezonePolicy::FollowLocalClock,
        priority: Priority::Normal,
        tags: Vec::new(),
        pills_remaining: None,
        pills_per_dose: None,
        refill_reminder_days: None,
        caregiver_ids: Vec::new(),
        active: true,
        created_at: now - 30 * 86_400_000,
        updated_at: now - 30 * 86_400_000,
        pauses: Vec::new(),
        overrides: Vec::new(),
        notice_rules: Vec::new(),
    };

    let snap = LegacySnapshot {
        reminders: vec![
            make_med("m_a", "Aspirin", "08:00", TimezonePolicy::FollowLocalClock),
            make_med(
                "m_b",
                "Levothyroxine",
                "08:00",
                TimezonePolicy::FixedZone {
                    zone_id: "America/New_York".into(),
                },
            ),
            make_med("m_c", "Calcium", "08:00", TimezonePolicy::FollowLocalClock),
            make_med("m_d", "Vitamin D", "08:00", TimezonePolicy::FollowLocalClock),
            make_task("t_prep", "Call clinic"),
        ],
        ..LegacySnapshot::default()
    };

    unsafe {
        let app = taskrx_app_new();
        {
            let mut guard = (&*app).inner.state.lock().unwrap();
            guard.fixed_now = Some(now);
            guard.zone = jiff::tz::TimeZone::get("America/New_York").unwrap();
        }
        let backend = attach_recording(app, snap, now);

        // 1. FixedZone label surfaces on Today row and Reminders item, and can be created/edited.
        let s0 = snapshot(app);
        let levo_row = s0["today"]["medications"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["reminder_id"] == "m_b")
            .unwrap();
        assert_eq!(levo_row["timezone_label"], "America/New_York");

        dispatch(app, json!({ "type": "switch_screen", "screen": "add" }));
        dispatch(app, json!({ "type": "set_add_field", "field": "name", "value": "Travel Med" }));
        dispatch(
            app,
            json!({ "type": "set_add_schedule_field", "field": "times", "value": "9:00 AM" }),
        );
        dispatch(
            app,
            json!({
                "type": "set_add_timezone_policy",
                "mode": "fixed_zone",
                "zone_id": "Not/Valid_Zone"
            }),
        );
        assert_eq!(snapshot(app)["add"]["timezone_valid"], false);
        assert_eq!(snapshot(app)["add"]["can_save"], false);

        dispatch(
            app,
            json!({
                "type": "set_add_timezone_policy",
                "mode": "fixed_zone",
                "zone_id": "Europe/London"
            }),
        );
        assert_eq!(snapshot(app)["add"]["timezone_valid"], true);
        assert_eq!(snapshot(app)["add"]["can_save"], true);
        dispatch(app, json!({ "type": "save_add" }));

        dispatch(app, json!({ "type": "switch_screen", "screen": "reminders" }));
        let s_rem = snapshot(app);
        let travel_item = s_rem["reminders"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == "Travel Med")
            .unwrap();
        assert_eq!(travel_item["timezone_policy"], "fixed_zone");
        assert_eq!(travel_item["timezone_label"], "Europe/London");
        let travel_id = travel_item["id"].as_str().unwrap().to_string();

        // Edit Travel Med back to follow_local_clock.
        dispatch(
            app,
            json!({ "type": "toggle_edit_reminder", "reminder_id": travel_id }),
        );
        assert_eq!(
            snapshot(app)["reminders"]["editing"]["timezone_policy"],
            "fixed_zone"
        );
        dispatch(
            app,
            json!({ "type": "set_edit_timezone_policy", "mode": "follow_local_clock" }),
        );
        dispatch(app, json!({ "type": "save_edit_reminder" }));
        let travel_after = snapshot(app)["reminders"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == travel_id)
            .unwrap()
            .clone();
        assert_eq!(travel_after["timezone_policy"], "follow_local_clock");
        assert!(travel_after["timezone_label"].is_null());

        // 2. SpacingRule splits 4 meds at 08:00 into 2 groups, isolates BatchAnswer, and reports non-clinical wait.
        dispatch(app, json!({ "type": "switch_screen", "screen": "today" }));
        // Before any rule, all 4 meds at 08:00 form 1 batch.
        assert_eq!(snapshot(app)["today"]["batch_slots"].as_array().unwrap().len(), 1);
        assert_eq!(snapshot(app)["today"]["batch_slots"][0]["count"], 4);

        // Add spacing rules so [m_a, m_b] and [m_c, m_d] are separated into 2 distinct groups:
        // m_b <-> m_c (240 min), m_b <-> m_d (240 min), m_a <-> m_c (120 min), m_a <-> m_d (120 min).
        dispatch(app, json!({ "type": "toggle_spacing_rules_panel", "open": true }));
        for (a, b, gap, label) in [
            ("m_b", "m_c", "240", "4 hours apart"),
            ("m_b", "m_d", "240", "4 hours apart"),
            ("m_a", "m_c", "120", "2 hours apart"),
            ("m_a", "m_d", "120", "2 hours apart"),
        ] {
            dispatch(
                app,
                json!({
                    "type": "set_spacing_rule_draft",
                    "reminder_a_id": a,
                    "reminder_b_id": b,
                    "min_gap_minutes": gap,
                    "label": label
                }),
            );
            dispatch(app, json!({ "type": "save_spacing_rule" }));
        }
        dispatch(app, json!({ "type": "toggle_spacing_rules_panel", "open": false }));

        let s_split = snapshot(app);
        let slots = s_split["today"]["batch_slots"].as_array().unwrap();
        assert_eq!(slots.len(), 2, "expected 2 split batches at 08:00: {slots:?}");
        assert_ne!(slots[0]["batch_group"], slots[1]["batch_group"]);
        for slot in slots {
            let ids: Vec<&str> = slot["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["reminder_id"].as_str().unwrap())
                .collect();
            assert!(!(ids.contains(&"m_b") && ids.contains(&"m_c")));
        }

        // Answer ONLY the batch containing Levothyroxine (m_b).
        let levo_slot = slots
            .iter()
            .find(|slot| {
                slot["rows"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["reminder_id"] == "m_b")
            })
            .unwrap();
        dispatch(
            app,
            json!({
                "type": "batch_answer",
                "scheduled_time_ms": levo_slot["scheduled_time_ms"],
                "batch_group": levo_slot["batch_group"],
                "action": "take"
            }),
        );

        // Verify m_b & m_a completed while m_c & m_d remain Pending in their own batch!
        let s_after_batch = snapshot(app);
        let remaining_slots = s_after_batch["today"]["batch_slots"].as_array().unwrap();
        assert_eq!(remaining_slots.len(), 1);
        let remaining_ids: Vec<&str> = remaining_slots[0]["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["reminder_id"].as_str().unwrap())
            .collect();
        assert!(remaining_ids.contains(&"m_c"));
        assert!(remaining_ids.contains(&"m_d"));

        // Verify Calcium (m_c) displays non-clinical spacing_wait_text (no clinical/interaction wording).
        let calcium_row = s_after_batch["today"]["medications"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["reminder_id"] == "m_c")
            .unwrap();
        let wait_text = calcium_row["spacing_wait_text"].as_str().unwrap();
        assert!(wait_text.contains("Spacing rule: wait until 12:00 PM"), "got: {wait_text}");
        assert!(wait_text.contains("4 hours after Levothyroxine"), "got: {wait_text}");
        assert!(!wait_text.to_lowercase().contains("interaction"));
        assert!(!wait_text.to_lowercase().contains("safe"));

        // 3. Anchored Plan: create + shift anchor NEVER auto-mutates Reminders; explicit approval does.
        dispatch(app, json!({ "type": "toggle_plans_panel", "open": true }));
        dispatch(
            app,
            json!({ "type": "set_plan_draft_field", "field": "name", "value": "Procedure prep" }),
        );
        dispatch(
            app,
            json!({ "type": "set_plan_draft_field", "field": "anchor_date", "value": "2026-11-25" }),
        );
        dispatch(
            app,
            json!({ "type": "set_plan_draft_field", "field": "anchor_time", "value": "09:00" }),
        );
        dispatch(
            app,
            json!({ "type": "set_plan_step_field", "index": 0, "field": "reminder_id", "value": "m_c" }),
        );
        dispatch(
            app,
            json!({ "type": "set_plan_step_field", "index": 0, "field": "offset_days", "value": "-1" }),
        );
        dispatch(
            app,
            json!({ "type": "set_plan_step_field", "index": 0, "field": "time", "value": "18:00" }),
        );
        dispatch(app, json!({ "type": "add_plan_step" }));
        dispatch(
            app,
            json!({ "type": "set_plan_step_field", "index": 1, "field": "reminder_id", "value": "t_prep" }),
        );
        dispatch(
            app,
            json!({ "type": "set_plan_step_field", "index": 1, "field": "offset_days", "value": "0" }),
        );
        dispatch(
            app,
            json!({ "type": "set_plan_step_field", "index": 1, "field": "time", "value": "14:00" }),
        );
        dispatch(
            app,
            json!({ "type": "set_plan_step_field", "index": 1, "field": "action", "value": "override_occurrence" }),
        );
        dispatch(app, json!({ "type": "save_plan" }));

        let s_plan = snapshot(app);
        assert_eq!(s_plan["plans"]["items"].as_array().unwrap().len(), 1);
        let plan_id = s_plan["plans"]["items"][0]["id"].as_str().unwrap().to_string();
        assert_eq!(s_plan["plans"]["pending_proposals_count"], 2);
        assert_eq!(s_plan["proposals"]["notices"].as_array().unwrap().len(), 0);
        assert_eq!(s_plan["proposals"]["plan_proposals"].as_array().unwrap().len(), 1);

        // Neither m_c nor t_prep was mutated by Plan creation!
        let stored_before =
            taskrx_desktop_service::data::Data::from_store(&backend.inner.store, "user_scene")
                .unwrap();
        assert_eq!(
            stored_before.reminder("m_c").unwrap().schedule,
            ScheduleTimes::Daily {
                times: vec!["08:00".into()]
            }
        );
        assert!(stored_before.reminder("t_prep").unwrap().overrides.is_empty());

        // Dismiss one proposal -> pending count drops to 1.
        dispatch(
            app,
            json!({ "type": "dismiss_plan_proposal", "plan_id": plan_id, "step_id": "step-1" }),
        );
        assert_eq!(snapshot(app)["plans"]["pending_proposals_count"], 1);

        // Shift anchor T0 -> resurfaces dismissed proposal AND still does NOT mutate reminders!
        dispatch(
            app,
            json!({
                "type": "shift_plan_anchor",
                "plan_id": plan_id,
                "anchor_date": "2026-11-27",
                "anchor_time": "10:00"
            }),
        );
        assert_eq!(snapshot(app)["plans"]["pending_proposals_count"], 2);
        let stored_after_shift =
            taskrx_desktop_service::data::Data::from_store(&backend.inner.store, "user_scene")
                .unwrap();
        assert_eq!(
            stored_after_shift.reminder("m_c").unwrap().schedule,
            ScheduleTimes::Daily {
                times: vec!["08:00".into()]
            }
        );
        assert!(stored_after_shift.reminder("t_prep").unwrap().overrides.is_empty());

        // Explicitly approve all proposals for the plan -> ordinary ReminderFieldUpdated events written.
        dispatch(
            app,
            json!({ "type": "approve_plan_proposal", "plan_id": plan_id }),
        );
        let stored_after_approve =
            taskrx_desktop_service::data::Data::from_store(&backend.inner.store, "user_scene")
                .unwrap();
        assert_eq!(
            stored_after_approve.reminder("m_c").unwrap().schedule,
            ScheduleTimes::Daily {
                times: vec!["18:00".into()]
            }
        );
        assert_eq!(stored_after_approve.reminder("t_prep").unwrap().overrides.len(), 1);
        assert_eq!(snapshot(app)["plans"]["pending_proposals_count"], 0);

        taskrx_app_free(app);
    }
}

#[test]
fn templates_save_from_reminder_prefill_add_update_and_delete() {
    unsafe {
        let app = taskrx_app_new();
        assert!(load_scene(app, "day"));
        let now = snapshot(app)["now_ms"].as_i64().unwrap();

        let snap = LegacySnapshot {
            reminders: vec![LegacyReminder {
                id: "m_lis".into(),
                user_id: "user_scene".into(),
                profile_id: default_profile_id(),
                kind: ReminderKind::Medication,
                name: "Lisinopril".into(),
                rxcui: Some("314076".into()),
                dosage: Some("10 mg".into()),
                instructions: Some("Take with water".into()),
                schedule: ScheduleTimes::Daily {
                    times: vec!["08:00".into(), "20:00".into()],
                },
                timezone_policy: TimezonePolicy::FixedZone {
                    zone_id: "America/Chicago".into(),
                },
                priority: Priority::Normal,
                tags: vec!["bp".into(), "morning".into()],
                pills_remaining: Some(30.0),
                pills_per_dose: Some(1.5),
                refill_reminder_days: Some(7),
                caregiver_ids: Vec::new(),
                active: true,
                created_at: now - 10_000,
                updated_at: now - 10_000,
                pauses: Vec::new(),
                overrides: Vec::new(),
                notice_rules: Vec::new(),
            }],
            ..LegacySnapshot::default()
        };
        let backend = attach_recording(app, snap, now);

        // 1. Save reminder as template from Reminders screen.
        dispatch(
            app,
            json!({ "type": "save_reminder_as_template", "reminder_id": "m_lis" }),
        );
        let s1 = snapshot(app);
        assert_eq!(s1["templates"]["count"], 1);
        let tpl = &s1["templates"]["items"][0];
        let tpl_id = tpl["id"].as_str().unwrap().to_string();
        assert_eq!(tpl["name"], "Lisinopril");
        assert_eq!(tpl["kind"], "medication");
        assert_eq!(tpl["dosage"], "10 mg");
        assert_eq!(tpl["instructions"], "Take with water");
        assert_eq!(tpl["timezone_policy"], "fixed_zone");
        assert_eq!(tpl["timezone_zone_id"], "America/Chicago");
        assert_eq!(tpl["tags"], json!(["bp", "morning"]));
        assert_eq!(tpl["pills_per_dose"], 1.5);
        assert_eq!(tpl["refill_reminder_days"], 7);
        assert_eq!(tpl["rxcui"], "314076");
        assert_eq!(tpl["is_appointment"], false);

        // Confirm WriteAction::UpsertTemplate was executed.
        let writes = backend.take_writes();
        assert!(writes.iter().flatten().any(|w| matches!(w, WriteAction::UpsertTemplate { .. })));

        // 2. Apply template in Add screen and confirm EVERY field is pre-filled.
        dispatch(app, json!({ "type": "switch_screen", "screen": "add" }));
        dispatch(app, json!({ "type": "apply_template", "template_id": tpl_id }));
        let s2 = snapshot(app);
        assert_eq!(s2["add"]["selected_template_id"], tpl_id);
        assert_eq!(s2["add"]["name"], "Lisinopril");
        assert_eq!(s2["add"]["kind"], "medication");
        assert_eq!(s2["add"]["dosage"], "10 mg");
        assert_eq!(s2["add"]["instructions"], "Take with water");
        assert_eq!(s2["add"]["schedule"]["kind"], "daily");
        assert_eq!(s2["add"]["schedule"]["times"], "8:00 AM, 8:00 PM");
        assert_eq!(s2["add"]["timezone_policy"], "fixed_zone");
        assert_eq!(s2["add"]["timezone_zone_id"], "America/Chicago");
        assert_eq!(s2["add"]["tags"], json!(["bp", "morning"]));
        assert_eq!(s2["add"]["tags_text"], "bp, morning");
        assert_eq!(s2["add"]["pills_per_dose"], "1.5");
        assert_eq!(s2["add"]["refill_reminder_days"], "7");
        assert_eq!(s2["add"]["rxcui"], "314076");
        assert_eq!(s2["add"]["can_save"], true);

        // 3. Save a new Reminder from the pre-filled form and verify all fields persisted.
        dispatch(app, json!({ "type": "set_add_field", "field": "name", "value": "Lisinopril Copy" }));
        dispatch(app, json!({ "type": "save_add" }));
        let stored =
            taskrx_desktop_service::data::Data::from_store(&backend.inner.store, "user_scene")
                .unwrap();
        let created = stored
            .reminders
            .iter()
            .find(|r| r.name == "Lisinopril Copy")
            .expect("created reminder from template");
        assert_eq!(created.kind, ReminderKind::Medication);
        assert_eq!(created.dosage.as_deref(), Some("10 mg"));
        assert_eq!(created.instructions.as_deref(), Some("Take with water"));
        assert_eq!(created.tags, vec!["bp", "morning"]);
        assert_eq!(created.pills_per_dose, Some(1.5));
        assert_eq!(created.refill_reminder_days, Some(7));
        assert_eq!(stored.reminder_rxcui(&created.id), Some("314076"));
        assert_eq!(
            created.timezone_policy,
            TimezonePolicy::FixedZone {
                zone_id: "America/Chicago".into()
            }
        );

        // 4. Create & update template from Add form, then delete it.
        dispatch(app, json!({ "type": "switch_screen", "screen": "add" }));
        dispatch(app, json!({ "type": "set_add_appointment", "enabled": true }));
        dispatch(app, json!({ "type": "set_add_field", "field": "name", "value": "Lab Blood Draw" }));
        dispatch(app, json!({ "type": "set_add_field", "field": "instructions", "value": "Fasting 12h" }));
        dispatch(app, json!({ "type": "save_add_as_template" }));
        let s3 = snapshot(app);
        assert_eq!(s3["templates"]["count"], 2);
        let lab_tpl_id = s3["add"]["selected_template_id"].as_str().unwrap().to_string();

        // Update existing template in place.
        dispatch(app, json!({ "type": "set_add_field", "field": "name", "value": "Lab Blood Draw (Quest)" }));
        dispatch(
            app,
            json!({ "type": "save_add_as_template", "template_id": lab_tpl_id }),
        );
        let s4 = snapshot(app);
        assert_eq!(s4["templates"]["count"], 2);
        assert!(
            s4["templates"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["id"] == lab_tpl_id
                    && t["name"] == "Lab Blood Draw (Quest)"
                    && t["is_appointment"] == true)
        );

        // Delete template removes it and clears selected_template_id.
        dispatch(app, json!({ "type": "delete_template", "template_id": lab_tpl_id }));
        let s5 = snapshot(app);
        assert_eq!(s5["templates"]["count"], 1);
        assert!(s5["add"]["selected_template_id"].is_null());
        let del_writes = backend.take_writes();
        assert!(
            del_writes
                .iter()
                .flatten()
                .any(|w| matches!(w, WriteAction::DeleteTemplate { .. }))
        );

        taskrx_app_free(app);
    }
}

#[test]
fn appointments_filter_and_quick_preset_follow_adr_0001() {
    unsafe {
        let app = taskrx_app_new();
        assert!(load_scene(app, "day"));
        let now = snapshot(app)["now_ms"].as_i64().unwrap();

        let snap = LegacySnapshot {
            reminders: vec![
                LegacyReminder {
                    id: "m_tagged".into(),
                    user_id: "user_scene".into(),
                    profile_id: default_profile_id(),
                    kind: ReminderKind::Medication,
                    name: "Infusion Med".into(),
                    rxcui: None,
                    dosage: Some("100mg".into()),
                    instructions: None,
                    schedule: ScheduleTimes::Once { at: now + 3_600_000 },
                    timezone_policy: TimezonePolicy::default(),
                    priority: Priority::Normal,
                    // Even if tagged "appointment", a Medication is NEVER an appointment (ADR 0001).
                    tags: vec!["appointment".into()],
                    pills_remaining: None,
                    pills_per_dose: None,
                    refill_reminder_days: None,
                    caregiver_ids: Vec::new(),
                    active: true,
                    created_at: now - 10_000,
                    updated_at: now - 10_000,
                    pauses: Vec::new(),
                    overrides: Vec::new(),
                    notice_rules: Vec::new(),
                },
                LegacyReminder {
                    id: "t_regular".into(),
                    user_id: "user_scene".into(),
                    profile_id: default_profile_id(),
                    kind: ReminderKind::Task,
                    name: "Pay water bill".into(),
                    rxcui: None,
                    dosage: None,
                    instructions: None,
                    schedule: ScheduleTimes::Daily {
                        times: vec!["09:00".into()],
                    },
                    timezone_policy: TimezonePolicy::default(),
                    priority: Priority::Normal,
                    tags: vec!["errands".into()],
                    pills_remaining: None,
                    pills_per_dose: None,
                    refill_reminder_days: None,
                    caregiver_ids: Vec::new(),
                    active: true,
                    created_at: now - 10_000,
                    updated_at: now - 10_000,
                    pauses: Vec::new(),
                    overrides: Vec::new(),
                    notice_rules: Vec::new(),
                },
                LegacyReminder {
                    id: "t_appt".into(),
                    user_id: "user_scene".into(),
                    profile_id: default_profile_id(),
                    kind: ReminderKind::Task,
                    name: "Cardiologist follow-up".into(),
                    rxcui: None,
                    dosage: None,
                    instructions: Some("Bring blood pressure log".into()),
                    schedule: ScheduleTimes::Once { at: now + 7_200_000 },
                    timezone_policy: TimezonePolicy::default(),
                    priority: Priority::Normal,
                    tags: vec!["Appointment".into()],
                    pills_remaining: None,
                    pills_per_dose: None,
                    refill_reminder_days: None,
                    caregiver_ids: Vec::new(),
                    active: true,
                    created_at: now - 10_000,
                    updated_at: now - 10_000,
                    pauses: Vec::new(),
                    overrides: Vec::new(),
                    notice_rules: Vec::new(),
                },
            ],
            ..LegacySnapshot::default()
        };
        let backend = attach_recording(app, snap, now);

        // 1. Medications tab refuses Appointments filter and reports is_appointment=false on m_tagged.
        dispatch(app, json!({ "type": "switch_screen", "screen": "reminders" }));
        dispatch(app, json!({ "type": "set_reminders_filter", "filter": "appointments" }));
        let med_snap = snapshot(app);
        assert_eq!(med_snap["reminders"]["tab"], "medication");
        assert_eq!(med_snap["reminders"]["filter"], "all");
        assert_eq!(med_snap["reminders"]["items"][0]["is_appointment"], false);

        // 2. Tasks tab -> Appointments filter shows only Task reminders tagged "appointment".
        dispatch(app, json!({ "type": "switch_reminders_tab", "tab": "task" }));
        dispatch(app, json!({ "type": "set_reminders_filter", "filter": "appointments" }));
        let appt_snap = snapshot(app);
        assert_eq!(appt_snap["reminders"]["filter"], "appointments");
        let items = appt_snap["reminders"]["items"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["id"], "t_appt");
        assert_eq!(items[0]["is_appointment"], true);

        // 3. Add view quick Appointment preset creates a Task tagged "appointment" (never a 3rd Kind).
        dispatch(app, json!({ "type": "switch_screen", "screen": "add" }));
        dispatch(app, json!({ "type": "set_add_appointment", "enabled": true }));
        let add_snap = snapshot(app);
        assert_eq!(add_snap["add"]["kind"], "task");
        assert_eq!(add_snap["add"]["is_appointment"], true);
        assert_eq!(add_snap["add"]["tags"], json!(["appointment"]));
        assert_eq!(add_snap["add"]["schedule"]["kind"], "once");

        dispatch(app, json!({ "type": "set_add_field", "field": "name", "value": "Dental cleaning" }));
        dispatch(app, json!({ "type": "save_add" }));

        let stored =
            taskrx_desktop_service::data::Data::from_store(&backend.inner.store, "user_scene")
                .unwrap();
        let created = stored
            .reminders
            .iter()
            .find(|r| r.name == "Dental cleaning")
            .expect("created appointment task");
        assert_eq!(created.kind, ReminderKind::Task);
        assert!(taskrx_core::domain::is_appointment(created));

        // Now Appointments filter lists both appointments.
        dispatch(app, json!({ "type": "switch_screen", "screen": "reminders" }));
        let after = snapshot(app);
        assert_eq!(after["reminders"]["items"].as_array().unwrap().len(), 2);

        taskrx_app_free(app);
    }
}

//! C-ABI bridge for TaskRx Desktop (Qt6/QML frontend over `taskrx-desktop-service`).

pub mod actions;
pub mod host;
pub mod scenes;
pub mod snapshot;
pub mod state;
pub mod words;

use std::ffi::{CStr, CString, c_char, c_void};
use std::os::unix::net::UnixListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use host::{Host, claim_single_instance};
use snapshot::Snapshot;
use state::{Phase, UiState};

pub type TaskRxNotifyFn = Option<unsafe extern "C" fn(user_data: *mut c_void)>;

struct NotifyHook {
    cb: unsafe extern "C" fn(*mut c_void),
    user_data: *mut c_void,
}

// SAFETY: `user_data` is an opaque caller pointer (e.g. a Qt Bridge object) guaranteed by the
// C-ABI caller to remain valid until cleared via `taskrx_app_set_notify(..., NULL, NULL)` or
// `taskrx_app_free(...)`. Calls are serialized behind `notify_lock`.
unsafe impl Send for NotifyHook {}
unsafe impl Sync for NotifyHook {}

pub struct AppInner {
    pub state: Mutex<UiState>,
    notify_hook: Mutex<Option<NotifyHook>>,
    live_started: AtomicBool,
    single_instance: Mutex<Option<UnixListener>>,
}

impl AppInner {
    fn new() -> Arc<Self> {
        Arc::new(AppInner {
            state: Mutex::new(UiState::new()),
            notify_hook: Mutex::new(None),
            live_started: AtomicBool::new(false),
            single_instance: Mutex::new(None),
        })
    }

    /// Mutates state under the state lock, drops the lock, then invokes the notify callback.
    pub fn update(&self, f: impl FnOnce(&mut UiState)) {
        {
            let mut guard = self.state.lock().expect("state lock");
            f(&mut guard);
        }
        self.notify();
    }

    pub fn notify(&self) {
        let guard = self.notify_hook.lock().expect("notify lock");
        if let Some(hook) = guard.as_ref() {
            // SAFETY: Caller-provided callback and user_data remain valid while registered;
            // `state` lock is NOT held here, so `cb` may safely query snapshot or queue to Qt.
            unsafe { (hook.cb)(hook.user_data) };
        }
    }
}

pub struct TaskRxApp {
    pub inner: Arc<AppInner>,
}

fn c_string_from_rust(s: String) -> *mut c_char {
    match CString::new(s) {
        Ok(cstr) => cstr.into_raw(),
        Err(e) => {
            // Replace unexpected interior NUL bytes safely rather than failing to allocate.
            let sanitized: Vec<u8> = e
                .into_vec()
                .into_iter()
                .map(|b| if b == 0 { b' ' } else { b })
                .collect();
            CString::new(sanitized)
                .expect("sanitized has no NUL")
                .into_raw()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn taskrx_app_new() -> *mut TaskRxApp {
    let res = std::panic::catch_unwind(|| {
        Box::into_raw(Box::new(TaskRxApp {
            inner: AppInner::new(),
        }))
    });
    res.unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// `app` must be a pointer returned by `taskrx_app_new` (or null), and must not be used again
/// after this call returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn taskrx_app_free(app: *mut TaskRxApp) {
    if app.is_null() {
        return;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // Clear notification hook first while holding `notify_hook` so no concurrent callback
        // can execute after `taskrx_app_free` returns.
        let boxed = unsafe { Box::from_raw(app) };
        *boxed.inner.notify_hook.lock().expect("notify lock") = None;
        let backend = {
            let mut st = boxed.inner.state.lock().expect("state lock");
            st.backend.take()
        };
        if let Some(b) = backend {
            b.cancel_sign_in();
            b.disconnect();
            drop(b);
        }
        boxed.inner.single_instance.lock().expect("instance lock").take();
        drop(boxed);
    }));
}

/// # Safety
/// `app` must be a valid `TaskRxApp *` or null. When `cb` is non-null, `user_data` must stay
/// valid until cleared or `taskrx_app_free` is called.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn taskrx_app_set_notify(
    app: *mut TaskRxApp,
    cb: TaskRxNotifyFn,
    user_data: *mut c_void,
) {
    if app.is_null() {
        return;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let app_ref = unsafe { &*app };
        let mut guard = app_ref.inner.notify_hook.lock().expect("notify lock");
        *guard = cb.map(|f| NotifyHook { cb: f, user_data });
    }));
}

/// # Safety
/// `app` must be a valid `TaskRxApp *` or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn taskrx_app_start_live(app: *mut TaskRxApp) {
    if app.is_null() {
        return;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let app_ref = unsafe { &*app };
        if app_ref.inner.live_started.swap(true, Ordering::SeqCst) {
            return;
        }
        let Some(listener) = claim_single_instance() else {
            eprintln!("TaskRx is already running.");
            app_ref.inner.update(|s| {
                s.already_running = true;
                s.phase = Phase::SignedOut {
                    problem: Some("TaskRx is already running.".to_string()),
                };
            });
            return;
        };
        *app_ref.inner.single_instance.lock().expect("instance lock") = Some(listener);
        let weak = Arc::downgrade(&app_ref.inner);
        std::thread::Builder::new()
            .name("taskrx-host".into())
            .spawn(move || Host::start(weak))
            .expect("host thread");
    }));
}

/// # Safety
/// `app` must be a valid `TaskRxApp *` or null. `scene_name` must be a valid NUL-terminated UTF-8 string or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn taskrx_app_load_scene(
    app: *mut TaskRxApp,
    scene_name: *const c_char,
) -> bool {
    if app.is_null() || scene_name.is_null() {
        return false;
    }
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let app_ref = unsafe { &*app };
        let Ok(name) = unsafe { CStr::from_ptr(scene_name) }.to_str() else {
            return false;
        };
        let loaded = {
            let mut guard = app_ref.inner.state.lock().expect("state lock");
            scenes::load_scene(&mut guard, name)
        };
        if loaded {
            app_ref.inner.notify();
        }
        loaded
    }));
    res.unwrap_or(false)
}

#[unsafe(no_mangle)]
pub extern "C" fn taskrx_app_list_scenes_json() -> *mut c_char {
    let res = std::panic::catch_unwind(|| {
        let json = serde_json::to_string(&scenes::SCENE_NAMES).unwrap_or_else(|_| "[]".into());
        c_string_from_rust(json)
    });
    res.unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// `app` must be a valid `TaskRxApp *` or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn taskrx_app_snapshot_json(app: *mut TaskRxApp) -> *mut c_char {
    if app.is_null() {
        return std::ptr::null_mut();
    }
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let app_ref = unsafe { &*app };
        let snap = {
            let guard = app_ref.inner.state.lock().expect("state lock");
            Snapshot::from_state(&guard)
        };
        let json = serde_json::to_string(&snap).unwrap_or_else(|_| "{}".into());
        c_string_from_rust(json)
    }));
    res.unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// `app` must be a valid `TaskRxApp *` or null. `action_json` must be a valid NUL-terminated UTF-8 string or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn taskrx_app_dispatch_json(
    app: *mut TaskRxApp,
    action_json: *const c_char,
) {
    if app.is_null() || action_json.is_null() {
        return;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let app_ref = unsafe { &*app };
        let Ok(raw) = unsafe { CStr::from_ptr(action_json) }.to_str() else {
            return;
        };
        let err = {
            let mut guard = app_ref.inner.state.lock().expect("state lock");
            match actions::dispatch_json(&mut guard, raw) {
                Ok(()) => None,
                Err(e) => {
                    guard.say(e.clone(), true);
                    Some(e)
                }
            }
        };
        if let Some(e) = err {
            eprintln!("taskrx_app_dispatch_json: {e}");
        }
        app_ref.inner.notify();
    }));
}

/// # Safety
/// `app` must be a valid `TaskRxApp *` or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn taskrx_app_tick(app: *mut TaskRxApp) {
    if app.is_null() {
        return;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let app_ref = unsafe { &*app };
        let changed = {
            let mut guard = app_ref.inner.state.lock().expect("state lock");
            guard.tick()
        };
        if changed {
            app_ref.inner.notify();
        }
    }));
}

/// # Safety
/// `ptr` must be a pointer returned by one of the `taskrx_app_*_json` functions (or null),
/// and must only be freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn taskrx_string_free(ptr: *mut c_char) {
    if ptr.is_null() {
        return;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
        drop(CString::from_raw(ptr));
    }));
}

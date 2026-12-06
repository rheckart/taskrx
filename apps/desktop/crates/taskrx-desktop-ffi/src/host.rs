//! The bridge between FFI `UiState` and `taskrx-desktop-service`: Relay auth, local encrypted
//! `EventStore`, background Relay sync, and single-instance window socket.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use taskrx_core::events::{EventStore, LegacySnapshot, MasterKey, PushAck};
use taskrx_desktop_service::auth::{Credentials, KeyringStore, RelayAuth};
use taskrx_desktop_service::config::Config;
use taskrx_desktop_service::connection::{self, Emit, InitialSnapshot, Link};
use taskrx_desktop_service::data::Data;
use taskrx_desktop_service::writes::{WriteAction, execute_writes};

use crate::AppInner;
use crate::state::{AuthState, Phase};

#[derive(Debug, Clone)]
pub struct WriteOutcome {
    pub ticket: u64,
    pub data: Data,
    pub pending_count: usize,
    pub seq: u64,
}

/// Abstracts the live host so tests and headless scenes can execute writes offline-first
/// without a network or Secret Service keyring.
pub trait Backend: Send + Sync {
    fn user_id(&self) -> Option<String>;
    fn user_email(&self) -> Option<String>;
    fn recovery_key(&self) -> Option<String>;
    fn write(&self, writes: Vec<WriteAction>, now: i64) -> Result<WriteOutcome, String>;
    fn send_code(&self, email: String);
    fn verify_code(&self, email: String, code: String, recovery_key: Option<String>);
    fn cancel_sign_in(&self);
    fn sign_out(&self);
    fn disconnect(&self);
    fn sync_now(&self);
}

pub struct Host {
    config: Config,
    auth: Arc<RelayAuth>,
    runtime: Mutex<Option<tokio::runtime::Runtime>>,
    link: Arc<Mutex<Option<Link>>>,
    auth_task: Mutex<Option<tokio::task::AbortHandle>>,
    app: Weak<AppInner>,
}

fn connect_link(
    config: &Config,
    creds: &Credentials,
    auth: &Arc<RelayAuth>,
    app: &Weak<AppInner>,
    link_slot: &Mutex<Option<Link>>,
) -> Result<InitialSnapshot, String> {
    let app_weak = app.clone();
    let emit: Emit = Arc::new(move |event| {
        if let Some(inner) = app_weak.upgrade() {
            inner.update(|s| s.on_event(event));
        }
    });
    let (link, initial) =
        connection::start(config.clone(), creds.clone(), Arc::clone(auth), emit)?;
    *link_slot.lock().expect("link lock") = Some(link);
    Ok(initial)
}

impl Host {
    /// Opens the keyring and either restores the saved Relay session + cached `EventStore`
    /// immediately (even when offline) or lands on the email-code sign-in screen.
    pub fn start(app: Weak<AppInner>) {
        let store = match KeyringStore::open() {
            Ok(store) => store,
            Err(e) => {
                if let Some(inner) = app.upgrade() {
                    inner.update(|s| {
                        s.phase = Phase::SignedOut {
                            problem: Some(format!("No keyring to keep the sign-in in ({e})")),
                        };
                    });
                }
                return;
            }
        };
        let config = Config::from_env();
        let http = reqwest::Client::new();
        let auth = Arc::new(RelayAuth::new(config.clone(), http, store));
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a tokio runtime");
        let restored = runtime.block_on(auth.restore());
        let link = Arc::new(Mutex::new(None));

        let host = Arc::new(Host {
            config: config.clone(),
            auth: Arc::clone(&auth),
            runtime: Mutex::new(Some(runtime)),
            link: Arc::clone(&link),
            auth_task: Mutex::new(None),
            app: app.clone(),
        });

        match restored {
            Ok(Some(creds)) => match connect_link(&config, &creds, &auth, &app, &link) {
                Ok(initial) => {
                    if let Some(inner) = app.upgrade() {
                        inner.update(|s| {
                            s.backend = Some(host);
                            s.phase = Phase::SignedIn;
                            s.user_email = Some(creds.email);
                            s.recovery_key = Some(creds.recovery_key);
                            s.data = Some(initial.data);
                            s.pending_count = initial.pending_count;
                            s.last_data_seq = initial.seq;
                            s.problem = None;
                        });
                    }
                }
                Err(err) => {
                    if let Some(inner) = app.upgrade() {
                        inner.update(|s| {
                            s.backend = Some(host);
                            s.phase = Phase::SignedOut {
                                problem: Some(err),
                            };
                        });
                    }
                }
            },
            Ok(None) => {
                if let Some(inner) = app.upgrade() {
                    inner.update(|s| {
                        s.backend = Some(host);
                        s.phase = Phase::SignedOut { problem: None };
                    });
                }
            }
            Err(e) => {
                if let Some(inner) = app.upgrade() {
                    inner.update(|s| {
                        s.backend = Some(host);
                        s.phase = Phase::SignedOut {
                            problem: Some(e.to_string()),
                        };
                    });
                }
            }
        }
    }
}

impl Backend for Host {
    fn user_id(&self) -> Option<String> {
        self.auth.user_id()
    }

    fn user_email(&self) -> Option<String> {
        self.auth.email()
    }

    fn recovery_key(&self) -> Option<String> {
        self.auth.recovery_key()
    }

    fn write(&self, writes: Vec<WriteAction>, now: i64) -> Result<WriteOutcome, String> {
        let guard = self.link.lock().expect("link lock");
        let link = guard.as_ref().ok_or_else(|| "Not signed in".to_string())?;
        let (ticket, outcome) = link.write_now(writes, now);
        outcome.map(|local| WriteOutcome {
            ticket,
            data: local.data,
            pending_count: local.pending_count,
            seq: local.seq,
        })
    }

    fn send_code(&self, email: String) {
        self.cancel_sign_in();
        let auth = Arc::clone(&self.auth);
        let app = self.app.clone();
        let rt_guard = self.runtime.lock().expect("runtime lock");
        let Some(rt) = rt_guard.as_ref() else {
            return;
        };
        let task = rt.spawn(async move {
            let result = auth.start_code(&email).await;
            if let Some(inner) = app.upgrade() {
                inner.update(|s| match result {
                    Ok(_) => {
                        s.auth.busy = false;
                        s.auth.code_sent = true;
                        s.auth.problem = None;
                        s.phase = Phase::SignedOut { problem: None };
                    }
                    Err(e) => {
                        s.auth.busy = false;
                        s.auth.problem = Some(e.to_string());
                        s.phase = Phase::SignedOut { problem: None };
                    }
                });
            }
        });
        *self.auth_task.lock().expect("auth task lock") = Some(task.abort_handle());
    }

    fn verify_code(&self, email: String, code: String, recovery_key: Option<String>) {
        self.cancel_sign_in();
        let config = self.config.clone();
        let auth = Arc::clone(&self.auth);
        let app = self.app.clone();
        let link = Arc::clone(&self.link);
        let rt_guard = self.runtime.lock().expect("runtime lock");
        let Some(rt) = rt_guard.as_ref() else {
            return;
        };
        let task = rt.spawn(async move {
            let result = auth
                .verify_code(&email, &code, recovery_key.as_deref())
                .await;
            match result {
                Ok(creds) => match connect_link(&config, &creds, &auth, &app, &link) {
                    Ok(initial) => {
                        if let Some(inner) = app.upgrade() {
                            inner.update(|s| {
                                s.phase = Phase::SignedIn;
                                s.auth = AuthState::default();
                                s.user_email = Some(creds.email);
                                s.recovery_key = Some(creds.recovery_key);
                                s.data = Some(initial.data);
                                s.pending_count = initial.pending_count;
                                s.last_data_seq = initial.seq;
                                s.problem = None;
                                s.sync_warning = None;
                            });
                        }
                    }
                    Err(err) => {
                        if let Some(inner) = app.upgrade() {
                            inner.update(|s| {
                                s.auth.busy = false;
                                s.auth.problem = Some(err);
                            });
                        }
                    }
                },
                Err(e) => {
                    if let Some(inner) = app.upgrade() {
                        inner.update(|s| {
                            s.auth.busy = false;
                            s.auth.problem = Some(e.to_string());
                        });
                    }
                }
            }
        });
        *self.auth_task.lock().expect("auth task lock") = Some(task.abort_handle());
    }

    fn cancel_sign_in(&self) {
        if let Some(task) = self.auth_task.lock().expect("auth task lock").take() {
            task.abort();
        }
    }

    fn sign_out(&self) {
        self.cancel_sign_in();
        self.disconnect();
        let auth = Arc::clone(&self.auth);
        let app = self.app.clone();
        let rt_guard = self.runtime.lock().expect("runtime lock");
        let Some(rt) = rt_guard.as_ref() else {
            return;
        };
        rt.spawn(async move {
            let problem = auth.sign_out().await.err().map(|e| e.to_string());
            if let Some(inner) = app.upgrade() {
                inner.update(|s| s.signed_out(problem));
            }
        });
    }

    fn disconnect(&self) {
        self.link.lock().expect("link lock").take();
    }

    fn sync_now(&self) {
        if let Some(link) = self.link.lock().expect("link lock").as_ref() {
            link.sync_now();
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.cancel_sign_in();
        self.disconnect();
        if let Some(rt) = self.runtime.lock().expect("runtime lock").take() {
            // Avoid panicking if the last Arc<Host> drops on a tokio worker thread.
            rt.shutdown_background();
        }
    }
}

/// In-memory encrypted `EventStore` backend used by deterministic headless scenes and offline UI
/// tests without needing network or Secret Service.
pub struct SceneBackend {
    pub store: Arc<EventStore>,
    pub user_id: String,
    pub email: String,
    pub recovery_key: String,
    next_ticket: AtomicU64,
    next_seq: Mutex<u64>,
}

impl SceneBackend {
    pub fn from_snapshot(
        user_id: impl Into<String>,
        email: impl Into<String>,
        recovery_key: impl Into<String>,
        snapshot: &LegacySnapshot,
        now_ms: i64,
    ) -> Result<(Arc<Self>, WriteOutcome), String> {
        let user_id = user_id.into();
        let email = email.into();
        let recovery_key = recovery_key.into();
        let master_key = MasterKey::from_recovery_key(&recovery_key)
            .map_err(|e| format!("invalid scene key: {e}"))?;
        let store = EventStore::open_in_memory(master_key, "desktop-scene")
            .map_err(|e| format!("open_in_memory: {e}"))?;
        store
            .import_legacy_snapshot(snapshot, now_ms)
            .map_err(|e| format!("import_legacy_snapshot: {e}"))?;

        // Mark initial scene fixture events as already synced so offline scenes start with pending=0.
        let pending = store
            .pending_events()
            .map_err(|e| format!("pending_events: {e}"))?;
        let acks: Vec<PushAck> = pending
            .into_iter()
            .enumerate()
            .map(|(i, ev)| PushAck {
                event_id: ev.event_id,
                server_seq: Some((i as i64) + 1),
            })
            .collect();
        if !acks.is_empty() {
            store
                .mark_pushed(&acks)
                .map_err(|e| format!("mark_pushed: {e}"))?;
            store
                .set_last_server_seq(acks.len() as i64)
                .map_err(|e| format!("set_last_server_seq: {e}"))?;
        }

        let data = Data::from_store(&store, &user_id)?;
        let pending_count = store
            .pending_count()
            .map_err(|e| format!("pending_count: {e}"))?;
        let backend = Arc::new(Self {
            store: Arc::new(store),
            user_id,
            email,
            recovery_key,
            next_ticket: AtomicU64::new(1),
            next_seq: Mutex::new(1),
        });
        let initial = WriteOutcome {
            ticket: 0,
            data,
            pending_count,
            seq: 1,
        };
        Ok((backend, initial))
    }
}

impl Backend for SceneBackend {
    fn user_id(&self) -> Option<String> {
        Some(self.user_id.clone())
    }

    fn user_email(&self) -> Option<String> {
        Some(self.email.clone())
    }

    fn recovery_key(&self) -> Option<String> {
        Some(self.recovery_key.clone())
    }

    fn write(&self, writes: Vec<WriteAction>, now: i64) -> Result<WriteOutcome, String> {
        let ticket = self.next_ticket.fetch_add(1, Ordering::Relaxed);
        execute_writes(&self.store, &writes, now)?;
        let mut seq_guard = self.next_seq.lock().expect("seq lock");
        let data = Data::from_store(&self.store, &self.user_id)?;
        let pending_count = self
            .store
            .pending_count()
            .map_err(|e| format!("pending_count: {e}"))?;
        *seq_guard += 1;
        Ok(WriteOutcome {
            ticket,
            data,
            pending_count,
            seq: *seq_guard,
        })
    }

    fn send_code(&self, _email: String) {}
    fn verify_code(&self, _email: String, _code: String, _recovery_key: Option<String>) {}
    fn cancel_sign_in(&self) {}
    fn sign_out(&self) {}
    fn disconnect(&self) {}
    fn sync_now(&self) {}
}

/// One running Companion window per desktop session, claimed via an abstract Unix socket so
/// nothing extra is written to disk.
pub fn claim_single_instance() -> Option<std::os::unix::net::UnixListener> {
    use std::os::linux::net::SocketAddrExt;
    let addr = std::os::unix::net::SocketAddr::from_abstract_name(b"taskrx-desktop").ok()?;
    std::os::unix::net::UnixListener::bind_addr(&addr).ok()
}

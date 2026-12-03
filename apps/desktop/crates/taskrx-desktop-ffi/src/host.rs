//! The bridge between the FFI state and the service: the session, the connection and a
//! tokio runtime for Clerk sign-in.

use std::sync::{Arc, Mutex, Weak};

use taskrx_desktop_core::sync::push::PushCall;
use taskrx_desktop_service::auth::loopback::{self, SIGN_IN_WAIT};
use taskrx_desktop_service::auth::{KeyringStore, Session};
use taskrx_desktop_service::config::Config;
use taskrx_desktop_service::connection::{self, Emit, Link};

use crate::AppInner;
use crate::state::Phase;

/// Abstracts the live host so tests can drive round-trips without a network or keyring.
pub trait Backend: Send + Sync {
    fn user_id(&self) -> Option<String>;
    fn write(&self, call: PushCall) -> Option<u64>;
    fn cancel_sign_in(&self);
    fn sign_in(&self);
    fn sign_out(&self);
    fn disconnect(&self);
}

pub struct Host {
    config: Config,
    http: reqwest::Client,
    session: Arc<Session>,
    runtime: Mutex<Option<tokio::runtime::Runtime>>,
    link: Arc<Mutex<Option<Link>>>,
    signing_in: Mutex<Option<tokio::task::AbortHandle>>,
    app: Weak<AppInner>,
}

fn connect_link(
    config: &Config,
    session: &Arc<Session>,
    app: &Weak<AppInner>,
    link_slot: &Mutex<Option<Link>>,
) {
    let app = app.clone();
    let emit: Emit = Arc::new(move |event| {
        if let Some(inner) = app.upgrade() {
            inner.update(|s| s.on_event(event));
        }
    });
    let link = connection::start(config.clone(), Arc::clone(session), emit);
    *link_slot.lock().expect("link lock") = Some(link);
}

impl Host {
    /// Opens the keyring and says where the person stands: signed in from a saved session, or
    /// at the sign-in screen.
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
        let session = Arc::new(Session::new(config.clone(), http.clone(), store));
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("a tokio runtime");
        let saved = runtime.block_on(session.has_saved());
        let host = Arc::new(Host {
            config,
            http,
            session,
            runtime: Mutex::new(Some(runtime)),
            link: Arc::new(Mutex::new(None)),
            signing_in: Mutex::new(None),
            app: app.clone(),
        });
        let phase = match saved {
            Ok(true) => {
                host.connect();
                Phase::SignedIn
            }
            Ok(false) => Phase::SignedOut { problem: None },
            Err(e) => Phase::SignedOut {
                problem: Some(e.to_string()),
            },
        };
        if let Some(inner) = app.upgrade() {
            inner.update(|s| {
                s.backend = Some(host);
                s.phase = phase;
            });
        }
    }

    pub fn connect(&self) {
        connect_link(&self.config, &self.session, &self.app, &self.link);
    }
}

impl Backend for Host {
    fn user_id(&self) -> Option<String> {
        self.session.user_id()
    }

    fn write(&self, call: PushCall) -> Option<u64> {
        self.link
            .lock()
            .expect("link lock")
            .as_ref()
            .map(|l| l.write(call))
    }

    fn cancel_sign_in(&self) {
        if let Some(task) = self.signing_in.lock().expect("sign-in lock").take() {
            task.abort();
        }
    }

    fn sign_in(&self) {
        self.cancel_sign_in();
        let config = self.config.clone();
        let http = self.http.clone();
        let session = Arc::clone(&self.session);
        let app = self.app.clone();
        let link = Arc::clone(&self.link);
        let rt_guard = self.runtime.lock().expect("runtime lock");
        let Some(rt) = rt_guard.as_ref() else {
            return;
        };
        let task = rt.spawn(async move {
            let result =
                loopback::sign_in(&session, &config, &http, loopback::xdg_open, SIGN_IN_WAIT).await;
            if result.is_ok() {
                connect_link(&config, &session, &app, &link);
            }
            if let Some(inner) = app.upgrade() {
                inner.update(|s| match result {
                    Ok(()) => s.phase = Phase::SignedIn,
                    Err(e) => {
                        s.phase = Phase::SignedOut {
                            problem: Some(e.to_string()),
                        }
                    }
                });
            }
        });
        *self.signing_in.lock().expect("sign-in lock") = Some(task.abort_handle());
    }

    fn sign_out(&self) {
        self.disconnect();
        let session = Arc::clone(&self.session);
        let app = self.app.clone();
        let rt_guard = self.runtime.lock().expect("runtime lock");
        let Some(rt) = rt_guard.as_ref() else {
            return;
        };
        rt.spawn(async move {
            let problem = session.sign_out().await.err().map(|e| e.to_string());
            if let Some(inner) = app.upgrade() {
                inner.update(|s| s.signed_out(problem));
            }
        });
    }

    fn disconnect(&self) {
        self.link.lock().expect("link lock").take();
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

/// One running Companion: two would each refresh the sign-in and spend the other's token. The
/// claim is an abstract socket, so nothing is written to disk.
pub fn claim_single_instance() -> Option<std::os::unix::net::UnixListener> {
    use std::os::linux::net::SocketAddrExt;
    let addr = std::os::unix::net::SocketAddr::from_abstract_name(b"taskrx-desktop").ok()?;
    std::os::unix::net::UnixListener::bind_addr(&addr).ok()
}

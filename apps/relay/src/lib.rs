//! Self-hosted Rust/SQLite E2EE event relay, Fastmail JMAP mailbox poller,
//! and one-time Convex -> Relay migrator.

pub mod api;
pub mod auth;
pub mod db;
pub mod mailbox;
pub mod migrate;
pub mod rxnorm;

use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;
use taskrx_core::events::WireEvent;
use tokio::sync::broadcast;

use crate::db::RelayDb;

pub const DEFAULT_LISTEN_ADDR: &str = "0.0.0.0:8080";
pub const DEFAULT_DB_PATH: &str = "./data/relay.db";
pub const DEFAULT_JMAP_SESSION_URL: &str = "https://api.fastmail.com/jmap/session";
pub const DEFAULT_RXNORM_BASE_URL: &str = "https://rxnav.nlm.nih.gov/REST";
pub const DEFAULT_DAILYMED_BASE_URL: &str = "https://dailymed.nlm.nih.gov/dailymed/services/v2";
pub const DEFAULT_MAILBOX_POLL_INTERVAL: Duration = Duration::from_secs(300);
pub const DEFAULT_SSE_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(25);
pub const CHALLENGE_TTL_MS: i64 = 10 * 60 * 1000;
pub const CHALLENGE_MAX_ATTEMPTS: i64 = 5;

/// Shared error type across the relay server, mailbox poller, and migrator.
#[derive(Debug)]
pub enum RelayError {
    BadRequest(String),
    Unauthorized(String),
    Forbidden(String),
    NotFound(String),
    TooManyRequests(String),
    BadGateway(String),
    Sqlite(String),
    Crypto(String),
    Http(String),
    Io(String),
    Internal(String),
}

impl fmt::Display for RelayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadRequest(msg)
            | Self::Unauthorized(msg)
            | Self::Forbidden(msg)
            | Self::NotFound(msg)
            | Self::TooManyRequests(msg)
            | Self::BadGateway(msg)
            | Self::Sqlite(msg)
            | Self::Crypto(msg)
            | Self::Http(msg)
            | Self::Io(msg)
            | Self::Internal(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for RelayError {}

impl From<rusqlite::Error> for RelayError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Sqlite(err.to_string())
    }
}

impl From<serde_json::Error> for RelayError {
    fn from(err: serde_json::Error) -> Self {
        Self::BadRequest(format!("Invalid JSON: {err}"))
    }
}

impl From<taskrx_core::events::EventError> for RelayError {
    fn from(err: taskrx_core::events::EventError) -> Self {
        match err {
            taskrx_core::events::EventError::InvalidArgument(msg)
            | taskrx_core::events::EventError::InvalidRecoveryKey(msg) => Self::BadRequest(msg),
            taskrx_core::events::EventError::Crypto(msg) => Self::Crypto(msg),
            taskrx_core::events::EventError::Sqlite(msg) => Self::Sqlite(msg),
            taskrx_core::events::EventError::Json(msg) => Self::BadRequest(msg),
            taskrx_core::events::EventError::NotFound(msg)
            | taskrx_core::events::EventError::InvalidState(msg) => Self::Internal(msg),
        }
    }
}

impl From<std::io::Error> for RelayError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

impl IntoResponse for RelayError {
    fn into_response(self) -> Response {
        let (status, client_msg) = match &self {
            Self::BadRequest(msg) => (StatusCode::BAD_REQUEST, msg.clone()),
            Self::Unauthorized(msg) => (StatusCode::UNAUTHORIZED, msg.clone()),
            Self::Forbidden(msg) => (StatusCode::FORBIDDEN, msg.clone()),
            Self::NotFound(msg) => (StatusCode::NOT_FOUND, msg.clone()),
            Self::TooManyRequests(msg) => (StatusCode::TOO_MANY_REQUESTS, msg.clone()),
            Self::BadGateway(msg) | Self::Http(msg) => (StatusCode::BAD_GATEWAY, msg.clone()),
            Self::Sqlite(_) | Self::Crypto(_) | Self::Io(_) | Self::Internal(_) => {
                eprintln!("[taskrx-relay] internal error: {self}");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Internal server error".to_string(),
                )
            }
        };
        (status, Json(json!({ "error": client_msg }))).into_response()
    }
}

/// Runtime configuration loaded from environment variables (or constructed in tests).
#[derive(Debug, Clone)]
pub struct RelayConfig {
    pub listen_addr: String,
    pub db_path: PathBuf,
    pub allowed_emails: Vec<String>,
    pub dev_echo_code: bool,
    pub auth_jmap_token: Option<String>,
    pub auth_from_email: Option<String>,
    pub mailbox_jmap_token: Option<String>,
    pub jmap_session_url: String,
    pub rxnorm_base_url: String,
    pub dailymed_base_url: String,
    pub mailbox_poll_interval: Duration,
    pub sse_keepalive_interval: Duration,
}

impl Default for RelayConfig {
    fn default() -> Self {
        Self {
            listen_addr: DEFAULT_LISTEN_ADDR.to_string(),
            db_path: PathBuf::from(DEFAULT_DB_PATH),
            allowed_emails: Vec::new(),
            dev_echo_code: false,
            auth_jmap_token: None,
            auth_from_email: None,
            mailbox_jmap_token: None,
            jmap_session_url: DEFAULT_JMAP_SESSION_URL.to_string(),
            rxnorm_base_url: DEFAULT_RXNORM_BASE_URL.to_string(),
            dailymed_base_url: DEFAULT_DAILYMED_BASE_URL.to_string(),
            mailbox_poll_interval: DEFAULT_MAILBOX_POLL_INTERVAL,
            sse_keepalive_interval: DEFAULT_SSE_KEEPALIVE_INTERVAL,
        }
    }
}

impl RelayConfig {
    /// Loads configuration from process environment variables.
    pub fn from_env() -> Self {
        let listen_addr = env_non_empty("RELAY_LISTEN_ADDR").unwrap_or_else(|| {
            if let Some(port) = env_non_empty("PORT") {
                format!("0.0.0.0:{port}")
            } else {
                DEFAULT_LISTEN_ADDR.to_string()
            }
        });
        let db_path = env_non_empty("RELAY_DB_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(DEFAULT_DB_PATH));
        let allowed_emails = env_non_empty("RELAY_ALLOWED_EMAILS")
            .map(|raw| {
                raw.split(',')
                    .map(|item| item.trim().to_lowercase())
                    .filter(|item| !item.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let dev_echo_code = env_non_empty("RELAY_DEV_ECHO_CODE").is_some_and(|v| v == "1");
        let mailbox_jmap_token = env_non_empty("JMAP_TOKEN");
        let auth_jmap_token = env_non_empty("AUTH_JMAP_TOKEN").or_else(|| mailbox_jmap_token.clone());
        let auth_from_email = env_non_empty("AUTH_FROM_EMAIL");
        let jmap_session_url =
            env_non_empty("JMAP_SESSION_URL").unwrap_or_else(|| DEFAULT_JMAP_SESSION_URL.to_string());
        let rxnorm_base_url =
            env_non_empty("RXNORM_BASE_URL").unwrap_or_else(|| DEFAULT_RXNORM_BASE_URL.to_string());
        let dailymed_base_url = env_non_empty("DAILYMED_BASE_URL")
            .unwrap_or_else(|| DEFAULT_DAILYMED_BASE_URL.to_string());

        Self {
            listen_addr,
            db_path,
            allowed_emails,
            dev_echo_code,
            auth_jmap_token,
            auth_from_email,
            mailbox_jmap_token,
            jmap_session_url,
            rxnorm_base_url,
            dailymed_base_url,
            mailbox_poll_interval: DEFAULT_MAILBOX_POLL_INTERVAL,
            sse_keepalive_interval: DEFAULT_SSE_KEEPALIVE_INTERVAL,
        }
    }
}

fn env_non_empty(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Per-user broadcast hub backing live `/v1/stream` SSE subscribers.
#[derive(Debug, Default)]
pub struct EventHub {
    channels: Mutex<HashMap<String, broadcast::Sender<WireEvent>>>,
}

impl EventHub {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn subscribe(&self, user_id: &str) -> broadcast::Receiver<WireEvent> {
        let mut guard = self.channels.lock().expect("EventHub mutex poisoned");
        let sender = guard
            .entry(user_id.to_string())
            .or_insert_with(|| broadcast::channel(512).0);
        sender.subscribe()
    }

    pub fn publish(&self, user_id: &str, events: &[WireEvent]) {
        if events.is_empty() {
            return;
        }
        let mut guard = self.channels.lock().expect("EventHub mutex poisoned");
        let Some(sender) = guard.get(user_id) else {
            return;
        };
        if sender.receiver_count() == 0 {
            guard.remove(user_id);
            return;
        }
        for event in events {
            let _ = sender.send(event.clone());
        }
    }
}

/// Shared application state handed to Axum handlers and background workers.
#[derive(Clone)]
pub struct AppState {
    pub db: RelayDb,
    pub hub: Arc<EventHub>,
    pub config: Arc<RelayConfig>,
    pub http: reqwest::Client,
    pub image_http: reqwest::Client,
}

impl AppState {
    pub fn new(db: RelayDb, config: RelayConfig) -> Result<Self, RelayError> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| RelayError::Http(format!("Failed to build HTTP client: {e}")))?;
        let image_http = rxnorm::build_image_http_client(&config.dailymed_base_url)?;
        Ok(Self {
            db,
            hub: Arc::new(EventHub::new()),
            config: Arc::new(config),
            http,
            image_http,
        })
    }
}

/// Current Unix epoch time in milliseconds.
pub fn now_ms() -> i64 {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(dur.as_millis()).unwrap_or(i64::MAX)
}

/// Builds the full Axum HTTP/SSE router for the relay server.
pub fn build_router(state: AppState) -> axum::Router {
    api::router(state)
}

/// Spawns the 5-minute Fastmail JMAP mailbox poller background loop.
pub fn spawn_mailbox_poller(state: AppState) -> tokio::task::JoinHandle<()> {
    use tokio_stream::StreamExt as _;
    use tokio_stream::wrappers::IntervalStream;

    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(state.config.mailbox_poll_interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut stream = IntervalStream::new(ticker);
        while stream.next().await.is_some() {
            if let Err(err) = mailbox::poll_once(&state, now_ms()).await {
                eprintln!("[taskrx-relay mailbox] poll error: {err}");
            }
        }
    })
}

//! Offline-first encrypted EventStore access and Relay HTTP/SSE sync.
//!
//! Opens `Arc<EventStore>` immediately on sign-in load so cached offline data renders BEFORE any
//! network request completes. Local writes append immediately to SQLite WAL (`<1ms`), update the
//! UI synchronously/immediately, and wake the background Tokio worker to push (`POST /v1/events`),
//! delta-pull (`GET /v1/events`), sync mailbox config (`PUT /v1/mailbox/config`), and stay live
//! via SSE (`GET /v1/stream`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use taskrx_core::events::{EventError, EventStore, MasterKey, PushAck, WireEvent};
use tokio::sync::mpsc;

use crate::auth::{Credentials, RelayAuth};
use crate::config::Config;
use crate::data::Data;
use crate::writes::{WriteAction, execute_writes};

const PULL_LIMIT: usize = 500;
const PUSH_BATCH_SIZE: usize = 200;
const RPC_TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Relay sends `: keepalive` every 25s; reconnect if silent for 65s.
const SSE_IDLE_TIMEOUT: Duration = Duration::from_secs(65);
const BACKOFF_MIN: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(30);

#[derive(Debug, Clone)]
pub enum Event {
    /// Live SSE delta stream connected (`true`) or offline/reconnecting (`false`).
    Connected(bool),
    /// Latest projected data from `EventStore`, with unpushed event count and monotonic `seq`.
    Data {
        data: Data,
        pending_count: usize,
        seq: u64,
    },
    /// Non-fatal sync/decryption warning (e.g., remote events rejected due to Recovery Key mismatch).
    SyncWarning(Option<String>),
    /// Bearer token was rejected (`401 Unauthorized`); credentials cleared.
    SignedOut,
    /// Local write finished (`ticket` returned by [`Link::write`]).
    Wrote {
        ticket: u64,
        result: Result<(), String>,
    },
}

pub type Emit = Arc<dyn Fn(Event) + Send + Sync>;

#[derive(Debug, Clone)]
pub struct InitialSnapshot {
    pub data: Data,
    pub pending_count: usize,
    pub seq: u64,
}

#[derive(Debug, Clone)]
pub struct LocalWrite {
    pub data: Data,
    pub pending_count: usize,
    pub seq: u64,
}

struct SnapshotTracker {
    store: Arc<EventStore>,
    user_id: String,
    next_seq: Mutex<u64>,
}

impl SnapshotTracker {
    fn new(store: Arc<EventStore>, user_id: String) -> Self {
        Self {
            store,
            user_id,
            next_seq: Mutex::new(0),
        }
    }

    fn capture(&self) -> Result<(Data, usize, u64), String> {
        let mut seq_guard = self.next_seq.lock().expect("snapshot seq lock");
        let data = Data::from_store(&self.store, &self.user_id)?;
        let pending_count = self
            .store
            .pending_count()
            .map_err(|e| format!("pending_count: {e}"))?;
        *seq_guard += 1;
        Ok((data, pending_count, *seq_guard))
    }
}

enum Command {
    PushNeeded,
    SyncNow,
    Emit(Box<Event>),
    Stop,
}

/// Handle to the active `EventStore` and background Relay sync task. Dropping it stops sync.
pub struct Link {
    tracker: Arc<SnapshotTracker>,
    commands: mpsc::UnboundedSender<Command>,
    next_ticket: AtomicU64,
}

impl Link {
    pub fn store(&self) -> &Arc<EventStore> {
        &self.tracker.store
    }

    /// Executes `writes` locally right away, refreshes projected `Data` + `pending_count`,
    /// signals the background push worker, and returns the updated snapshot synchronously.
    pub fn write_now(&self, writes: Vec<WriteAction>, now: i64) -> (u64, Result<LocalWrite, String>) {
        let ticket = self.next_ticket.fetch_add(1, Ordering::Relaxed);
        let outcome = execute_writes(&self.tracker.store, &writes, now).and_then(|()| {
            let (data, pending_count, seq) = self.tracker.capture()?;
            Ok(LocalWrite {
                data,
                pending_count,
                seq,
            })
        });
        if outcome.is_ok() {
            let _ = self.commands.send(Command::PushNeeded);
        }
        (ticket, outcome)
    }

    /// Executes `writes` locally right away, emits updated `Data` + `Wrote` asynchronously to
    /// `emit`, and signals the background push worker.
    pub fn write(&self, writes: Vec<WriteAction>, now: i64) -> u64 {
        let (ticket, outcome) = self.write_now(writes, now);
        match outcome {
            Ok(local) => {
                let _ = self.commands.send(Command::Emit(Box::new(Event::Data {
                    data: local.data,
                    pending_count: local.pending_count,
                    seq: local.seq,
                })));
                let _ = self.commands.send(Command::Emit(Box::new(Event::Wrote {
                    ticket,
                    result: Ok(()),
                })));
            }
            Err(err) => {
                let _ = self.commands.send(Command::Emit(Box::new(Event::Wrote {
                    ticket,
                    result: Err(err),
                })));
            }
        }
        ticket
    }

    pub fn sync_now(&self) {
        let _ = self.commands.send(Command::SyncNow);
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
    }
}

/// Opens the per-user encrypted SQLite WAL `EventStore`. If the primary per-user DB already
/// exists with a different Recovery Key (e.g. re-pairing with a phone's key), falls back to a
/// key-scoped DB file so the previous local DB is never wiped.
pub fn open_store(config: &Config, creds: &Credentials) -> Result<Arc<EventStore>, String> {
    let master_key = MasterKey::from_recovery_key(&creds.recovery_key)
        .map_err(|e| format!("Invalid recovery key: {e}"))?;
    let primary_path = config.events_db_path(&creds.user_id);
    match EventStore::open(&primary_path, master_key.clone(), &creds.device_id) {
        Ok(store) => Ok(Arc::new(store)),
        Err(EventError::Crypto(_)) => {
            let fallback = config.events_db_path_for_pubkey(
                &creds.user_id,
                &master_key.mailbox_pubkey_base64(),
            );
            EventStore::open(&fallback, master_key, &creds.device_id)
                .map(Arc::new)
                .map_err(|e| format!("Failed to open encrypted event store: {e}"))
        }
        Err(e) => Err(format!("Failed to open encrypted event store: {e}")),
    }
}

/// Opens the local encrypted `EventStore` synchronously, loads cached data right away, and
/// spawns the background Relay sync thread.
pub fn start(
    config: Config,
    creds: Credentials,
    auth: Arc<RelayAuth>,
    emit: Emit,
) -> Result<(Link, InitialSnapshot), String> {
    let store = open_store(&config, &creds)?;
    let tracker = Arc::new(SnapshotTracker::new(
        Arc::clone(&store),
        creds.user_id.clone(),
    ));
    let (data, pending_count, seq) = tracker.capture()?;
    let initial = InitialSnapshot {
        data,
        pending_count,
        seq,
    };

    let (commands, receiver) = mpsc::unbounded_channel();
    let worker_tracker = Arc::clone(&tracker);
    std::thread::Builder::new()
        .name("taskrx-relay".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("a tokio runtime");
            runtime.block_on(run(config, creds, auth, worker_tracker, emit, receiver));
        })
        .expect("the relay sync thread");

    Ok((
        Link {
            tracker,
            commands,
            next_ticket: AtomicU64::new(1),
        },
        initial,
    ))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PushEventsReq<'a> {
    events: &'a [WireEvent],
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PushEventsResp {
    #[serde(default)]
    acks: Vec<PushAck>,
    #[serde(default)]
    #[allow(dead_code)]
    latest_seq: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullEventsResp {
    events: Vec<WireEvent>,
    #[serde(default)]
    #[allow(dead_code)]
    latest_seq: Option<i64>,
    #[serde(default)]
    has_more: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MailboxConfigReq {
    mailbox_pubkey: String,
    watched_emails: Vec<String>,
}

enum SyncError {
    Unauthorized,
    Transient,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SseFrame {
    event: String,
    id: Option<String>,
    data: String,
}

#[derive(Default)]
struct SseParser {
    buf: Vec<u8>,
    event: String,
    id: Option<String>,
    data_lines: Vec<String>,
}

impl SseParser {
    fn push(&mut self, chunk: &[u8]) -> Vec<SseFrame> {
        self.buf.extend_from_slice(chunk);
        let mut frames = Vec::new();
        while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
            let mut line_bytes: Vec<u8> = self.buf.drain(..=pos).collect();
            if line_bytes.ends_with(b"\n") {
                line_bytes.pop();
            }
            if line_bytes.ends_with(b"\r") {
                line_bytes.pop();
            }
            let line = String::from_utf8_lossy(&line_bytes);
            if line.is_empty() {
                if !self.data_lines.is_empty() {
                    frames.push(SseFrame {
                        event: std::mem::take(&mut self.event),
                        id: self.id.take(),
                        data: self.data_lines.join("\n"),
                    });
                    self.data_lines.clear();
                } else {
                    self.event.clear();
                    self.id = None;
                }
                continue;
            }
            if line.starts_with(':') {
                continue;
            }
            let (field, value) = match line.split_once(':') {
                Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
                None => (line.as_ref(), ""),
            };
            match field {
                "event" => self.event = value.to_string(),
                "id" => self.id = Some(value.to_string()),
                "data" => self.data_lines.push(value.to_string()),
                _ => {}
            }
        }
        frames
    }
}

fn emit_snapshot(tracker: &SnapshotTracker, emit: &Emit) -> Result<(), SyncError> {
    let Ok((data, pending_count, seq)) = tracker.capture() else {
        return Err(SyncError::Transient);
    };
    emit(Event::Data {
        data,
        pending_count,
        seq,
    });
    Ok(())
}

async fn push_pending(
    http: &reqwest::Client,
    config: &Config,
    token: &str,
    tracker: &SnapshotTracker,
    emit: &Emit,
) -> Result<(), SyncError> {
    loop {
        let pending = tracker
            .store
            .pending_events()
            .map_err(|_| SyncError::Transient)?;
        if pending.is_empty() {
            return Ok(());
        }
        let batch_len = pending.len().min(PUSH_BATCH_SIZE);
        let batch = &pending[..batch_len];

        let url = format!("{}/v1/events", config.relay_url);
        let resp = http
            .post(&url)
            .bearer_auth(token)
            .json(&PushEventsReq { events: batch })
            .send()
            .await
            .map_err(|_| SyncError::Transient)?;

        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(SyncError::Unauthorized);
        }
        let text = resp.text().await.map_err(|_| SyncError::Transient)?;
        if !status.is_success() {
            return Err(SyncError::Transient);
        }

        let parsed: PushEventsResp =
            serde_json::from_str(&text).map_err(|_| SyncError::Transient)?;
        let marked = tracker
            .store
            .mark_pushed(&parsed.acks)
            .map_err(|_| SyncError::Transient)?;
        emit_snapshot(tracker, emit)?;
        if marked == 0 {
            return Ok(());
        }
    }
}

async fn pull_deltas(
    http: &reqwest::Client,
    config: &Config,
    token: &str,
    tracker: &SnapshotTracker,
    emit: &Emit,
) -> Result<(), SyncError> {
    loop {
        let after = tracker
            .store
            .last_server_seq()
            .map_err(|_| SyncError::Transient)?
            .unwrap_or(0);
        let url = format!(
            "{}/v1/events?after={after}&limit={PULL_LIMIT}",
            config.relay_url
        );
        let resp = http
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|_| SyncError::Transient)?;

        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(SyncError::Unauthorized);
        }
        let text = resp.text().await.map_err(|_| SyncError::Transient)?;
        if !status.is_success() {
            return Err(SyncError::Transient);
        }

        let parsed: PullEventsResp =
            serde_json::from_str(&text).map_err(|_| SyncError::Transient)?;
        if parsed.events.is_empty() {
            return Ok(());
        }

        let max_page_seq = parsed.events.iter().filter_map(|e| e.server_seq).max();
        let report = tracker
            .store
            .ingest_remote(&parsed.events)
            .map_err(|_| SyncError::Transient)?;

        if report.rejected > 0 {
            emit(Event::SyncWarning(Some(format!(
                "Could not decrypt {} synced event(s) — verify your Recovery Key matches your other device.",
                report.rejected
            ))));
        } else if report.accepted > 0 {
            emit(Event::SyncWarning(None));
        }

        if let Some(next_seq) = max_page_seq
            && next_seq > after
        {
            tracker
                .store
                .set_last_server_seq(next_seq)
                .map_err(|_| SyncError::Transient)?;
        }
        if report.accepted > 0 {
            emit_snapshot(tracker, emit)?;
        }

        if !parsed.has_more || max_page_seq.is_none() || max_page_seq == Some(after) {
            return Ok(());
        }
    }
}

async fn sync_mailbox_config(
    http: &reqwest::Client,
    config: &Config,
    token: &str,
    tracker: &SnapshotTracker,
    last_synced: &mut Option<(String, Vec<String>)>,
) -> Result<(), SyncError> {
    let pubkey = tracker
        .store
        .mailbox_pubkey_base64()
        .map_err(|_| SyncError::Transient)?;
    let mut watched_emails = tracker
        .store
        .watched_emails(&tracker.user_id)
        .map_err(|_| SyncError::Transient)?;
    watched_emails.sort();
    watched_emails.dedup();

    let desired = (pubkey.clone(), watched_emails.clone());
    if last_synced.as_ref() == Some(&desired) {
        return Ok(());
    }

    let url = format!("{}/v1/mailbox/config", config.relay_url);
    let resp = http
        .put(&url)
        .bearer_auth(token)
        .json(&MailboxConfigReq {
            mailbox_pubkey: pubkey,
            watched_emails,
        })
        .send()
        .await
        .map_err(|_| SyncError::Transient)?;

    let status = resp.status();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(SyncError::Unauthorized);
    }
    if !status.is_success() {
        return Err(SyncError::Transient);
    }
    *last_synced = Some(desired);
    Ok(())
}

fn handle_sse_frame(
    frame: SseFrame,
    tracker: &SnapshotTracker,
    emit: &Emit,
) -> Result<bool, String> {
    if !frame.event.is_empty() && frame.event != "delta" {
        return Ok(false);
    }
    let mut wire: WireEvent =
        serde_json::from_str(&frame.data).map_err(|e| format!("SSE WireEvent JSON: {e}"))?;
    if wire.server_seq.is_none()
        && let Some(id_str) = frame.id.as_deref()
        && let Ok(seq) = id_str.trim().parse::<i64>()
    {
        wire.server_seq = Some(seq);
    }

    let current_seq = tracker
        .store
        .last_server_seq()
        .map_err(|e| e.to_string())?
        .unwrap_or(0);
    let wire_seq = wire.server_seq;
    let report = tracker
        .store
        .ingest_remote(&[wire])
        .map_err(|e| e.to_string())?;

    if report.rejected > 0 {
        emit(Event::SyncWarning(Some(format!(
            "Could not decrypt {} synced event(s) — verify your Recovery Key matches your other device.",
            report.rejected
        ))));
    } else if report.accepted > 0 {
        emit(Event::SyncWarning(None));
    }

    if let Some(seq) = wire_seq
        && seq > current_seq
    {
        tracker
            .store
            .set_last_server_seq(seq)
            .map_err(|e| e.to_string())?;
    }
    if report.accepted > 0 {
        let (data, pending_count, seq) = tracker.capture()?;
        emit(Event::Data {
            data,
            pending_count,
            seq,
        });
        return Ok(true);
    }
    Ok(false)
}

fn drain_emit_or_stop(commands: &mut mpsc::UnboundedReceiver<Command>, emit: &Emit) -> bool {
    while let Ok(cmd) = commands.try_recv() {
        match cmd {
            Command::Emit(ev) => emit(*ev),
            Command::Stop => return true,
            Command::PushNeeded | Command::SyncNow => {}
        }
    }
    false
}

async fn sleep_backoff(
    duration: Duration,
    commands: &mut mpsc::UnboundedReceiver<Command>,
    emit: &Emit,
) -> bool {
    let sleep = tokio::time::sleep(duration);
    tokio::pin!(sleep);
    loop {
        tokio::select! {
            () = &mut sleep => return true,
            cmd = commands.recv() => match cmd {
                Some(Command::Stop) | None => return false,
                Some(Command::SyncNow) => return true,
                Some(Command::Emit(ev)) => emit(*ev),
                Some(Command::PushNeeded) => {}
            }
        }
    }
}

async fn handle_unauthorized(auth: &RelayAuth, emit: &Emit) {
    let _ = auth.clear_credentials().await;
    emit(Event::Connected(false));
    emit(Event::SignedOut);
}

async fn run(
    config: Config,
    creds: Credentials,
    auth: Arc<RelayAuth>,
    tracker: Arc<SnapshotTracker>,
    emit: Emit,
    mut commands: mpsc::UnboundedReceiver<Command>,
) {
    let rpc_http = reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(RPC_TIMEOUT)
        .build()
        .expect("rpc reqwest client");
    let sse_http = reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .build()
        .expect("sse reqwest client");

    let mut backoff = BACKOFF_MIN;
    let mut last_mailbox: Option<(String, Vec<String>)> = None;

    loop {
        if drain_emit_or_stop(&mut commands, &emit) {
            return;
        }

        let token = &creds.token;
        let sync_res = async {
            push_pending(&rpc_http, &config, token, &tracker, &emit).await?;
            pull_deltas(&rpc_http, &config, token, &tracker, &emit).await?;
            sync_mailbox_config(&rpc_http, &config, token, &tracker, &mut last_mailbox).await?;
            Ok::<(), SyncError>(())
        }
        .await;

        match sync_res {
            Ok(()) => {}
            Err(SyncError::Unauthorized) => {
                handle_unauthorized(&auth, &emit).await;
                return;
            }
            Err(SyncError::Transient) => {
                emit(Event::Connected(false));
                if !sleep_backoff(backoff, &mut commands, &emit).await {
                    return;
                }
                backoff = (backoff * 2).min(BACKOFF_MAX);
                continue;
            }
        }

        let after = tracker.store.last_server_seq().ok().flatten().unwrap_or(0);
        let stream_url = format!("{}/v1/stream?after={after}", config.relay_url);
        let stream_resp = sse_http
            .get(&stream_url)
            .bearer_auth(token)
            .header(reqwest::header::ACCEPT, "text/event-stream")
            .send()
            .await;

        let mut resp = match stream_resp {
            Ok(r) if r.status() == reqwest::StatusCode::UNAUTHORIZED => {
                handle_unauthorized(&auth, &emit).await;
                return;
            }
            Ok(r) if r.status().is_success() => r,
            Ok(_) | Err(_) => {
                emit(Event::Connected(false));
                if !sleep_backoff(backoff, &mut commands, &emit).await {
                    return;
                }
                backoff = (backoff * 2).min(BACKOFF_MAX);
                continue;
            }
        };

        emit(Event::Connected(true));
        backoff = BACKOFF_MIN;

        // Flush any write queued while connecting.
        match push_pending(&rpc_http, &config, token, &tracker, &emit).await {
            Ok(()) => {}
            Err(SyncError::Unauthorized) => {
                handle_unauthorized(&auth, &emit).await;
                return;
            }
            Err(SyncError::Transient) => {
                emit(Event::Connected(false));
                if !sleep_backoff(backoff, &mut commands, &emit).await {
                    return;
                }
                backoff = (backoff * 2).min(BACKOFF_MAX);
                continue;
            }
        }

        let mut sse = SseParser::default();
        loop {
            tokio::select! {
                chunk_res = tokio::time::timeout(SSE_IDLE_TIMEOUT, resp.chunk()) => {
                    match chunk_res {
                        Ok(Ok(Some(bytes))) => {
                            for frame in sse.push(&bytes) {
                                if let Ok(true) = handle_sse_frame(frame, &tracker, &emit)
                                    && let Err(SyncError::Unauthorized) = sync_mailbox_config(
                                        &rpc_http,
                                        &config,
                                        token,
                                        &tracker,
                                        &mut last_mailbox,
                                    ).await
                                {
                                    handle_unauthorized(&auth, &emit).await;
                                    return;
                                }
                            }
                        }
                        Ok(Ok(None)) | Ok(Err(_)) | Err(_) => {
                            emit(Event::Connected(false));
                            break;
                        }
                    }
                }
                cmd = commands.recv() => match cmd {
                    Some(Command::PushNeeded) | Some(Command::SyncNow) => {
                        let push_res = async {
                            push_pending(&rpc_http, &config, token, &tracker, &emit).await?;
                            sync_mailbox_config(&rpc_http, &config, token, &tracker, &mut last_mailbox).await?;
                            Ok::<(), SyncError>(())
                        }.await;
                        match push_res {
                            Ok(()) => {}
                            Err(SyncError::Unauthorized) => {
                                handle_unauthorized(&auth, &emit).await;
                                return;
                            }
                            Err(SyncError::Transient) => {
                                emit(Event::Connected(false));
                                break;
                            }
                        }
                    }
                    Some(Command::Emit(ev)) => emit(*ev),
                    Some(Command::Stop) | None => return,
                }
            }
        }

        if !sleep_backoff(backoff, &mut commands, &emit).await {
            return;
        }
        backoff = (backoff * 2).min(BACKOFF_MAX);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{CredentialStore, MemoryStore};
    use crate::writes::{NewReminder, reminder_create_events};
    use std::path::PathBuf;
    use taskrx_core::domain::{Priority, ReminderKind, ScheduleTimes, SourceKind};
    use taskrx_core::events::{DomainEvent, Hlc, generate_recovery_key};
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;

    #[test]
    fn sse_parser_handles_chunk_boundaries_keepalives_and_multiline_data() {
        let mut p = SseParser::default();
        assert!(p.push(b": keepalive\r\n\r\nid: 7\nevent: del").is_empty());
        let frames = p.push(b"ta\ndata: {\"a\":1}\r\ndata: {\"b\":2}\n\n");
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].event, "delta");
        assert_eq!(frames[0].id.as_deref(), Some("7"));
        assert_eq!(frames[0].data, "{\"a\":1}\n{\"b\":2}");
    }

    struct MockRelayState {
        events: Vec<WireEvent>,
        mailbox_configs: Vec<serde_json::Value>,
        sse_tx: tokio::sync::broadcast::Sender<WireEvent>,
        reject_with_401: bool,
    }

    async fn spawn_mock_relay(state: Arc<Mutex<MockRelayState>>) -> String {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let state = Arc::clone(&state);
                tokio::spawn(async move {
                    let mut reader = BufReader::new(&mut stream);
                    let mut req_line = String::new();
                    if reader.read_line(&mut req_line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let mut content_len = 0usize;
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
                            break;
                        }
                        let trimmed = line.trim_end();
                        if trimmed.is_empty() {
                            break;
                        }
                        if let Some((k, v)) = trimmed.split_once(':')
                            && k.eq_ignore_ascii_case("content-length")
                        {
                            content_len = v.trim().parse().unwrap_or(0);
                        }
                    }
                    let mut body = vec![0u8; content_len];
                    if content_len > 0 {
                        let _ = reader.read_exact(&mut body).await;
                    }
                    let body_str = String::from_utf8_lossy(&body).to_string();

                    let unauthorized = state.lock().unwrap().reject_with_401;
                    if unauthorized {
                        let reply = "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = stream.write_all(reply.as_bytes()).await;
                        return;
                    }

                    let parts: Vec<&str> = req_line.split_whitespace().collect();
                    let method = parts.first().copied().unwrap_or("");
                    let target = parts.get(1).copied().unwrap_or("");

                    if method == "POST" && target == "/v1/events" {
                        #[derive(Deserialize)]
                        struct Req {
                            events: Vec<WireEvent>,
                        }
                        let req: Req = serde_json::from_str(&body_str).unwrap();
                        let resp = {
                            let mut acks = Vec::new();
                            let mut st = state.lock().unwrap();
                            for mut ev in req.events {
                                if let Some(existing) =
                                    st.events.iter().find(|e| e.event_id == ev.event_id)
                                {
                                    acks.push(PushAck {
                                        event_id: ev.event_id,
                                        server_seq: existing.server_seq,
                                    });
                                } else {
                                    let seq = (st.events.len() as i64) + 1;
                                    ev.server_seq = Some(seq);
                                    st.events.push(ev.clone());
                                    let _ = st.sse_tx.send(ev.clone());
                                    acks.push(PushAck {
                                        event_id: ev.event_id,
                                        server_seq: Some(seq),
                                    });
                                }
                            }
                            let latest_seq = st.events.len() as i64;
                            serde_json::json!({ "acks": acks, "latestSeq": latest_seq }).to_string()
                        };
                        let reply = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp}",
                            resp.len()
                        );
                        let _ = stream.write_all(reply.as_bytes()).await;
                    } else if method == "GET" && target.starts_with("/v1/events") {
                        let after: i64 = target
                            .split("after=")
                            .nth(1)
                            .and_then(|s| s.split('&').next())
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0);
                        let resp = {
                            let st = state.lock().unwrap();
                            let evs: Vec<WireEvent> = st
                                .events
                                .iter()
                                .filter(|e| e.server_seq.unwrap_or(0) > after)
                                .cloned()
                                .collect();
                            let latest = st.events.len() as i64;
                            serde_json::json!({
                                "events": evs,
                                "latestSeq": latest,
                                "hasMore": false
                            })
                            .to_string()
                        };
                        let reply = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp}",
                            resp.len()
                        );
                        let _ = stream.write_all(reply.as_bytes()).await;
                    } else if method == "PUT" && target == "/v1/mailbox/config" {
                        let val: serde_json::Value = serde_json::from_str(&body_str).unwrap();
                        state.lock().unwrap().mailbox_configs.push(val);
                        let resp = r#"{"ok":true}"#;
                        let reply = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp}",
                            resp.len()
                        );
                        let _ = stream.write_all(reply.as_bytes()).await;
                    } else if method == "GET" && target.starts_with("/v1/stream") {
                        let after: i64 = target
                            .split("after=")
                            .nth(1)
                            .and_then(|s| s.split('&').next())
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(0);
                        let (mut rx, missed) = {
                            let st = state.lock().unwrap();
                            let rx = st.sse_tx.subscribe();
                            let missed: Vec<WireEvent> = st
                                .events
                                .iter()
                                .filter(|e| e.server_seq.unwrap_or(0) > after)
                                .cloned()
                                .collect();
                            (rx, missed)
                        };
                        let headers = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\n\r\n";
                        if stream.write_all(headers.as_bytes()).await.is_err() {
                            return;
                        }
                        for ev in missed {
                            let seq = ev.server_seq.unwrap_or(0);
                            let json = serde_json::to_string(&ev).unwrap();
                            let msg = format!("id: {seq}\nevent: delta\ndata: {json}\n\n");
                            if stream.write_all(msg.as_bytes()).await.is_err() {
                                return;
                            }
                        }
                        while let Ok(ev) = rx.recv().await {
                            let seq = ev.server_seq.unwrap_or(0);
                            let json = serde_json::to_string(&ev).unwrap();
                            let msg = format!("id: {seq}\nevent: delta\ndata: {json}\n\n");
                            if stream.write_all(msg.as_bytes()).await.is_err() {
                                break;
                            }
                        }
                    } else {
                        let reply = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = stream.write_all(reply.as_bytes()).await;
                    }
                });
            }
        });
        format!("http://{addr}")
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("taskrx-conn-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn offline_write_renders_immediately_then_syncs_and_streams_sse_deltas() {
        let dir = temp_dir("sync");
        let rk = generate_recovery_key();
        let mk = MasterKey::from_recovery_key(&rk).unwrap();
        let creds = Credentials {
            token: "trx_tok".into(),
            user_id: "usr_1".into(),
            email: "a@b.com".into(),
            device_id: "dev_desktop".into(),
            recovery_key: rk.clone(),
        };

        // Pre-populate one server event created on the phone.
        let phone_ev = DomainEvent::ReminderCreated {
            reminder_id: "r_phone".into(),
            user_id: "usr_1".into(),
            profile_id: taskrx_core::domain::default_profile_id(),
            kind: ReminderKind::Medication,
            name: "FromPhone".into(),
            rxcui: None,
            dosage: Some("5mg".into()),
            instructions: None,
            schedule: ScheduleTimes::Daily {
                times: vec!["08:00".into()],
            },
            timezone_policy: taskrx_core::domain::TimezonePolicy::default(),
            priority: Priority::Normal,
            tags: Vec::new(),
            pills_remaining: Some(30.0),
            pills_per_dose: Some(1.0),
            refill_reminder_days: None,
            caregiver_ids: Vec::new(),
            active: true,
            pauses: Vec::new(),
            overrides: Vec::new(),
            notice_rules: Vec::new(),
            created_at: 1000,
            updated_at: 1000,
        };
        let mut phone_wire = mk
            .encrypt_event(
                "ev_phone_1",
                &Hlc {
                    wall_ms: 1000,
                    counter: 0,
                    device_id: "dev_phone".into(),
                },
                &phone_ev,
            )
            .unwrap();
        phone_wire.server_seq = Some(1);

        let (sse_tx, _) = tokio::sync::broadcast::channel(16);
        let relay_state = Arc::new(Mutex::new(MockRelayState {
            events: vec![phone_wire],
            mailbox_configs: Vec::new(),
            sse_tx: sse_tx.clone(),
            reject_with_401: false,
        }));
        let url = spawn_mock_relay(Arc::clone(&relay_state)).await;

        let config = Config {
            relay_url: url,
            data_dir: dir.clone(),
        };
        let auth = Arc::new(RelayAuth::new(
            config.clone(),
            reqwest::Client::new(),
            Arc::new(MemoryStore::default()),
        ));

        let (tx, mut rx) = mpsc::unbounded_channel();
        let emit: Emit = Arc::new(move |ev| {
            let _ = tx.send(ev);
        });

        let (link, initial) = start(config, creds, auth, emit).unwrap();
        assert_eq!(initial.pending_count, 0);
        assert!(initial.data.reminders.is_empty());

        // Write locally RIGHT AWAY before waiting on network.
        let (local_id, create_events) = reminder_create_events(
            "usr_1",
            &NewReminder::task("Offline Task".into(), None, 2000),
            2000,
        )
        .unwrap();
        let (_, local_res) = link.write_now(vec![WriteAction::Events(create_events)], 2000);
        let local_write = local_res.unwrap();
        assert_eq!(local_write.pending_count, 1);
        assert!(local_write.data.reminder(&local_id).is_some());

        // Wait until SSE connected, delta pulled ("FromPhone"), and local write pushed (pending=0).
        let mut saw_connected = false;
        let mut saw_both_synced = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline {
            if let Ok(Some(ev)) =
                tokio::time::timeout(Duration::from_millis(200), rx.recv()).await
            {
                match ev {
                    Event::Connected(true) => saw_connected = true,
                    Event::Data {
                        data,
                        pending_count,
                        ..
                    } if pending_count == 0
                        && data.reminder("r_phone").is_some()
                        && data.reminder(&local_id).is_some() =>
                    {
                        saw_both_synced = true;
                    }
                    _ => {}
                }
            }
            if saw_connected && saw_both_synced {
                break;
            }
        }
        assert!(saw_connected, "expected SSE Connected(true)");
        assert!(saw_both_synced, "expected both remote and pushed reminders with pending=0");

        // Verify mailbox config was synced with expected X25519 pubkey.
        {
            let st = relay_state.lock().unwrap();
            assert!(!st.mailbox_configs.is_empty());
            assert_eq!(
                st.mailbox_configs[0]["mailboxPubkey"].as_str().unwrap(),
                mk.mailbox_pubkey_base64()
            );
        }

        // Send a live SSE delta containing a WatchedSourceUpserted -> should ingest AND update mailbox config!
        let ws_ev = DomainEvent::WatchedSourceUpserted {
            source_id: "ws_1".into(),
            user_id: "usr_1".into(),
            kind: SourceKind::Email,
            value: "pharmacy@example.com".into(),
            label: "Pharmacy".into(),
            created_at: 3000,
            updated_at: 3000,
        };
        let mut ws_wire = mk
            .encrypt_event(
                "ev_ws_1",
                &Hlc {
                    wall_ms: 3000,
                    counter: 0,
                    device_id: "dev_phone".into(),
                },
                &ws_ev,
            )
            .unwrap();
        ws_wire.server_seq = Some(3);
        {
            let mut st = relay_state.lock().unwrap();
            st.events.push(ws_wire.clone());
            let _ = st.sse_tx.send(ws_wire);
        }

        let deadline2 = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline2 {
            if relay_state.lock().unwrap().mailbox_configs.len() >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let mb_count = relay_state.lock().unwrap().mailbox_configs.len();
        assert!(mb_count >= 2, "expected mailbox config update on watched email change");
        assert_eq!(
            relay_state.lock().unwrap().mailbox_configs.last().unwrap()["watchedEmails"],
            serde_json::json!(["pharmacy@example.com"])
        );

        drop(link);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn unauthorized_response_clears_credentials_and_preserves_local_db() {
        let dir = temp_dir("401");
        let rk = generate_recovery_key();
        let creds = Credentials {
            token: "trx_revoked".into(),
            user_id: "usr_401".into(),
            email: "a@b.com".into(),
            device_id: "dev_401".into(),
            recovery_key: rk,
        };
        let (sse_tx, _) = tokio::sync::broadcast::channel(4);
        let relay_state = Arc::new(Mutex::new(MockRelayState {
            events: Vec::new(),
            mailbox_configs: Vec::new(),
            sse_tx,
            reject_with_401: true,
        }));
        let url = spawn_mock_relay(relay_state).await;

        let store = Arc::new(MemoryStore::default());
        store.save(&creds).unwrap();
        let config = Config {
            relay_url: url,
            data_dir: dir.clone(),
        };
        let auth = Arc::new(RelayAuth::new(
            config.clone(),
            reqwest::Client::new(),
            store.clone(),
        ));
        let (tx, mut rx) = mpsc::unbounded_channel();
        let emit: Emit = Arc::new(move |ev| {
            let _ = tx.send(ev);
        });

        let (link, _) = start(config.clone(), creds, auth, emit).unwrap();
        let mut saw_signed_out = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline {
            if let Ok(Some(Event::SignedOut)) =
                tokio::time::timeout(Duration::from_millis(200), rx.recv()).await
            {
                saw_signed_out = true;
                break;
            }
        }
        assert!(saw_signed_out);
        assert_eq!(store.load().unwrap(), None);
        assert!(config.events_db_path("usr_401").exists());

        drop(link);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn cached_offline_store_renders_with_relay_unreachable_and_handles_rekey() {
        let dir = temp_dir("offline");
        let rk1 = generate_recovery_key();
        let rk2 = generate_recovery_key();
        let creds1 = Credentials {
            token: "trx_1".into(),
            user_id: "usr_rekey".into(),
            email: "a@b.com".into(),
            device_id: "dev_1".into(),
            recovery_key: rk1.clone(),
        };
        let config = Config {
            relay_url: "http://127.0.0.1:1".into(),
            data_dir: dir.clone(),
        };

        // Write offline under rk1.
        {
            let store = open_store(&config, &creds1).unwrap();
            let (_, evs) = reminder_create_events(
                "usr_rekey",
                &NewReminder::task("Cached Offline".into(), None, 5000),
                5000,
            )
            .unwrap();
            store.append_local_batch(evs, 5000).unwrap();
        }

        // Re-open while completely offline: cached data loads immediately!
        let auth = Arc::new(RelayAuth::new(
            config.clone(),
            reqwest::Client::new(),
            Arc::new(MemoryStore::default()),
        ));
        let (tx, _rx) = mpsc::unbounded_channel();
        let emit: Emit = Arc::new(move |ev| {
            let _ = tx.send(ev);
        });
        let (link, initial) = start(config.clone(), creds1.clone(), auth, emit).unwrap();
        assert_eq!(initial.pending_count, 1);
        assert_eq!(initial.data.reminders.len(), 1);
        assert_eq!(initial.data.reminders[0].name, "Cached Offline");
        drop(link);

        // Re-pairing the same user_id with a different recovery key preserves rk1's DB and opens a key-scoped DB!
        let creds2 = Credentials {
            recovery_key: rk2,
            ..creds1
        };
        let store2 = open_store(&config, &creds2).unwrap();
        assert!(store2.list_reminders("usr_rekey", None, true).unwrap().is_empty());
        assert!(config.events_db_path("usr_rekey").exists(), "original DB must never be wiped");

        let _ = std::fs::remove_dir_all(&dir);
    }
}

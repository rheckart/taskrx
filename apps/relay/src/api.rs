//! HTTP + SSE wire API and RxNorm proxy endpoints.

use std::collections::{HashSet, VecDeque};
use std::convert::Infallible;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use futures_util::stream::{self, Stream};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use taskrx_core::events::{PushAck, WireEvent};
use tokio::sync::broadcast::error::RecvError;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;

use crate::auth::{
    AuthMeResponse, AuthRevokeRequest, AuthStartRequest, AuthStartResponse, AuthVerifyRequest,
    AuthVerifyResponse, authenticate_bearer, start_challenge, verify_challenge,
};
use crate::db::SessionRecord;
use crate::{AppState, RelayError, now_ms};

const DEFAULT_EVENTS_LIMIT: usize = 500;
const MAX_EVENTS_LIMIT: usize = 2000;
const RXNORM_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RXNORM_RESULTS: usize = 10;

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/v1/auth/start", post(auth_start))
        .route("/v1/auth/verify", post(auth_verify))
        .route("/v1/auth/me", get(auth_me))
        .route("/v1/auth/revoke", post(auth_revoke))
        .route("/v1/events", post(push_events).get(pull_events))
        .route("/v1/stream", get(stream_events))
        .route("/v1/mailbox/config", put(put_mailbox_config))
        .route("/v1/rxnorm/search", get(rxnorm_search))
        .route("/v1/rxnorm/rxcui/{rxcui}", get(rxnorm_by_rxcui))
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn authenticate_request(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<SessionRecord, RelayError> {
    let auth_header = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let state_clone = state.clone();
    tokio::task::spawn_blocking(move || authenticate_bearer(&state_clone, auth_header.as_deref()))
        .await
        .map_err(|e| RelayError::Internal(format!("Auth task failed: {e}")))?
}

async fn health() -> Json<Value> {
    Json(json!({ "ok": true }))
}

async fn auth_start(
    State(state): State<AppState>,
    Json(req): Json<AuthStartRequest>,
) -> Result<Json<AuthStartResponse>, RelayError> {
    let resp = start_challenge(&state, req).await?;
    Ok(Json(resp))
}

async fn auth_verify(
    State(state): State<AppState>,
    Json(req): Json<AuthVerifyRequest>,
) -> Result<Json<AuthVerifyResponse>, RelayError> {
    let resp = tokio::task::spawn_blocking(move || verify_challenge(&state, req))
        .await
        .map_err(|e| RelayError::Internal(format!("Verify task failed: {e}")))??;
    Ok(Json(resp))
}

async fn auth_me(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<AuthMeResponse>, RelayError> {
    let session = authenticate_request(&state, &headers).await?;
    Ok(Json(AuthMeResponse {
        user_id: session.user_id,
        email: session.email,
        device_id: session.device_id,
        has_mailbox_pubkey: session.has_mailbox_pubkey,
    }))
}

async fn auth_revoke(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Value>, RelayError> {
    let session = authenticate_request(&state, &headers).await?;
    let req: AuthRevokeRequest = if body.iter().all(|b| b.is_ascii_whitespace()) {
        AuthRevokeRequest::default()
    } else {
        serde_json::from_slice(&body)?
    };
    tokio::task::spawn_blocking(move || {
        state.db.revoke_session(
            &session.user_id,
            &session.session_id,
            req.device_id.as_deref(),
            now_ms(),
        )
    })
    .await
    .map_err(|e| RelayError::Internal(format!("Revoke task failed: {e}")))??;

    Ok(Json(json!({ "ok": true })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PushEventsRequest {
    events: Vec<WireEvent>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PushEventsResponse {
    acks: Vec<PushAck>,
    latest_seq: i64,
}

async fn push_events(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<PushEventsRequest>,
) -> Result<Json<PushEventsResponse>, RelayError> {
    let session = authenticate_request(&state, &headers).await?;
    for ev in &req.events {
        if ev.event_id.trim().is_empty()
            || ev.device_id.trim().is_empty()
            || ev.kind.trim().is_empty()
            || ev.nonce.trim().is_empty()
            || ev.ciphertext.trim().is_empty()
        {
            return Err(RelayError::BadRequest(
                "WireEvent fields eventId, deviceId, kind, nonce, ciphertext must not be empty"
                    .to_string(),
            ));
        }
    }

    let user_id = session.user_id.clone();
    let db = state.db.clone();
    let inserted =
        tokio::task::spawn_blocking(move || db.append_events(&user_id, req.events, now_ms()))
            .await
            .map_err(|e| RelayError::Internal(format!("Append events task failed: {e}")))??;

    state.hub.publish(&session.user_id, &inserted.inserted);
    Ok(Json(PushEventsResponse {
        acks: inserted.acks,
        latest_seq: inserted.latest_seq,
    }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullEventsQuery {
    #[serde(default)]
    after: Option<i64>,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PullEventsResponse {
    events: Vec<WireEvent>,
    latest_seq: i64,
    has_more: bool,
}

async fn pull_events(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<PullEventsQuery>,
) -> Result<Json<PullEventsResponse>, RelayError> {
    let session = authenticate_request(&state, &headers).await?;
    let after = query.after.unwrap_or(0);
    let limit = query
        .limit
        .unwrap_or(DEFAULT_EVENTS_LIMIT)
        .clamp(1, MAX_EVENTS_LIMIT);

    let db = state.db.clone();
    let user_id = session.user_id;
    let page = tokio::task::spawn_blocking(move || db.get_events_after(&user_id, after, limit))
        .await
        .map_err(|e| RelayError::Internal(format!("Pull events task failed: {e}")))??;

    Ok(Json(PullEventsResponse {
        events: page.events,
        latest_seq: page.latest_seq,
        has_more: page.has_more,
    }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StreamQuery {
    #[serde(default)]
    after: Option<i64>,
}

struct SseStreamState {
    app: AppState,
    user_id: String,
    rx: tokio::sync::broadcast::Receiver<WireEvent>,
    pending: VecDeque<WireEvent>,
    last_sent_seq: i64,
    catchup_complete: bool,
}

fn wire_to_sse_event(ev: &WireEvent) -> Option<Event> {
    let seq = ev.server_seq?;
    Event::default()
        .id(seq.to_string())
        .event("delta")
        .json_data(ev)
        .ok()
}

async fn stream_events(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<StreamQuery>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>> + Send>, RelayError> {
    let session = authenticate_request(&state, &headers).await?;
    let after = query.after.unwrap_or(0);

    // Subscribe BEFORE reading backlog so no concurrent publish falls into a gap.
    let rx = state.hub.subscribe(&session.user_id);
    let keepalive_interval = state.config.sse_keepalive_interval;

    let init = SseStreamState {
        app: state,
        user_id: session.user_id,
        rx,
        pending: VecDeque::new(),
        last_sent_seq: after,
        catchup_complete: false,
    };

    let event_stream = stream::unfold(init, |mut st| async move {
        loop {
            while let Some(ev) = st.pending.pop_front() {
                let seq = ev.server_seq.unwrap_or(0);
                if seq <= st.last_sent_seq {
                    continue;
                }
                st.last_sent_seq = seq;
                if let Some(sse_ev) = wire_to_sse_event(&ev) {
                    return Some((Ok(sse_ev), st));
                }
            }

            if !st.catchup_complete {
                let db = st.app.db.clone();
                let uid = st.user_id.clone();
                let cursor = st.last_sent_seq;
                let page_res = tokio::task::spawn_blocking(move || {
                    db.get_events_after(&uid, cursor, DEFAULT_EVENTS_LIMIT)
                })
                .await;

                match page_res {
                    Ok(Ok(page)) => {
                        if page.events.is_empty() {
                            st.catchup_complete = true;
                        } else {
                            let has_more = page.has_more;
                            st.pending.extend(page.events);
                            if !has_more {
                                st.catchup_complete = true;
                            }
                            continue;
                        }
                    }
                    Ok(Err(err)) => {
                        eprintln!("[taskrx-relay sse] catch-up DB error: {err}");
                        return None;
                    }
                    Err(err) => {
                        eprintln!("[taskrx-relay sse] catch-up join error: {err}");
                        return None;
                    }
                }
            }

            match st.rx.recv().await {
                Ok(ev) => {
                    let seq = ev.server_seq.unwrap_or(0);
                    if seq <= st.last_sent_seq {
                        continue;
                    }
                    st.last_sent_seq = seq;
                    if let Some(sse_ev) = wire_to_sse_event(&ev) {
                        return Some((Ok(sse_ev), st));
                    }
                }
                Err(RecvError::Lagged(_)) => {
                    st.catchup_complete = false;
                }
                Err(RecvError::Closed) => return None,
            }
        }
    });

    Ok(Sse::new(event_stream).keep_alive(
        KeepAlive::new()
            .interval(keepalive_interval)
            .text("keepalive"),
    ))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MailboxConfigRequest {
    mailbox_pubkey: String,
    #[serde(default)]
    watched_emails: Vec<String>,
}

async fn put_mailbox_config(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<MailboxConfigRequest>,
) -> Result<Json<Value>, RelayError> {
    let session = authenticate_request(&state, &headers).await?;
    let trimmed_pubkey = req.mailbox_pubkey.trim().to_string();
    let decoded = BASE64
        .decode(&trimmed_pubkey)
        .map_err(|e| RelayError::BadRequest(format!("Invalid mailboxPubkey base64: {e}")))?;
    if decoded.len() != 32 {
        return Err(RelayError::BadRequest(format!(
            "mailboxPubkey must decode to 32 bytes, got {}",
            decoded.len()
        )));
    }

    let mut normalized_emails = Vec::new();
    let mut seen = HashSet::new();
    for raw in &req.watched_emails {
        let lower = raw.trim().to_lowercase();
        if lower.is_empty() {
            continue;
        }
        if !lower.contains('@') || lower.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(RelayError::BadRequest(format!(
                "Invalid watched email address: '{raw}'"
            )));
        }
        if seen.insert(lower.clone()) {
            normalized_emails.push(lower);
        }
    }

    let db = state.db.clone();
    let user_id = session.user_id;
    tokio::task::spawn_blocking(move || {
        db.update_mailbox_config(&user_id, &trimmed_pubkey, &normalized_emails, now_ms())
    })
    .await
    .map_err(|e| RelayError::Internal(format!("Mailbox config task failed: {e}")))??;

    Ok(Json(json!({ "ok": true })))
}

#[derive(Debug, Deserialize)]
struct RxNormSearchQuery {
    #[serde(default)]
    q: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct RxNormItem {
    rxcui: String,
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RxNormSearchApiResponse {
    approximate_group: Option<RxNormApproximateGroup>,
}

#[derive(Debug, Deserialize)]
struct RxNormApproximateGroup {
    candidate: Option<Vec<RxNormCandidate>>,
}

#[derive(Debug, Deserialize)]
struct RxNormCandidate {
    rxcui: Option<String>,
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RxNormPropertiesApiResponse {
    properties: Option<RxNormProperties>,
}

#[derive(Debug, Deserialize)]
struct RxNormProperties {
    #[serde(default)]
    rxcui: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

async fn rxnorm_search(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<RxNormSearchQuery>,
) -> Result<Json<Value>, RelayError> {
    let _session = authenticate_request(&state, &headers).await?;
    let q = query.q.as_deref().map(str::trim).unwrap_or("");
    if q.is_empty() {
        return Ok(Json(json!({ "results": [] })));
    }

    let base = state.config.rxnorm_base_url.trim_end_matches('/');
    let url = format!("{base}/approximateTerm.json");
    let max_entries = MAX_RXNORM_RESULTS.to_string();

    let results = match state
        .http
        .get(&url)
        .query(&[("term", q), ("maxEntries", max_entries.as_str())])
        .timeout(RXNORM_TIMEOUT)
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            match resp.json::<RxNormSearchApiResponse>().await {
                Ok(parsed) => parsed
                    .approximate_group
                    .and_then(|g| g.candidate)
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|c| {
                        let rxcui = c.rxcui?.trim().to_string();
                        let name = c.name?.trim().to_string();
                        if rxcui.is_empty() || name.is_empty() {
                            None
                        } else {
                            Some(RxNormItem { rxcui, name })
                        }
                    })
                    .take(MAX_RXNORM_RESULTS)
                    .collect(),
                Err(_) => Vec::new(),
            }
        }
        _ => Vec::new(),
    };

    Ok(Json(json!({ "results": results })))
}

async fn rxnorm_by_rxcui(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(rxcui): Path<String>,
) -> Result<Json<Value>, RelayError> {
    let _session = authenticate_request(&state, &headers).await?;
    let trimmed = rxcui.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." || trimmed.contains('/') {
        return Ok(Json(json!({ "result": null })));
    }

    let encoded = percent_encode_segment(trimmed);
    let base = state.config.rxnorm_base_url.trim_end_matches('/');
    let url = format!("{base}/rxcui/{encoded}/properties.json");

    let result: Option<RxNormItem> = match state.http.get(&url).timeout(RXNORM_TIMEOUT).send().await {
        Ok(resp) if resp.status().is_success() => {
            match resp.json::<RxNormPropertiesApiResponse>().await {
                Ok(parsed) => parsed.properties.and_then(|props| {
                    let name = props.name?.trim().to_string();
                    if name.is_empty() {
                        return None;
                    }
                    let id = props
                        .rxcui
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| trimmed.to_string());
                    Some(RxNormItem { rxcui: id, name })
                }),
                Err(_) => None,
            }
        }
        _ => None,
    };

    Ok(Json(json!({ "result": result })))
}

fn percent_encode_segment(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(*byte as char);
        } else {
            out.push('%');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}

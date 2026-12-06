//! Fastmail JMAP 5-minute mailbox poller producing sealed E2EE `NoticeRecorded` events.
//!
//! Faithfully ported from `packages/convex/convex/mailbox.ts`. Zero plaintext email content
//! is ever persisted in the relay `events` table: matching messages are sealed to the user's
//! X25519 `mailbox_pubkey` via `taskrx_core::events::seal_notice_envelope`.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use jiff::Timestamp;
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};
use taskrx_core::domain::{NoticeResolution, SourceKind};
use taskrx_core::events::{DomainEvent, Hlc, seal_notice_envelope};
use uuid::Uuid;

use crate::db::WatchedSender;
use crate::{AppState, RelayError};

pub const CORE_CAPABILITY: &str = "urn:ietf:params:jmap:core";
pub const MAIL_CAPABILITY: &str = "urn:ietf:params:jmap:mail";

/// One poll's page. A backlog is drained over several runs rather than in one transaction.
pub const MAX_EMAILS: usize = 50;

/// At most this many date-ish sentences are kept: more is a body, not a notice.
pub const MAX_SENTENCES: usize = 2;

/// How far back the first poll looks when no cursor exists (7 days).
pub const FIRST_LOOKBACK_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// Overlap between polls (10 minutes).
pub const OVERLAP_MS: i64 = 10 * 60 * 1000;

const MAILBOX_EVENT_NAMESPACE: Uuid = Uuid::from_u128(0x4128_b7c2_91e3_4a0b_86de_1f7c_9a55_3b21);

static FORWARD_MARKER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^\s*(?:-{2,}\s*(?:original|forwarded)\s+message\s*-{2,}|begin forwarded message:)\s*$",
    )
    .expect("valid forward marker regex")
});

static HEADER_LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*[A-Za-z][A-Za-z-]*:\s").expect("valid header line regex"));

static FROM_HEADER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\s*from:\s*(.*)$").expect("valid from header regex"));

static ANGLE_ADDRESS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<([^<>\s]+@[^<>\s]+)>").expect("valid angle address regex"));

static BARE_ADDRESS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([^<>\s]+@[^<>\s]+)").expect("valid bare address regex"));

static NOISE_URI: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)<(?:https?|mailto|tel):[^>]*>").expect("valid noise uri regex")
});

static NOISE_HTTP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bhttps?://\S+").expect("valid noise http regex"));

static NOISE_PHONE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:\(\d{3}\)\s*|\b\d{3}[\s.-])\d{3}[\s.-]\d{4}\b")
        .expect("valid noise phone regex")
});

static MONTH_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(jan(uary)?|feb(ruary)?|mar(ch)?|apr(il)?|may|jun(e)?|jul(y)?|aug(ust)?|sep(t(ember)?)?|oct(ober)?|nov(ember)?|dec(ember)?)\b",
    )
    .expect("valid month pattern regex")
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollStatus {
    NoToken,
    Polled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollReport {
    pub status: PollStatus,
    pub fetched: usize,
    pub stored: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnwrappedForward {
    pub body: String,
    pub original_senders: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JmapSession {
    api_url: String,
    primary_accounts: HashMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JmapAddress {
    #[serde(default)]
    email: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JmapBodyPart {
    #[serde(default)]
    part_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JmapBodyValue {
    #[serde(default)]
    value: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JmapEmail {
    id: String,
    #[serde(default)]
    subject: Option<String>,
    #[serde(default)]
    received_at: Option<String>,
    #[serde(default)]
    from: Option<Vec<JmapAddress>>,
    #[serde(default)]
    text_body: Option<Vec<JmapBodyPart>>,
    #[serde(default)]
    body_values: Option<HashMap<String, JmapBodyValue>>,
    #[serde(default)]
    preview: Option<String>,
}

/// Runs one mailbox poll cycle. No-op when `JMAP_TOKEN` is unset.
pub async fn poll_once(state: &AppState, started_at: i64) -> Result<PollReport, RelayError> {
    let Some(token) = state.config.mailbox_jmap_token.as_deref() else {
        return Ok(PollReport {
            status: PollStatus::NoToken,
            fetched: 0,
            stored: 0,
        });
    };
    if token.is_empty() {
        return Ok(PollReport {
            status: PollStatus::NoToken,
            fetched: 0,
            stored: 0,
        });
    }

    let db = state.db.clone();
    let existing_cursor = tokio::task::spawn_blocking(move || db.get_mailbox_cursor())
        .await
        .map_err(|e| RelayError::Internal(format!("Cursor query failed: {e}")))??;

    let cursor = existing_cursor.unwrap_or(started_at - FIRST_LOOKBACK_MS);
    let after_ms = cursor - OVERLAP_MS;
    let after_iso = Timestamp::from_millisecond(after_ms)
        .map_err(|e| RelayError::Internal(format!("Invalid after timestamp {after_ms}: {e}")))?
        .to_string();

    let session = read_session(&state.http, &state.config.jmap_session_url, token).await?;
    let account_id = session
        .primary_accounts
        .get(MAIL_CAPABILITY)
        .ok_or_else(|| RelayError::BadGateway("JMAP account has no mail capability".to_string()))?;

    let emails = query_emails(&state.http, token, &session, account_id, &after_iso).await?;

    let db = state.db.clone();
    let senders = tokio::task::spawn_blocking(move || db.list_watched_senders_with_pubkey())
        .await
        .map_err(|e| RelayError::Internal(format!("Senders query failed: {e}")))??;

    let mut stored = 0usize;
    let mut counter: u32 = 0;

    for email in &emails {
        let forward = unwrap_forward(&body_text(email));
        let mut from_addrs: Vec<String> = email
            .from
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .filter_map(|addr| addr.email.as_deref().map(|s| s.to_lowercase()))
            .collect();
        from_addrs.extend(forward.original_senders);

        let matches = first_per_user(
            senders
                .iter()
                .filter(|sender| from_addrs.iter().any(|addr| addr == &sender.email))
                .cloned()
                .collect(),
        );
        if matches.is_empty() {
            continue;
        }

        let sentence_str = kept_sentences(&forward.body);
        let sentence = if sentence_str.is_empty() {
            None
        } else {
            Some(sentence_str)
        };
        let received_at = email
            .received_at
            .as_deref()
            .and_then(|raw| raw.parse::<Timestamp>().ok())
            .map(|ts| ts.as_millisecond())
            .unwrap_or(started_at);

        let subject = email.subject.as_deref().unwrap_or("").trim();
        let title = if subject.is_empty() {
            "(no subject)".to_string()
        } else {
            subject.to_string()
        };

        for sender in matches {
            let notice_id = format!("mailbox-{}-{}", email.id, sender.user_id);
            let event_id = Uuid::new_v5(
                &MAILBOX_EVENT_NAMESPACE,
                format!("{}:{}", sender.user_id, email.id).as_bytes(),
            )
            .to_string();
            let hlc = Hlc {
                wall_ms: started_at,
                counter,
                device_id: "relay-mailbox".to_string(),
            };
            counter = counter.saturating_add(1);

            let domain_event = DomainEvent::NoticeRecorded {
                notice_id,
                user_id: sender.user_id.clone(),
                source_kind: SourceKind::Email,
                source_value: sender.email.clone(),
                title: title.clone(),
                sentence: sentence.clone(),
                received_at,
                external_id: Some(email.id.clone()),
                resolution: NoticeResolution::None,
                resolved_at: None,
                created_at: started_at,
                updated_at: started_at,
            };

            let wire = match seal_notice_envelope(&sender.mailbox_pubkey, &event_id, &hlc, &domain_event) {
                Ok(w) => w,
                Err(err) => {
                    eprintln!(
                        "[taskrx-relay mailbox] failed to seal notice for user {}: {err}",
                        sender.user_id
                    );
                    continue;
                }
            };

            let db = state.db.clone();
            let uid = sender.user_id.clone();
            let ext_id = email.id.clone();
            let inserted = tokio::task::spawn_blocking(move || {
                db.store_sealed_notice_if_unseen(&uid, &ext_id, wire, started_at)
            })
            .await
            .map_err(|e| RelayError::Internal(format!("Store sealed notice failed: {e}")))??;

            if let Some(stored_wire) = inserted {
                stored += 1;
                state.hub.publish(&sender.user_id, &[stored_wire]);
            }
        }
    }

    let db = state.db.clone();
    tokio::task::spawn_blocking(move || db.set_mailbox_cursor(started_at, started_at))
        .await
        .map_err(|e| RelayError::Internal(format!("Advance cursor failed: {e}")))??;

    Ok(PollReport {
        status: PollStatus::Polled,
        fetched: emails.len(),
        stored,
    })
}

async fn read_session(
    http: &reqwest::Client,
    session_url: &str,
    token: &str,
) -> Result<JmapSession, RelayError> {
    let response = http
        .get(session_url)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| RelayError::BadGateway(format!("JMAP session request failed: {e}")))?;

    if !response.status().is_success() {
        return Err(RelayError::BadGateway(format!(
            "JMAP session request failed: {}",
            response.status()
        )));
    }

    response
        .json::<JmapSession>()
        .await
        .map_err(|e| RelayError::BadGateway(format!("Invalid JMAP session JSON: {e}")))
}

async fn query_emails(
    http: &reqwest::Client,
    token: &str,
    session: &JmapSession,
    account_id: &str,
    after: &str,
) -> Result<Vec<JmapEmail>, RelayError> {
    let body = json!({
        "using": [CORE_CAPABILITY, MAIL_CAPABILITY],
        "methodCalls": [
            [
                "Email/query",
                {
                    "accountId": account_id,
                    "filter": { "after": after },
                    "sort": [{ "property": "receivedAt", "isAscending": true }],
                    "limit": MAX_EMAILS,
                },
                "q"
            ],
            [
                "Email/get",
                {
                    "accountId": account_id,
                    "#ids": {
                        "resultOf": "q",
                        "name": "Email/query",
                        "path": "/ids/*",
                    },
                    "properties": [
                        "id",
                        "subject",
                        "receivedAt",
                        "from",
                        "textBody",
                        "bodyValues",
                        "preview",
                    ],
                    "bodyProperties": ["partId"],
                    "fetchTextBodyValues": true,
                },
                "g"
            ]
        ]
    });

    let response = http
        .post(&session.api_url)
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .map_err(|e| RelayError::BadGateway(format!("JMAP request failed: {e}")))?;

    if !response.status().is_success() {
        return Err(RelayError::BadGateway(format!(
            "JMAP request failed: {}",
            response.status()
        )));
    }

    let raw: Value = response
        .json()
        .await
        .map_err(|e| RelayError::BadGateway(format!("Invalid JMAP response JSON: {e}")))?;

    Ok(parse_emails(&raw))
}

fn parse_emails(json: &Value) -> Vec<JmapEmail> {
    let Some(responses) = json.get("methodResponses").and_then(Value::as_array) else {
        return Vec::new();
    };
    for response in responses {
        let Some(arr) = response.as_array() else {
            continue;
        };
        if arr.first().and_then(Value::as_str) != Some("Email/get") {
            continue;
        }
        let Some(list) = arr.get(1).and_then(|v| v.get("list")).and_then(Value::as_array) else {
            continue;
        };
        return list
            .iter()
            .filter_map(|item| serde_json::from_value::<JmapEmail>(item.clone()).ok())
            .collect();
    }
    Vec::new()
}

fn body_text(email: &JmapEmail) -> String {
    let empty_values = HashMap::new();
    let values = email.body_values.as_ref().unwrap_or(&empty_values);
    let joined = email
        .text_body
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .map(|part| {
            part.part_id
                .as_deref()
                .and_then(|id| values.get(id))
                .and_then(|bv| bv.value.as_deref())
                .unwrap_or("")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let trimmed = joined.trim();
    if trimmed.is_empty() {
        email.preview.as_deref().unwrap_or("").trim().to_string()
    } else {
        trimmed.to_string()
    }
}

fn first_per_user(matches: Vec<WatchedSender>) -> Vec<WatchedSender> {
    let mut seen = HashSet::new();
    matches
        .into_iter()
        .filter(|m| seen.insert(m.user_id.clone()))
        .collect()
}

/// Strips a forwarded message's header block and extracts `From:` addresses as `original_senders`.
pub fn unwrap_forward(text: &str) -> UnwrappedForward {
    let lines: Vec<&str> = text
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    let mut kept: Vec<&str> = Vec::new();
    let mut original_senders: Vec<String> = Vec::new();
    let mut index = 0;

    while index < lines.len() {
        let line = lines[index];
        index += 1;
        if !FORWARD_MARKER.is_match(line) {
            kept.push(line);
            continue;
        }
        // Apple Mail leaves a blank line between the marker and the headers.
        while index < lines.len() && lines[index].trim().is_empty() {
            index += 1;
        }
        while index < lines.len() && HEADER_LINE.is_match(lines[index]) {
            if let Some(caps) = FROM_HEADER.captures(lines[index])
                && let Some(raw_from) = caps.get(1)
                && let Some(addr) = address_in(raw_from.as_str())
            {
                original_senders.push(addr);
            }
            index += 1;
        }
        // Keep paragraph break so sentences do not run together.
        kept.push("");
    }

    UnwrappedForward {
        body: kept.join("\n"),
        original_senders,
    }
}

fn address_in(value: &str) -> Option<String> {
    if let Some(caps) = ANGLE_ADDRESS.captures(value) {
        return caps.get(1).map(|m| m.as_str().to_lowercase());
    }
    BARE_ADDRESS
        .captures(value)
        .and_then(|caps| caps.get(1).map(|m| m.as_str().to_lowercase()))
}

/// Removes URIs and phone numbers so they do not masquerade as date spans.
pub fn without_noise(body: &str) -> String {
    let step1 = NOISE_URI.replace_all(body, "");
    let step2 = NOISE_HTTP.replace_all(&step1, "");
    NOISE_PHONE.replace_all(&step2, "").into_owned()
}

/// Splits `body` into sentences on `.`, `!`, `?` and blank lines, keeping the terminator.
pub fn split_sentences(body: &str) -> Vec<String> {
    let mut sentences = Vec::new();
    let mut current = String::new();

    for raw_line in body.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !current.trim().is_empty() {
                sentences.push(current.trim().to_string());
            }
            current.clear();
            continue;
        }
        if !current.is_empty() {
            current.push(' ');
        }
        let mut chars = trimmed.chars().peekable();
        while let Some(ch) = chars.next() {
            current.push(ch);
            if ch == '.' || ch == '!' || ch == '?' {
                while let Some(&next) = chars.peek() {
                    if next == '.' || next == '!' || next == '?' {
                        current.push(next);
                        chars.next();
                    } else {
                        break;
                    }
                }
                sentences.push(current.trim().to_string());
                current.clear();
            }
        }
    }

    if !current.trim().is_empty() {
        sentences.push(current.trim().to_string());
    }
    sentences.into_iter().filter(|s| !s.is_empty()).collect()
}

/// Keeps at most two sentences that name a month or contain a digit.
pub fn kept_sentences(body: &str) -> String {
    let cleaned = without_noise(body);
    split_sentences(&cleaned)
        .into_iter()
        .filter(|sentence| {
            MONTH_PATTERN.is_match(sentence) || sentence.chars().any(|c| c.is_ascii_digit())
        })
        .take(MAX_SENTENCES)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use axum::Router;
    use axum::routing::{get, post};
    use taskrx_core::events::{MasterKey, open_envelope};
    use tokio::net::TcpListener;

    use super::*;
    use crate::RelayConfig;
    use crate::db::RelayDb;

    const NOW: i64 = 1_794_560_400_000; // 2026-11-13T09:00:00Z

    const FORWARD: &str = "Please remind me about this.\n\
\n\
----- Original message -----\n\
From: Chesapeake Animal Clinic <Notifications@PetDesk.com>\n\
To: rob@example.com\n\
Subject: Why Consistent Check-Ups Matter\n\
Date: Monday, November 16, 2026 10:21 AM\n\
\n\
 <https://links.petdesk.com/ls/click?upn=u001.OGYeGf-2BxW8.9z>\n\
*(301) 855-5166 <tel:{{click_phone}}>*\n\
\n\
Faith may be due for services in the next month and a half.\n\
\n\
*Dec 28, 2026*\n\
\n\
 • Vaccine Canine Rabies 3yr";

    async fn spawn_jmap_stub(emails: Vec<Value>) -> (String, Arc<AtomicUsize>) {
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_session = Arc::clone(&hits);
        let hits_api = Arc::clone(&hits);

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{addr}");
        let api_url = format!("{base_url}/jmap/api/");

        let app = Router::new()
            .route(
                "/jmap/session",
                get({
                    let api_url = api_url.clone();
                    move || {
                        hits_session.fetch_add(1, Ordering::SeqCst);
                        let api_url = api_url.clone();
                        async move {
                            axum::Json(json!({
                                "apiUrl": api_url,
                                "primaryAccounts": {
                                    "urn:ietf:params:jmap:mail": "account-1"
                                }
                            }))
                        }
                    }
                }),
            )
            .route(
                "/jmap/api/",
                post(move || {
                    hits_api.fetch_add(1, Ordering::SeqCst);
                    let emails = emails.clone();
                    async move {
                        axum::Json(json!({
                            "methodResponses": [["Email/get", { "list": emails }, "g"]]
                        }))
                    }
                }),
            );

        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        (format!("{base_url}/jmap/session"), hits)
    }

    fn setup_user_with_key(db: &RelayDb, email: &str) -> (String, MasterKey) {
        let key = MasterKey::generate();
        let pubkey = key.mailbox_pubkey_base64();
        let user_id = db
            .upsert_migrated_user(None, email, &pubkey, NOW)
            .unwrap();
        (user_id, key)
    }

    #[test]
    fn sentence_spans_splits_on_terminators_and_blank_lines() {
        assert_eq!(
            split_sentences("The bins move. Please put them out. Thanks."),
            vec!["The bins move.", "Please put them out.", "Thanks."]
        );
        assert_eq!(
            split_sentences("Bin day changed\n\nCollection moves to Wednesday."),
            vec!["Bin day changed", "Collection moves to Wednesday."]
        );
        assert_eq!(
            split_sentences("one long line with no punctuation"),
            vec!["one long line with no punctuation"]
        );
    }

    #[test]
    fn sentence_spans_keeps_at_most_two_with_month_or_digit() {
        let body = "Hello there. Collection moves to Wednesday 18 November. A reminder will follow on 20 November. Thanks.";
        assert_eq!(
            kept_sentences(body),
            "Collection moves to Wednesday 18 November. A reminder will follow on 20 November."
        );
    }

    #[test]
    fn sentence_spans_keeps_month_name_with_no_digit() {
        assert_eq!(
            kept_sentences("Your appointment is in November."),
            "Your appointment is in November."
        );
    }

    #[test]
    fn sentence_spans_keeps_nothing_without_date_signal() {
        assert_eq!(
            kept_sentences("Thank you for your patience. There have been delays."),
            ""
        );
    }

    #[test]
    fn forwarded_messages_removes_header_block_and_names_original_sender() {
        let forward = unwrap_forward(FORWARD);

        assert_eq!(
            forward.original_senders,
            vec!["notifications@petdesk.com".to_string()]
        );
        assert!(!forward.body.contains("Original message"));
        assert!(!forward.body.contains("November 16"));
        assert!(forward.body.contains("Please remind me about this."));
        assert!(forward.body.contains("*Dec 28, 2026*"));
    }

    #[test]
    fn forwarded_messages_keeps_notice_date_not_forward_date_links_or_phones() {
        let forward = unwrap_forward(FORWARD);
        assert_eq!(
            kept_sentences(&forward.body),
            "Faith may be due for services in the next month and a half. *Dec 28, 2026*"
        );
    }

    #[test]
    fn forwarded_messages_reads_gmail_and_apple_mail_markers() {
        let gmail = unwrap_forward(
            "---------- Forwarded message ---------\nFrom: <waste@city.example>\nDate: Mon, 16 Nov 2026\n\nBins move to 18 November.",
        );
        assert_eq!(gmail.original_senders, vec!["waste@city.example".to_string()]);
        assert_eq!(kept_sentences(&gmail.body), "Bins move to 18 November.");

        let apple = unwrap_forward(
            "Begin forwarded message:\n\nFrom: waste@city.example\nDate: 16 November 2026\n\nBins move.",
        );
        assert_eq!(apple.original_senders, vec!["waste@city.example".to_string()]);
    }

    #[test]
    fn forwarded_messages_leaves_plain_message_alone() {
        assert_eq!(
            unwrap_forward("Collection moves to 18 November."),
            UnwrappedForward {
                body: "Collection moves to 18 November.".to_string(),
                original_senders: Vec::new(),
            }
        );
    }

    #[test]
    fn mailbox_state_creates_cursor_and_updates_watched_senders() {
        let db = RelayDb::open_in_memory().unwrap();
        assert_eq!(db.get_mailbox_cursor().unwrap(), None);

        db.set_mailbox_cursor(NOW, NOW).unwrap();
        assert_eq!(db.get_mailbox_cursor().unwrap(), Some(NOW));

        db.set_mailbox_cursor(NOW + 1, NOW + 1).unwrap();
        assert_eq!(db.get_mailbox_cursor().unwrap(), Some(NOW + 1));

        let (owner_id, key) = setup_user_with_key(&db, "owner@example.com");
        db.update_mailbox_config(
            &owner_id,
            &key.mailbox_pubkey_base64(),
            &["waste@city.example".to_string()],
            NOW,
        )
        .unwrap();
        let senders = db.list_watched_senders_with_pubkey().unwrap();
        assert_eq!(senders.len(), 1);
        assert_eq!(senders[0].user_id, owner_id);
        assert_eq!(senders[0].email, "waste@city.example");
    }

    #[tokio::test]
    async fn poll_does_nothing_without_token() {
        let db = RelayDb::open_in_memory().unwrap();
        let (session_url, hits) = spawn_jmap_stub(vec![]).await;
        let state = AppState::new(
            db,
            RelayConfig {
                jmap_session_url: session_url,
                mailbox_jmap_token: None,
                ..RelayConfig::default()
            },
        )
        .unwrap();

        let report = poll_once(&state, NOW).await.unwrap();
        assert_eq!(
            report,
            PollReport {
                status: PollStatus::NoToken,
                fetched: 0,
                stored: 0,
            }
        );
        assert_eq!(hits.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn poll_stores_sealed_notice_and_advances_cursor() {
        let db = RelayDb::open_in_memory().unwrap();
        let (owner_id, owner_key) = setup_user_with_key(&db, "owner@example.com");
        db.update_mailbox_config(
            &owner_id,
            &owner_key.mailbox_pubkey_base64(),
            &["waste@city.example".to_string()],
            NOW,
        )
        .unwrap();

        let (session_url, _) = spawn_jmap_stub(vec![json!({
            "id": "email-1",
            "subject": "Collection moved",
            "receivedAt": "2026-11-13T09:00:00Z",
            "from": [{ "email": "Waste@City.Example" }],
            "textBody": [{ "partId": "1" }],
            "bodyValues": {
                "1": { "value": "Hello. Collection moves to Wednesday 18 November. Thanks." }
            }
        })])
        .await;

        let state = AppState::new(
            db.clone(),
            RelayConfig {
                jmap_session_url: session_url,
                mailbox_jmap_token: Some("token".to_string()),
                ..RelayConfig::default()
            },
        )
        .unwrap();

        let report = poll_once(&state, NOW).await.unwrap();
        assert_eq!(
            report,
            PollReport {
                status: PollStatus::Polled,
                fetched: 1,
                stored: 1,
            }
        );
        assert!(db.get_mailbox_cursor().unwrap().is_some());

        let page = db.get_events_after(&owner_id, 0, 100).unwrap();
        assert_eq!(page.events.len(), 1);
        let wire = &page.events[0];
        assert_eq!(wire.kind, "sealed_notice_v1");
        assert!(!wire.ciphertext.contains("Collection"));
        assert!(!wire.ciphertext.contains("November"));

        let opened = open_envelope(&owner_key, wire).unwrap();
        match opened {
            DomainEvent::NoticeRecorded {
                notice_id,
                source_kind,
                source_value,
                title,
                sentence,
                external_id,
                resolution,
                ..
            } => {
                assert_eq!(notice_id, format!("mailbox-email-1-{owner_id}"));
                assert_eq!(source_kind, SourceKind::Email);
                assert_eq!(source_value, "waste@city.example");
                assert_eq!(title, "Collection moved");
                assert_eq!(
                    sentence.as_deref(),
                    Some("Collection moves to Wednesday 18 November.")
                );
                assert_eq!(external_id.as_deref(), Some("email-1"));
                assert_eq!(resolution, NoticeResolution::None);
            }
            other => panic!("Expected NoticeRecorded, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn poll_drops_unwatched_sender_but_still_advances() {
        let db = RelayDb::open_in_memory().unwrap();
        let (owner_id, owner_key) = setup_user_with_key(&db, "owner@example.com");
        db.update_mailbox_config(
            &owner_id,
            &owner_key.mailbox_pubkey_base64(),
            &["waste@city.example".to_string()],
            NOW,
        )
        .unwrap();

        let (session_url, _) = spawn_jmap_stub(vec![json!({
            "id": "email-2",
            "subject": "Newsletter",
            "receivedAt": "2026-11-13T09:00:00Z",
            "from": [{ "email": "news@example.com" }],
            "textBody": [{ "partId": "1" }],
            "bodyValues": { "1": { "value": "Sale on 20 November." } }
        })])
        .await;

        let state = AppState::new(
            db.clone(),
            RelayConfig {
                jmap_session_url: session_url,
                mailbox_jmap_token: Some("token".to_string()),
                ..RelayConfig::default()
            },
        )
        .unwrap();

        let report = poll_once(&state, NOW).await.unwrap();
        assert_eq!(
            report,
            PollReport {
                status: PollStatus::Polled,
                fetched: 1,
                stored: 0,
            }
        );
        assert_eq!(db.get_events_after(&owner_id, 0, 100).unwrap().events.len(), 0);
        assert_eq!(db.get_mailbox_cursor().unwrap(), Some(NOW));
    }

    #[tokio::test]
    async fn poll_does_not_store_same_email_twice_across_polls() {
        let db = RelayDb::open_in_memory().unwrap();
        let (owner_id, owner_key) = setup_user_with_key(&db, "owner@example.com");
        db.update_mailbox_config(
            &owner_id,
            &owner_key.mailbox_pubkey_base64(),
            &["waste@city.example".to_string()],
            NOW,
        )
        .unwrap();

        let (session_url, _) = spawn_jmap_stub(vec![json!({
            "id": "email-3",
            "subject": "Collection moved",
            "receivedAt": "2026-11-13T09:00:00Z",
            "from": [{ "email": "waste@city.example" }],
            "textBody": [{ "partId": "1" }],
            "bodyValues": { "1": { "value": "Collection moves to 18 November." } }
        })])
        .await;

        let state = AppState::new(
            db.clone(),
            RelayConfig {
                jmap_session_url: session_url,
                mailbox_jmap_token: Some("token".to_string()),
                ..RelayConfig::default()
            },
        )
        .unwrap();

        let first = poll_once(&state, NOW).await.unwrap();
        let second = poll_once(&state, NOW + 300_000).await.unwrap();
        assert_eq!(first.stored, 1);
        assert_eq!(
            second,
            PollReport {
                status: PollStatus::Polled,
                fetched: 1,
                stored: 0,
            }
        );
        assert_eq!(db.get_events_after(&owner_id, 0, 100).unwrap().events.len(), 1);
    }

    #[tokio::test]
    async fn poll_matches_forward_on_original_sender_and_keeps_one_per_user() {
        let db = RelayDb::open_in_memory().unwrap();
        let (owner_id, owner_key) = setup_user_with_key(&db, "owner@example.com");
        let (other_id, other_key) = setup_user_with_key(&db, "other@example.com");

        db.update_mailbox_config(
            &owner_id,
            &owner_key.mailbox_pubkey_base64(),
            &[
                "notifications@petdesk.com".to_string(),
                "rob@example.com".to_string(),
            ],
            NOW,
        )
        .unwrap();
        db.update_mailbox_config(
            &other_id,
            &other_key.mailbox_pubkey_base64(),
            &["notifications@petdesk.com".to_string()],
            NOW,
        )
        .unwrap();

        let (session_url, _) = spawn_jmap_stub(vec![json!({
            "id": "email-5",
            "subject": "Fwd: Why Consistent Check-Ups Matter",
            "receivedAt": "2026-11-13T09:00:00Z",
            "from": [{ "email": "rob@example.com" }],
            "textBody": [{ "partId": "1" }],
            "bodyValues": { "1": { "value": FORWARD } }
        })])
        .await;

        let state = AppState::new(
            db.clone(),
            RelayConfig {
                jmap_session_url: session_url,
                mailbox_jmap_token: Some("token".to_string()),
                ..RelayConfig::default()
            },
        )
        .unwrap();

        let report = poll_once(&state, NOW).await.unwrap();
        assert_eq!(
            report,
            PollReport {
                status: PollStatus::Polled,
                fetched: 1,
                stored: 2,
            }
        );

        let owner_events = db.get_events_after(&owner_id, 0, 100).unwrap().events;
        assert_eq!(owner_events.len(), 1);
        match open_envelope(&owner_key, &owner_events[0]).unwrap() {
            DomainEvent::NoticeRecorded {
                source_value,
                sentence,
                ..
            } => {
                assert_eq!(source_value, "notifications@petdesk.com");
                assert_eq!(
                    sentence.as_deref(),
                    Some("Faith may be due for services in the next month and a half. *Dec 28, 2026*")
                );
            }
            other => panic!("Expected NoticeRecorded, got {other:?}"),
        }

        let other_events = db.get_events_after(&other_id, 0, 100).unwrap().events;
        assert_eq!(other_events.len(), 1);
        assert!(open_envelope(&other_key, &other_events[0]).is_ok());
        assert!(open_envelope(&owner_key, &other_events[0]).is_err());
    }

    #[tokio::test]
    async fn poll_falls_back_to_preview_without_text_body() {
        let db = RelayDb::open_in_memory().unwrap();
        let (owner_id, owner_key) = setup_user_with_key(&db, "owner@example.com");
        db.update_mailbox_config(
            &owner_id,
            &owner_key.mailbox_pubkey_base64(),
            &["waste@city.example".to_string()],
            NOW,
        )
        .unwrap();

        let (session_url, _) = spawn_jmap_stub(vec![json!({
            "id": "email-4",
            "subject": "Collection moved",
            "receivedAt": "2026-11-13T09:00:00Z",
            "from": [{ "email": "waste@city.example" }],
            "preview": "Collection moves to 18 November."
        })])
        .await;

        let state = AppState::new(
            db.clone(),
            RelayConfig {
                jmap_session_url: session_url,
                mailbox_jmap_token: Some("token".to_string()),
                ..RelayConfig::default()
            },
        )
        .unwrap();

        poll_once(&state, NOW).await.unwrap();
        let events = db.get_events_after(&owner_id, 0, 100).unwrap().events;
        assert_eq!(events.len(), 1);
        match open_envelope(&owner_key, &events[0]).unwrap() {
            DomainEvent::NoticeRecorded { sentence, .. } => {
                assert_eq!(
                    sentence.as_deref(),
                    Some("Collection moves to 18 November.")
                );
            }
            other => panic!("Expected NoticeRecorded, got {other:?}"),
        }
    }
}

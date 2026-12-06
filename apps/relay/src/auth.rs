//! Passwordless email-code authentication, CSPRNG token issuance, Bearer token
//! verification, and Fastmail JMAP EmailSubmission delivery.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::Rng as _;
use rand::TryRngCore as _;
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::db::{SessionRecord, VerifyOutcome};
use crate::{AppState, CHALLENGE_TTL_MS, RelayError, now_ms};

const CORE_CAPABILITY: &str = "urn:ietf:params:jmap:core";
const MAIL_CAPABILITY: &str = "urn:ietf:params:jmap:mail";
const SUBMISSION_CAPABILITY: &str = "urn:ietf:params:jmap:submission";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthStartRequest {
    pub email: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthStartResponse {
    pub ok: bool,
    pub expires_in_seconds: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dev_code: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthVerifyRequest {
    pub email: String,
    pub code: String,
    #[serde(default)]
    pub device_name: Option<String>,
    #[serde(default)]
    pub device_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthVerifyResponse {
    pub token: String,
    pub user_id: String,
    pub email: String,
    pub device_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthMeResponse {
    pub user_id: String,
    pub email: String,
    pub device_id: String,
    pub has_mailbox_pubkey: bool,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AuthRevokeRequest {
    #[serde(default)]
    pub device_id: Option<String>,
}

/// Validates and normalizes an email address.
pub fn normalize_email(raw: &str) -> Result<String, RelayError> {
    let trimmed = raw.trim().to_lowercase();
    if trimmed.is_empty()
        || trimmed.len() > 320
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(RelayError::BadRequest("Invalid email address".to_string()));
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return Err(RelayError::BadRequest("Invalid email address".to_string()));
    };
    if local.is_empty()
        || domain.is_empty()
        || domain.contains('@')
        || !domain.contains('.')
        || domain.starts_with('.')
        || domain.ends_with('.')
    {
        return Err(RelayError::BadRequest("Invalid email address".to_string()));
    }
    Ok(trimmed)
}

/// SHA-256 hex digest helper for challenge codes and Bearer session tokens.
pub fn sha256_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    hex::encode(digest)
}

/// Generates a CSPRNG 6-digit login verification code (`000000`..`999999`).
pub fn generate_six_digit_code() -> Result<String, RelayError> {
    let mut rng = rand::rngs::OsRng.unwrap_err();
    let val: u32 = rng.random_range(0..1_000_000);
    Ok(format!("{val:06}"))
}

/// Generates a long-lived per-device revocable token (`trx_<32B base64url>`).
pub fn generate_device_token() -> Result<String, RelayError> {
    let mut bytes = [0u8; 32];
    OsRng
        .try_fill_bytes(&mut bytes)
        .map_err(|e| RelayError::Crypto(format!("CSPRNG failed: {e}")))?;
    Ok(format!("trx_{}", URL_SAFE_NO_PAD.encode(bytes)))
}

/// Extracts and validates the `Authorization: Bearer <token>` header against active sessions.
pub fn authenticate_bearer(
    state: &AppState,
    auth_header: Option<&str>,
) -> Result<SessionRecord, RelayError> {
    let raw_header = auth_header
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| RelayError::Unauthorized("Missing Authorization header".to_string()))?;

    let token = raw_header
        .strip_prefix("Bearer ")
        .or_else(|| raw_header.strip_prefix("bearer "))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| RelayError::Unauthorized("Invalid Bearer token".to_string()))?;

    let token_hash = sha256_hex(token);
    state
        .db
        .authenticate_token(&token_hash, now_ms())?
        .ok_or_else(|| RelayError::Unauthorized("Invalid or revoked token".to_string()))
}

/// Starts passwordless authentication: validates email & allowlist, stores SHA-256 challenge,
/// delivers code via Fastmail JMAP (when configured) or logs to stderr.
pub async fn start_challenge(
    state: &AppState,
    req: AuthStartRequest,
) -> Result<AuthStartResponse, RelayError> {
    let email = normalize_email(&req.email)?;
    if !state.config.allowed_emails.is_empty() && !state.config.allowed_emails.contains(&email) {
        return Err(RelayError::Forbidden(
            "Email is not in RELAY_ALLOWED_EMAILS".to_string(),
        ));
    }

    let code = generate_six_digit_code()?;
    let code_hash = sha256_hex(&code);
    let now = now_ms();
    let expires_at = now + CHALLENGE_TTL_MS;

    state
        .db
        .upsert_challenge(&email, &code_hash, expires_at, now)?;

    match (
        &state.config.auth_jmap_token,
        &state.config.auth_from_email,
    ) {
        (Some(token), Some(from_email)) => {
            send_code_via_jmap(
                &state.http,
                &state.config.jmap_session_url,
                token,
                from_email,
                &email,
                &code,
            )
            .await?;
        }
        _ => {
            eprintln!("[taskrx-relay auth] login code for {email}: {code} (valid for 600s)");
        }
    }

    let dev_code = state.config.dev_echo_code.then_some(code);
    Ok(AuthStartResponse {
        ok: true,
        expires_in_seconds: CHALLENGE_TTL_MS / 1000,
        dev_code,
    })
}

/// Verifies a 6-digit code and returns a fresh revocable per-device Bearer token.
pub fn verify_challenge(
    state: &AppState,
    req: AuthVerifyRequest,
) -> Result<AuthVerifyResponse, RelayError> {
    let email = normalize_email(&req.email)?;
    let code = req.code.trim();
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err(RelayError::Unauthorized(
            "Invalid verification code".to_string(),
        ));
    }

    let code_hash = sha256_hex(code);
    let token = generate_device_token()?;
    let token_hash = sha256_hex(&token);

    let outcome = state.db.verify_challenge_and_create_session(
        &email,
        &code_hash,
        req.device_name.as_deref(),
        req.device_id.as_deref(),
        &token_hash,
        now_ms(),
    )?;

    match outcome {
        VerifyOutcome::Verified(session) => Ok(AuthVerifyResponse {
            token,
            user_id: session.user_id,
            email: session.email,
            device_id: session.device_id,
        }),
        VerifyOutcome::InvalidOrExpired | VerifyOutcome::InvalidCode => Err(
            RelayError::Unauthorized("Invalid or expired verification code".to_string()),
        ),
        VerifyOutcome::TooManyAttempts => Err(RelayError::TooManyRequests(
            "Too many verification attempts; request a new code".to_string(),
        )),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JmapSession {
    api_url: String,
    primary_accounts: std::collections::HashMap<String, String>,
}

async fn send_code_via_jmap(
    http: &reqwest::Client,
    session_url: &str,
    token: &str,
    from_email: &str,
    to_email: &str,
    code: &str,
) -> Result<(), RelayError> {
    let session_resp = http
        .get(session_url)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| RelayError::BadGateway(format!("JMAP session request failed: {e}")))?;

    if !session_resp.status().is_success() {
        return Err(RelayError::BadGateway(format!(
            "JMAP session returned status {}",
            session_resp.status()
        )));
    }

    let session: JmapSession = session_resp
        .json()
        .await
        .map_err(|e| RelayError::BadGateway(format!("Invalid JMAP session JSON: {e}")))?;

    let mail_account_id = session
        .primary_accounts
        .get(MAIL_CAPABILITY)
        .cloned()
        .ok_or_else(|| {
            RelayError::BadGateway("JMAP session missing mail primary account".to_string())
        })?;
    let sub_account_id = session
        .primary_accounts
        .get(SUBMISSION_CAPABILITY)
        .cloned()
        .unwrap_or_else(|| mail_account_id.clone());

    let meta_body = json!({
        "using": [CORE_CAPABILITY, MAIL_CAPABILITY, SUBMISSION_CAPABILITY],
        "methodCalls": [
            ["Mailbox/get", { "accountId": mail_account_id, "properties": ["id", "role"] }, "mb"],
            ["Identity/get", { "accountId": sub_account_id }, "id"]
        ]
    });

    let meta_resp = http
        .post(&session.api_url)
        .bearer_auth(token)
        .json(&meta_body)
        .send()
        .await
        .map_err(|e| RelayError::BadGateway(format!("JMAP metadata request failed: {e}")))?;

    if !meta_resp.status().is_success() {
        return Err(RelayError::BadGateway(format!(
            "JMAP metadata request returned status {}",
            meta_resp.status()
        )));
    }

    let meta_json: Value = meta_resp
        .json()
        .await
        .map_err(|e| RelayError::BadGateway(format!("Invalid JMAP metadata JSON: {e}")))?;
    let (mailbox_id, identity_id) = extract_mailbox_and_identity(&meta_json, from_email)?;

    let body_text = format!(
        "Your TaskRx verification code is: {code}\n\nThis code expires in 10 minutes. If you did not request it, you can ignore this email."
    );
    let submit_body = json!({
        "using": [CORE_CAPABILITY, MAIL_CAPABILITY, SUBMISSION_CAPABILITY],
        "methodCalls": [
            [
                "Email/set",
                {
                    "accountId": mail_account_id,
                    "create": {
                        "auth_code": {
                            "mailboxIds": { mailbox_id: true },
                            "from": [{ "email": from_email }],
                            "to": [{ "email": to_email }],
                            "subject": "Your TaskRx verification code",
                            "textBody": [{ "partId": "body", "type": "text/plain" }],
                            "bodyValues": {
                                "body": { "value": body_text }
                            }
                        }
                    }
                },
                "e"
            ],
            [
                "EmailSubmission/set",
                {
                    "accountId": sub_account_id,
                    "create": {
                        "send_code": {
                            "identityId": identity_id,
                            "emailId": "#auth_code"
                        }
                    }
                },
                "s"
            ]
        ]
    });

    let submit_resp = http
        .post(&session.api_url)
        .bearer_auth(token)
        .json(&submit_body)
        .send()
        .await
        .map_err(|e| RelayError::BadGateway(format!("JMAP EmailSubmission failed: {e}")))?;

    if !submit_resp.status().is_success() {
        return Err(RelayError::BadGateway(format!(
            "JMAP EmailSubmission returned status {}",
            submit_resp.status()
        )));
    }

    let submit_json: Value = submit_resp
        .json()
        .await
        .map_err(|e| RelayError::BadGateway(format!("Invalid JMAP submission response: {e}")))?;
    verify_jmap_submission_ok(&submit_json)?;
    Ok(())
}

fn extract_mailbox_and_identity(
    json: &Value,
    from_email: &str,
) -> Result<(String, String), RelayError> {
    let responses = json
        .get("methodResponses")
        .and_then(Value::as_array)
        .ok_or_else(|| RelayError::BadGateway("JMAP response missing methodResponses".to_string()))?;

    let mut sent_mailbox: Option<String> = None;
    let mut drafts_mailbox: Option<String> = None;
    let mut any_mailbox: Option<String> = None;
    let mut matched_identity: Option<String> = None;
    let mut any_identity: Option<String> = None;

    for entry in responses {
        let Some(arr) = entry.as_array() else {
            continue;
        };
        let Some(name) = arr.first().and_then(Value::as_str) else {
            continue;
        };
        let Some(list) = arr.get(1).and_then(|v| v.get("list")).and_then(Value::as_array) else {
            continue;
        };

        if name == "Mailbox/get" {
            for item in list {
                let Some(id) = item.get("id").and_then(Value::as_str) else {
                    continue;
                };
                if any_mailbox.is_none() {
                    any_mailbox = Some(id.to_string());
                }
                match item.get("role").and_then(Value::as_str) {
                    Some("sent") => sent_mailbox = Some(id.to_string()),
                    Some("drafts") => drafts_mailbox = Some(id.to_string()),
                    _ => {}
                }
            }
        } else if name == "Identity/get" {
            for item in list {
                let Some(id) = item.get("id").and_then(Value::as_str) else {
                    continue;
                };
                if any_identity.is_none() {
                    any_identity = Some(id.to_string());
                }
                if item
                    .get("email")
                    .and_then(Value::as_str)
                    .is_some_and(|e| e.eq_ignore_ascii_case(from_email))
                {
                    matched_identity = Some(id.to_string());
                }
            }
        }
    }

    let mailbox_id = sent_mailbox
        .or(drafts_mailbox)
        .or(any_mailbox)
        .ok_or_else(|| RelayError::BadGateway("No JMAP mailbox available for Email/set".to_string()))?;
    let identity_id = matched_identity
        .or(any_identity)
        .ok_or_else(|| RelayError::BadGateway("No JMAP identity available for EmailSubmission".to_string()))?;

    Ok((mailbox_id, identity_id))
}

fn verify_jmap_submission_ok(json: &Value) -> Result<(), RelayError> {
    let responses = json
        .get("methodResponses")
        .and_then(Value::as_array)
        .ok_or_else(|| RelayError::BadGateway("JMAP submission missing methodResponses".to_string()))?;

    for entry in responses {
        let Some(arr) = entry.as_array() else {
            continue;
        };
        let Some(name) = arr.first().and_then(Value::as_str) else {
            continue;
        };
        if name == "error" {
            return Err(RelayError::BadGateway(format!(
                "JMAP returned error response: {}",
                arr.get(1).cloned().unwrap_or(Value::Null)
            )));
        }
        if (name == "Email/set" || name == "EmailSubmission/set")
            && let Some(not_created) = arr.get(1).and_then(|v| v.get("notCreated")).and_then(Value::as_object)
            && !not_created.is_empty()
        {
            return Err(RelayError::BadGateway(format!(
                "JMAP {name} failed: {}",
                Value::Object(not_created.clone())
            )));
        }
    }
    Ok(())
}

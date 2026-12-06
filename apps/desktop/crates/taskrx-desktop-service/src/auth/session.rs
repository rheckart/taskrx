//! Email-code Relay authentication + client-side E2EE Recovery Key management.
//!
//! No rotating refresh tokens: Relay issues long-lived per-device revocable bearer tokens
//! (`trx_...`), eliminating refresh-token race conditions across devices or restarts.

use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use taskrx_core::events::{MasterKey, generate_recovery_key};

use super::store::{CredentialStore, Credentials, StoreError};
use crate::config::Config;

const REVOKE_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartCodeResult {
    pub expires_in_seconds: u64,
    pub dev_code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthError {
    InvalidInput(String),
    InvalidRecoveryKey(String),
    Rejected(String),
    Network(String),
    Keyring(String),
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput(msg)
            | Self::InvalidRecoveryKey(msg)
            | Self::Rejected(msg)
            | Self::Network(msg) => write!(f, "{msg}"),
            Self::Keyring(msg) => write!(f, "keyring: {msg}"),
        }
    }
}

impl std::error::Error for AuthError {}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StartCodeRequest<'a> {
    email: &'a str,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartCodeResponse {
    #[serde(default)]
    expires_in_seconds: Option<u64>,
    #[serde(default)]
    dev_code: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VerifyCodeRequest<'a> {
    email: &'a str,
    code: &'a str,
    device_name: &'a str,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VerifyCodeResponse {
    token: String,
    user_id: String,
    email: String,
    device_id: String,
}

#[derive(Deserialize)]
struct ErrorBody {
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    message: Option<String>,
}

async fn off_runtime<T: Send + 'static>(
    store: &Arc<dyn CredentialStore>,
    call: impl FnOnce(&dyn CredentialStore) -> Result<T, StoreError> + Send + 'static,
) -> Result<T, AuthError> {
    let store = Arc::clone(store);
    tokio::task::spawn_blocking(move || call(store.as_ref()))
        .await
        .map_err(|e| AuthError::Keyring(e.to_string()))?
        .map_err(|e| AuthError::Keyring(e.0))
}

fn extract_error_message(status: reqwest::StatusCode, body: &str) -> String {
    if let Ok(parsed) = serde_json::from_str::<ErrorBody>(body)
        && let Some(msg) = parsed.error.or(parsed.message)
        && !msg.trim().is_empty()
    {
        return msg.trim().to_string();
    }
    let trimmed = body.trim();
    if !trimmed.is_empty() && trimmed.len() <= 200 {
        return trimmed.to_string();
    }
    format!("Request failed ({status})")
}

pub struct RelayAuth {
    config: Config,
    http: reqwest::Client,
    store: Arc<dyn CredentialStore>,
    held: Mutex<Option<Credentials>>,
}

impl RelayAuth {
    pub fn new(config: Config, http: reqwest::Client, store: Arc<dyn CredentialStore>) -> Self {
        Self {
            config,
            http,
            store,
            held: Mutex::new(None),
        }
    }

    pub fn credentials(&self) -> Option<Credentials> {
        self.held.lock().expect("auth lock").clone()
    }

    pub fn user_id(&self) -> Option<String> {
        self.held
            .lock()
            .expect("auth lock")
            .as_ref()
            .map(|c| c.user_id.clone())
    }

    pub fn email(&self) -> Option<String> {
        self.held
            .lock()
            .expect("auth lock")
            .as_ref()
            .map(|c| c.email.clone())
    }

    pub fn recovery_key(&self) -> Option<String> {
        self.held
            .lock()
            .expect("auth lock")
            .as_ref()
            .map(|c| c.recovery_key.clone())
    }

    /// Loads saved credentials from the keyring (if any) into memory.
    pub async fn restore(&self) -> Result<Option<Credentials>, AuthError> {
        let loaded = off_runtime(&self.store, |s| s.load()).await?;
        if let Some(ref creds) = loaded {
            MasterKey::from_recovery_key(&creds.recovery_key)
                .map_err(|e| AuthError::InvalidRecoveryKey(e.to_string()))?;
        }
        *self.held.lock().expect("auth lock") = loaded.clone();
        Ok(loaded)
    }

    /// Requests a 6-digit email verification code via `POST {relay_url}/v1/auth/start`.
    pub async fn start_code(&self, email: &str) -> Result<StartCodeResult, AuthError> {
        let email = email.trim();
        if email.is_empty() || !email.contains('@') {
            return Err(AuthError::InvalidInput(
                "Enter a valid email address".to_string(),
            ));
        }

        let url = format!("{}/v1/auth/start", self.config.relay_url);
        let resp = self
            .http
            .post(&url)
            .json(&StartCodeRequest { email })
            .send()
            .await
            .map_err(|e| AuthError::Network(format!("Couldn't reach relay: {e}")))?;

        let status = resp.status();
        let body = resp
            .text()
            .await
            .map_err(|e| AuthError::Network(format!("Failed reading relay response: {e}")))?;

        if status.is_success() {
            let parsed: StartCodeResponse = serde_json::from_str(&body).map_err(|e| {
                AuthError::Network(format!("Unexpected auth/start response: {e}"))
            })?;
            return Ok(StartCodeResult {
                expires_in_seconds: parsed.expires_in_seconds.unwrap_or(600),
                dev_code: parsed.dev_code,
            });
        }

        let msg = extract_error_message(status, &body);
        if status.is_client_error() {
            Err(AuthError::Rejected(msg))
        } else {
            Err(AuthError::Network(msg))
        }
    }

    /// Verifies the 6-digit code via `POST {relay_url}/v1/auth/verify`, validates or generates
    /// the client-side E2EE Recovery Key, and saves `{ token, user_id, email, device_id, recovery_key }`
    /// to the keyring.
    pub async fn verify_code(
        &self,
        email: &str,
        code: &str,
        optional_recovery_key: Option<&str>,
    ) -> Result<Credentials, AuthError> {
        let email = email.trim();
        if email.is_empty() || !email.contains('@') {
            return Err(AuthError::InvalidInput(
                "Enter a valid email address".to_string(),
            ));
        }
        let code_clean: String = code.chars().filter(|c| !c.is_ascii_whitespace()).collect();
        if code_clean.is_empty() {
            return Err(AuthError::InvalidInput(
                "Enter the 6-digit passcode from your email".to_string(),
            ));
        }

        // Validate recovery key locally BEFORE consuming the one-time passcode on the relay.
        let recovery_key = match optional_recovery_key
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw) => {
                let master = MasterKey::from_recovery_key(raw)
                    .map_err(|e| AuthError::InvalidRecoveryKey(e.to_string()))?;
                master.to_recovery_key()
            }
            None => generate_recovery_key(),
        };

        let url = format!("{}/v1/auth/verify", self.config.relay_url);
        let resp = self
            .http
            .post(&url)
            .json(&VerifyCodeRequest {
                email,
                code: &code_clean,
                device_name: "desktop",
            })
            .send()
            .await
            .map_err(|e| AuthError::Network(format!("Couldn't reach relay: {e}")))?;

        let status = resp.status();
        let body = resp
            .text()
            .await
            .map_err(|e| AuthError::Network(format!("Failed reading relay response: {e}")))?;

        if !status.is_success() {
            let msg = extract_error_message(status, &body);
            return if status.is_client_error() {
                Err(AuthError::Rejected(msg))
            } else {
                Err(AuthError::Network(msg))
            };
        }

        let verified: VerifyCodeResponse = serde_json::from_str(&body)
            .map_err(|e| AuthError::Network(format!("Unexpected auth/verify response: {e}")))?;

        let creds = Credentials {
            token: verified.token,
            user_id: verified.user_id,
            email: verified.email,
            device_id: verified.device_id,
            recovery_key,
        };
        let to_save = creds.clone();
        off_runtime(&self.store, move |s| s.save(&to_save)).await?;
        *self.held.lock().expect("auth lock") = Some(creds.clone());
        Ok(creds)
    }

    /// Best-effort `POST /v1/auth/revoke` followed by clearing the keyring.
    /// Never deletes local encrypted `events-*.db`.
    pub async fn sign_out(&self) -> Result<(), AuthError> {
        let current = {
            let held = self.held.lock().expect("auth lock").clone();
            match held {
                Some(c) => Some(c),
                None => off_runtime(&self.store, |s| s.load()).await.ok().flatten(),
            }
        };
        if let Some(creds) = current {
            let url = format!("{}/v1/auth/revoke", self.config.relay_url);
            let _ = self
                .http
                .post(&url)
                .bearer_auth(&creds.token)
                .timeout(REVOKE_TIMEOUT)
                .json(&serde_json::json!({}))
                .send()
                .await;
        }
        self.clear_credentials().await
    }

    /// Clears in-memory and keyring credentials without revoking remotely (e.g., on HTTP 401).
    pub async fn clear_credentials(&self) -> Result<(), AuthError> {
        *self.held.lock().expect("auth lock") = None;
        off_runtime(&self.store, |s| s.clear()).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::store::MemoryStore;
    use std::path::PathBuf;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;

    async fn spawn_mock_auth_server<F, Fut>(handler: F) -> String
    where
        F: Fn(String, String, String) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = (u16, String)> + Send,
    {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handler = Arc::new(handler);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let handler = Arc::clone(&handler);
                tokio::spawn(async move {
                    let mut reader = BufReader::new(&mut stream);
                    let mut request_line = String::new();
                    if reader.read_line(&mut request_line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let mut content_len = 0usize;
                    let mut auth_header = String::new();
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
                            break;
                        }
                        let trimmed = line.trim_end();
                        if trimmed.is_empty() {
                            break;
                        }
                        if let Some((k, v)) = trimmed.split_once(':') {
                            if k.eq_ignore_ascii_case("content-length") {
                                content_len = v.trim().parse().unwrap_or(0);
                            } else if k.eq_ignore_ascii_case("authorization") {
                                auth_header = v.trim().to_string();
                            }
                        }
                    }
                    let mut body_bytes = vec![0u8; content_len];
                    if content_len > 0 {
                        let _ = reader.read_exact(&mut body_bytes).await;
                    }
                    let body = String::from_utf8_lossy(&body_bytes).to_string();
                    let (status, resp_body) = handler(request_line, auth_header, body).await;
                    let reply = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    let _ = stream.write_all(reply.as_bytes()).await;
                });
            }
        });
        format!("http://{addr}")
    }

    fn auth_for(url: String, store: Arc<dyn CredentialStore>) -> RelayAuth {
        let cfg = Config {
            relay_url: url,
            data_dir: PathBuf::from("/tmp/taskrx-auth-test"),
        };
        RelayAuth::new(cfg, reqwest::Client::new(), store)
    }

    #[tokio::test]
    async fn start_verify_restore_and_sign_out_round_trip() {
        let revoked = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_verify = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
        let revoked_c = Arc::clone(&revoked);
        let seen_c = Arc::clone(&seen_verify);

        let url = spawn_mock_auth_server(move |req_line, auth, body| {
            let revoked = Arc::clone(&revoked_c);
            let seen = Arc::clone(&seen_c);
            async move {
                if req_line.starts_with("POST /v1/auth/start ") {
                    (200, r#"{"ok":true,"expiresInSeconds":600,"devCode":"654321"}"#.into())
                } else if req_line.starts_with("POST /v1/auth/verify ") {
                    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
                    seen.lock().unwrap().push(v);
                    (
                        200,
                        r#"{"token":"trx_tok1","userId":"usr_1","email":"a@b.com","deviceId":"dev_d1"}"#
                            .into(),
                    )
                } else if req_line.starts_with("POST /v1/auth/revoke ") {
                    revoked.lock().unwrap().push(auth);
                    (200, r#"{"ok":true}"#.into())
                } else {
                    (404, r#"{"error":"not found"}"#.into())
                }
            }
        })
        .await;

        let store = Arc::new(MemoryStore::default());
        let auth = auth_for(url.clone(), store.clone());

        let start = auth.start_code(" a@b.com ").await.unwrap();
        assert_eq!(start.expires_in_seconds, 600);
        assert_eq!(start.dev_code.as_deref(), Some("654321"));

        // Invalid recovery key fails BEFORE hitting /v1/auth/verify.
        let bad = auth
            .verify_code("a@b.com", "654321", Some("TRXK-INVALID"))
            .await
            .unwrap_err();
        assert!(matches!(bad, AuthError::InvalidRecoveryKey(_)));
        assert!(seen_verify.lock().unwrap().is_empty());

        // Blank recovery key generates a fresh valid TRXK key.
        let creds = auth.verify_code("a@b.com", "654 321", None).await.unwrap();
        assert_eq!(creds.user_id, "usr_1");
        assert_eq!(creds.device_id, "dev_d1");
        assert!(MasterKey::from_recovery_key(&creds.recovery_key).is_ok());
        assert_eq!(
            seen_verify.lock().unwrap()[0],
            serde_json::json!({"email":"a@b.com","code":"654321","deviceName":"desktop"})
        );

        // Fresh RelayAuth instance restores saved session from store.
        let auth2 = auth_for(url, store.clone());
        let restored = auth2.restore().await.unwrap().unwrap();
        assert_eq!(restored, creds);
        assert_eq!(auth2.user_id().as_deref(), Some("usr_1"));

        // Sign out revokes bearer token and clears store.
        auth2.sign_out().await.unwrap();
        assert_eq!(
            revoked.lock().unwrap().as_slice(),
            &["Bearer trx_tok1".to_string()]
        );
        assert_eq!(store.load().unwrap(), None);
        assert_eq!(auth2.user_id(), None);
    }

    #[tokio::test]
    async fn verify_with_existing_recovery_key_normalizes_and_keeps_it() {
        let url = spawn_mock_auth_server(|req_line, _, _| async move {
            if req_line.starts_with("POST /v1/auth/verify ") {
                (
                    200,
                    r#"{"token":"trx_t2","userId":"usr_2","email":"x@y.com","deviceId":"dev_2"}"#
                        .into(),
                )
            } else {
                (400, r#"{"error":"bad"}"#.into())
            }
        })
        .await;

        let store = Arc::new(MemoryStore::default());
        let auth = auth_for(url, store);
        let canonical = generate_recovery_key();
        let messy = canonical.to_lowercase().replace('-', " ");
        let creds = auth
            .verify_code("x@y.com", "111222", Some(&messy))
            .await
            .unwrap();
        assert_eq!(creds.recovery_key, canonical);
    }

    #[tokio::test]
    async fn sign_out_succeeds_even_when_relay_is_offline() {
        let store = Arc::new(MemoryStore::default());
        store
            .save(&Credentials {
                token: "trx_t".into(),
                user_id: "u".into(),
                email: "u@e.com".into(),
                device_id: "d".into(),
                recovery_key: generate_recovery_key(),
            })
            .unwrap();
        // Port 1 is unreachable immediately.
        let auth = auth_for("http://127.0.0.1:1".into(), store.clone());
        auth.restore().await.unwrap();
        auth.sign_out().await.unwrap();
        assert_eq!(store.load().unwrap(), None);
    }
}

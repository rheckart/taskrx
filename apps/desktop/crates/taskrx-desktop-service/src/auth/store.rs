//! Where the Relay session credentials and Recovery Key are kept between runs:
//! the Secret Service keyring (`service: "taskrx-desktop"`, `account: "relay-session"`).
//! Every Secret Service call blocks on D-Bus, so callers run it off the async runtime.

use std::fmt;
use std::sync::{Arc, Mutex, Once};

use keyring_core::{Entry, Error};
use serde::{Deserialize, Serialize};

const SERVICE: &str = "taskrx-desktop";
const ACCOUNT: &str = "relay-session";

/// Persisted Relay session + client-side E2EE Recovery Key.
/// Secrets (`token`, `recovery_key`) are redacted in `Debug`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credentials {
    pub token: String,
    pub user_id: String,
    pub email: String,
    pub device_id: String,
    pub recovery_key: String,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("token", &"[REDACTED]")
            .field("user_id", &self.user_id)
            .field("email", &self.email)
            .field("device_id", &self.device_id)
            .field("recovery_key", &"[REDACTED]")
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError(pub String);

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "keyring: {}", self.0)
    }
}

pub trait CredentialStore: Send + Sync {
    fn load_raw(&self) -> Result<Option<String>, StoreError>;
    fn save_raw(&self, value: &str) -> Result<(), StoreError>;
    fn clear(&self) -> Result<(), StoreError>;

    fn load(&self) -> Result<Option<Credentials>, StoreError> {
        let Some(raw) = self.load_raw()? else {
            return Ok(None);
        };
        let creds: Credentials = serde_json::from_str(&raw)
            .map_err(|e| StoreError(format!("invalid stored credentials JSON: {e}")))?;
        Ok(Some(creds))
    }

    fn save(&self, credentials: &Credentials) -> Result<(), StoreError> {
        let json = serde_json::to_string(credentials)
            .map_err(|e| StoreError(format!("failed to serialize credentials: {e}")))?;
        self.save_raw(&json)
    }
}

pub struct KeyringStore {
    entry: Entry,
}

static DEFAULT_STORE: Once = Once::new();

impl KeyringStore {
    pub fn open() -> Result<Arc<KeyringStore>, StoreError> {
        let mut failed = None;
        DEFAULT_STORE.call_once(|| match zbus_secret_service_keyring_store::Store::new() {
            Ok(store) => keyring_core::set_default_store(store),
            Err(e) => failed = Some(e.to_string()),
        });
        if let Some(why) = failed {
            return Err(StoreError(why));
        }
        let entry = Entry::new(SERVICE, ACCOUNT).map_err(|e| StoreError(e.to_string()))?;
        Ok(Arc::new(KeyringStore { entry }))
    }
}

impl CredentialStore for KeyringStore {
    fn load_raw(&self) -> Result<Option<String>, StoreError> {
        match self.entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(Error::NoEntry) => Ok(None),
            Err(e) => Err(StoreError(e.to_string())),
        }
    }

    fn save_raw(&self, value: &str) -> Result<(), StoreError> {
        self.entry
            .set_password(value)
            .map_err(|e| StoreError(e.to_string()))
    }

    fn clear(&self) -> Result<(), StoreError> {
        match self.entry.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(e) => Err(StoreError(e.to_string())),
        }
    }
}

/// In-memory store for tests and headless environments without Secret Service.
#[derive(Default)]
pub struct MemoryStore(Mutex<Option<String>>);

impl CredentialStore for MemoryStore {
    fn load_raw(&self) -> Result<Option<String>, StoreError> {
        Ok(self.0.lock().expect("store lock").clone())
    }

    fn save_raw(&self, value: &str) -> Result<(), StoreError> {
        *self.0.lock().expect("store lock") = Some(value.to_string());
        Ok(())
    }

    fn clear(&self) -> Result<(), StoreError> {
        *self.0.lock().expect("store lock") = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_round_trips_exact_json_fields_and_redacts_debug() {
        let store = MemoryStore::default();
        assert_eq!(store.load().unwrap(), None);

        let creds = Credentials {
            token: "trx_secret_token".into(),
            user_id: "usr_123".into(),
            email: "user@example.com".into(),
            device_id: "dev_abc".into(),
            recovery_key: "TRXK-SECRET-KEY".into(),
        };
        store.save(&creds).unwrap();

        let raw = store.load_raw().unwrap().unwrap();
        let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(v["token"], "trx_secret_token");
        assert_eq!(v["user_id"], "usr_123");
        assert_eq!(v["email"], "user@example.com");
        assert_eq!(v["device_id"], "dev_abc");
        assert_eq!(v["recovery_key"], "TRXK-SECRET-KEY");

        assert_eq!(store.load().unwrap(), Some(creds.clone()));
        let dbg = format!("{creds:?}");
        assert!(!dbg.contains("trx_secret_token"));
        assert!(!dbg.contains("TRXK-SECRET-KEY"));
        assert!(dbg.contains("usr_123"));

        store.clear().unwrap();
        assert_eq!(store.load().unwrap(), None);
    }
}

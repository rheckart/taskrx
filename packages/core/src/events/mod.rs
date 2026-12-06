//! Encrypted SQLite WAL + HLC event store and deterministic CRDT projection.
//!
//! All domain events are encrypted client-side with ChaCha20-Poly1305 (`e2ee_v1`) or
//! ephemeral X25519 sealed notice envelopes (`sealed_notice_v1`), ordered via Hybrid Logical
//! Clocks (`Hlc`), and projected deterministically across devices.

pub mod crypto;
pub mod hlc;
pub mod model;
pub mod projection;
pub mod store;

use std::fmt;

pub use crypto::{
    EVENT_KIND_E2EE_V1, EVENT_KIND_SEALED_NOTICE_V1, MasterKey, generate_recovery_key,
    mailbox_pubkey_for_recovery_key, open_envelope, seal_notice_envelope, validate_recovery_key,
};
pub use hlc::{Hlc, HlcClock};
pub use model::{
    DomainEvent, ImportReport, IngestReport, LegacyInstance, LegacyNotice, LegacyReminder,
    LegacySnapshot, LegacyWatchSource, PatchField, PushAck, ReminderEventPatch, WireEvent,
};
pub use projection::ProjectionState;
pub use store::EventStore;

/// Errors returned by the E2EE HLC event engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventError {
    InvalidArgument(String),
    InvalidRecoveryKey(String),
    Crypto(String),
    Json(String),
    Sqlite(String),
    NotFound(String),
    InvalidState(String),
}

impl fmt::Display for EventError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArgument(detail)
            | Self::InvalidRecoveryKey(detail)
            | Self::Crypto(detail)
            | Self::Json(detail)
            | Self::Sqlite(detail)
            | Self::NotFound(detail)
            | Self::InvalidState(detail) => write!(f, "{detail}"),
        }
    }
}

impl std::error::Error for EventError {}

impl From<rusqlite::Error> for EventError {
    fn from(err: rusqlite::Error) -> Self {
        Self::Sqlite(err.to_string())
    }
}

impl From<serde_json::Error> for EventError {
    fn from(err: serde_json::Error) -> Self {
        Self::Json(err.to_string())
    }
}

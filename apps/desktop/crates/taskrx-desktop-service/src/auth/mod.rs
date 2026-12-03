//! Signing in via Relay email verification codes and storing session + Recovery Key in the
//! Secret Service keyring.

pub mod session;
pub mod store;

pub use session::{AuthError, RelayAuth, StartCodeResult};
pub use store::{CredentialStore, Credentials, KeyringStore, MemoryStore, StoreError};

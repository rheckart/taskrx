//! End-to-end encryption primitives: Recovery Key, HKDF subkeys, ChaCha20-Poly1305 AEAD,
//! and ephemeral X25519 sealed notice envelopes.

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, Nonce};
use data_encoding::BASE32_NOPAD;
use hkdf::Hkdf;
use rand_core::{OsRng, RngCore};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use x25519_dalek::{EphemeralSecret, PublicKey, StaticSecret};

use super::EventError;
use super::hlc::Hlc;
use super::model::{DomainEvent, WireEvent};

pub const EVENT_KIND_E2EE_V1: &str = "e2ee_v1";
pub const EVENT_KIND_SEALED_NOTICE_V1: &str = "sealed_notice_v1";

const RECOVERY_KEY_PREFIX: &str = "TRXK";
const INFO_EVENTS_AEAD: &[u8] = b"taskrx-e2ee-v1-events";
const INFO_MAILBOX_X25519: &[u8] = b"taskrx-e2ee-v1-mailbox-x25519";
const INFO_SEALED_NOTICE: &[u8] = b"taskrx-e2ee-v1-sealed-notice";

const AEAD_NONCE_LEN: usize = 12;
const X25519_KEY_LEN: usize = 32;
const SEALED_NONCE_LEN: usize = X25519_KEY_LEN + AEAD_NONCE_LEN;

/// 256-bit root master secret held only on the user's devices.
#[derive(Clone, PartialEq, Eq)]
pub struct MasterKey(pub [u8; 32]);

impl fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MasterKey([REDACTED])")
    }
}

impl Drop for MasterKey {
    fn drop(&mut self) {
        self.0.fill(0);
        std::hint::black_box(&self.0);
    }
}

impl MasterKey {
    /// Generates a fresh 256-bit master key using the OS CSPRNG.
    pub fn generate() -> Self {
        let mut bytes = [0u8; 32];
        OsRng.fill_bytes(&mut bytes);
        Self(bytes)
    }

    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Formats the key as `TRXK-XXXX-...` (Base32 of 32-byte key + 2-byte SHA-256 checksum).
    pub fn to_recovery_key(&self) -> String {
        let checksum = Sha256::digest(self.0);
        let mut payload = [0u8; 34];
        payload[..32].copy_from_slice(&self.0);
        payload[32] = checksum[0];
        payload[33] = checksum[1];
        let encoded = BASE32_NOPAD.encode(&payload);

        let mut out = String::from(RECOVERY_KEY_PREFIX);
        for chunk in encoded.as_bytes().chunks(4) {
            out.push('-');
            out.push_str(
                std::str::from_utf8(chunk).expect("Base32 output is always valid ASCII"),
            );
        }
        out
    }

    /// Parses a recovery key (`TRXK-XXXX-...`), tolerant of case, whitespace, and hyphens.
    pub fn from_recovery_key(input: &str) -> Result<Self, EventError> {
        let cleaned: String = input
            .chars()
            .filter(|c| !c.is_ascii_whitespace() && *c != '-')
            .map(|c| c.to_ascii_uppercase())
            .collect();

        let body = cleaned
            .strip_prefix(RECOVERY_KEY_PREFIX)
            .ok_or_else(|| {
                EventError::InvalidRecoveryKey(
                    "Recovery key must start with TRXK prefix".to_string(),
                )
            })?;

        let decoded = BASE32_NOPAD.decode(body.as_bytes()).map_err(|e| {
            EventError::InvalidRecoveryKey(format!("Invalid recovery key Base32 encoding: {e}"))
        })?;

        if decoded.len() != 34 {
            return Err(EventError::InvalidRecoveryKey(format!(
                "Invalid recovery key byte length: expected 34, got {}",
                decoded.len()
            )));
        }

        let expected = Sha256::digest(&decoded[..32]);
        let diff = (decoded[32] ^ expected[0]) | (decoded[33] ^ expected[1]);
        if diff != 0 {
            return Err(EventError::InvalidRecoveryKey(
                "Recovery key checksum mismatch".to_string(),
            ));
        }

        let mut key = [0u8; 32];
        key.copy_from_slice(&decoded[..32]);
        Ok(Self(key))
    }

    /// Derives the 256-bit ChaCha20-Poly1305 subkey for `e2ee_v1` event envelopes.
    pub fn event_aead_key(&self) -> [u8; 32] {
        let hk = Hkdf::<Sha256>::new(None, &self.0);
        let mut okm = [0u8; 32];
        hk.expand(INFO_EVENTS_AEAD, &mut okm)
            .expect("32-byte HKDF-SHA256 output is always valid");
        okm
    }

    /// Derives the static X25519 secret key used to open `sealed_notice_v1` envelopes.
    pub fn mailbox_x25519_secret(&self) -> StaticSecret {
        let hk = Hkdf::<Sha256>::new(None, &self.0);
        let mut okm = [0u8; 32];
        hk.expand(INFO_MAILBOX_X25519, &mut okm)
            .expect("32-byte HKDF-SHA256 output is always valid");
        StaticSecret::from(okm)
    }

    /// Returns the base64-encoded 32-byte X25519 public key for sealed notice intake.
    pub fn mailbox_pubkey_base64(&self) -> String {
        let sk = self.mailbox_x25519_secret();
        let pk = PublicKey::from(&sk);
        BASE64.encode(pk.as_bytes())
    }

    /// Encrypts `event` into a `WireEvent` (`kind = "e2ee_v1"`).
    pub fn encrypt_event(
        &self,
        event_id: &str,
        hlc: &Hlc,
        event: &DomainEvent,
    ) -> Result<WireEvent, EventError> {
        if matches!(event, DomainEvent::Unknown) {
            return Err(EventError::InvalidState(
                "Cannot emit Unknown domain event".to_string(),
            ));
        }
        let plaintext = serde_json::to_vec(event)?;
        let aad = event_aad(event_id, hlc.wall_ms, hlc.counter, &hlc.device_id);
        let mut nonce_bytes = [0u8; AEAD_NONCE_LEN];
        OsRng.fill_bytes(&mut nonce_bytes);

        let key = self.event_aead_key();
        let cipher = ChaCha20Poly1305::new((&key).into());
        let nonce = Nonce::from_slice(&nonce_bytes);
        let ciphertext = cipher
            .encrypt(
                nonce,
                Payload {
                    msg: &plaintext,
                    aad: &aad,
                },
            )
            .map_err(|_| EventError::Crypto("ChaCha20-Poly1305 encryption failed".to_string()))?;

        Ok(WireEvent {
            event_id: event_id.to_string(),
            hlc_wall_ms: hlc.wall_ms,
            hlc_counter: hlc.counter,
            device_id: hlc.device_id.clone(),
            server_seq: None,
            kind: EVENT_KIND_E2EE_V1.to_string(),
            nonce: BASE64.encode(nonce_bytes),
            ciphertext: BASE64.encode(ciphertext),
        })
    }
}

/// Generates a new random recovery key (`TRXK-XXXX-...`).
pub fn generate_recovery_key() -> String {
    MasterKey::generate().to_recovery_key()
}

/// Returns true if `raw` is a well-formed, checksum-valid recovery key.
pub fn validate_recovery_key(raw: &str) -> bool {
    MasterKey::from_recovery_key(raw).is_ok()
}

/// Derives the base64 X25519 mailbox public key for a recovery key.
pub fn mailbox_pubkey_for_recovery_key(raw: &str) -> Result<String, EventError> {
    Ok(MasterKey::from_recovery_key(raw)?.mailbox_pubkey_base64())
}

/// Canonical AAD binding event identity and HLC metadata to the ciphertext.
pub fn event_aad(event_id: &str, hlc_wall_ms: i64, hlc_counter: u32, device_id: &str) -> Vec<u8> {
    format!("{event_id}|{hlc_wall_ms}|{hlc_counter}|{device_id}").into_bytes()
}

fn sealed_notice_aead_key(
    shared_secret: &[u8; 32],
    eph_pk: &[u8; 32],
    recipient_pk: &[u8; 32],
) -> [u8; 32] {
    let mut salt = [0u8; 64];
    salt[..32].copy_from_slice(eph_pk);
    salt[32..].copy_from_slice(recipient_pk);
    let hk = Hkdf::<Sha256>::new(Some(&salt), shared_secret);
    let mut okm = [0u8; 32];
    hk.expand(INFO_SEALED_NOTICE, &mut okm)
        .expect("32-byte HKDF-SHA256 output is always valid");
    okm
}

/// Seals a `DomainEvent` (for example an email-derived notice) to a user's X25519 mailbox
/// public key (`kind = "sealed_notice_v1"`, `nonce = base64(eph_pk[32] || aead_nonce[12])`).
pub fn seal_notice_envelope(
    recipient_pubkey_b64: &str,
    event_id: &str,
    hlc: &Hlc,
    event: &DomainEvent,
) -> Result<WireEvent, EventError> {
    if matches!(event, DomainEvent::Unknown) {
        return Err(EventError::InvalidState(
            "Cannot emit Unknown domain event".to_string(),
        ));
    }
    let pk_bytes = BASE64
        .decode(recipient_pubkey_b64.trim())
        .map_err(|e| EventError::Crypto(format!("Invalid recipient mailbox pubkey base64: {e}")))?;
    let recipient_arr: [u8; X25519_KEY_LEN] = pk_bytes.try_into().map_err(|_| {
        EventError::Crypto("Recipient mailbox pubkey must be 32 bytes".to_string())
    })?;
    let recipient_pk = PublicKey::from(recipient_arr);

    let eph_sk = EphemeralSecret::random_from_rng(OsRng);
    let eph_pk = PublicKey::from(&eph_sk);
    let shared = eph_sk.diffie_hellman(&recipient_pk);
    let aead_key = sealed_notice_aead_key(shared.as_bytes(), eph_pk.as_bytes(), recipient_pk.as_bytes());

    let mut aead_nonce = [0u8; AEAD_NONCE_LEN];
    OsRng.fill_bytes(&mut aead_nonce);

    let plaintext = serde_json::to_vec(event)?;
    let aad = event_aad(event_id, hlc.wall_ms, hlc.counter, &hlc.device_id);
    let cipher = ChaCha20Poly1305::new((&aead_key).into());
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&aead_nonce),
            Payload {
                msg: &plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| EventError::Crypto("Sealed notice encryption failed".to_string()))?;

    let mut combined_nonce = [0u8; SEALED_NONCE_LEN];
    combined_nonce[..X25519_KEY_LEN].copy_from_slice(eph_pk.as_bytes());
    combined_nonce[X25519_KEY_LEN..].copy_from_slice(&aead_nonce);

    Ok(WireEvent {
        event_id: event_id.to_string(),
        hlc_wall_ms: hlc.wall_ms,
        hlc_counter: hlc.counter,
        device_id: hlc.device_id.clone(),
        server_seq: None,
        kind: EVENT_KIND_SEALED_NOTICE_V1.to_string(),
        nonce: BASE64.encode(combined_nonce),
        ciphertext: BASE64.encode(ciphertext),
    })
}

/// Decrypts and authenticates an `e2ee_v1` or `sealed_notice_v1` envelope using `master_key`.
pub fn open_envelope(master_key: &MasterKey, wire: &WireEvent) -> Result<DomainEvent, EventError> {
    let nonce_bytes = BASE64
        .decode(wire.nonce.trim())
        .map_err(|e| EventError::Crypto(format!("Invalid envelope nonce base64: {e}")))?;
    let ciphertext_bytes = BASE64
        .decode(wire.ciphertext.trim())
        .map_err(|e| EventError::Crypto(format!("Invalid envelope ciphertext base64: {e}")))?;
    let aad = event_aad(
        &wire.event_id,
        wire.hlc_wall_ms,
        wire.hlc_counter,
        &wire.device_id,
    );

    let plaintext = match wire.kind.as_str() {
        EVENT_KIND_E2EE_V1 => {
            if nonce_bytes.len() != AEAD_NONCE_LEN {
                return Err(EventError::Crypto(format!(
                    "Invalid e2ee_v1 nonce length: expected {AEAD_NONCE_LEN}, got {}",
                    nonce_bytes.len()
                )));
            }
            let key = master_key.event_aead_key();
            let cipher = ChaCha20Poly1305::new((&key).into());
            cipher
                .decrypt(
                    Nonce::from_slice(&nonce_bytes),
                    Payload {
                        msg: &ciphertext_bytes,
                        aad: &aad,
                    },
                )
                .map_err(|_| {
                    EventError::Crypto("e2ee_v1 authentication or decryption failed".to_string())
                })?
        }
        EVENT_KIND_SEALED_NOTICE_V1 => {
            if nonce_bytes.len() != SEALED_NONCE_LEN {
                return Err(EventError::Crypto(format!(
                    "Invalid sealed_notice_v1 nonce length: expected {SEALED_NONCE_LEN}, got {}",
                    nonce_bytes.len()
                )));
            }
            let eph_arr: [u8; X25519_KEY_LEN] = nonce_bytes[..X25519_KEY_LEN]
                .try_into()
                .expect("checked length 44");
            let eph_pk = PublicKey::from(eph_arr);
            let my_sk = master_key.mailbox_x25519_secret();
            let my_pk = PublicKey::from(&my_sk);
            let shared = my_sk.diffie_hellman(&eph_pk);
            let aead_key =
                sealed_notice_aead_key(shared.as_bytes(), eph_pk.as_bytes(), my_pk.as_bytes());
            let cipher = ChaCha20Poly1305::new((&aead_key).into());
            cipher
                .decrypt(
                    Nonce::from_slice(&nonce_bytes[X25519_KEY_LEN..]),
                    Payload {
                        msg: &ciphertext_bytes,
                        aad: &aad,
                    },
                )
                .map_err(|_| {
                    EventError::Crypto(
                        "sealed_notice_v1 authentication or decryption failed".to_string(),
                    )
                })?
        }
        other => {
            return Err(EventError::Crypto(format!(
                "Unsupported envelope kind: {other}"
            )));
        }
    };

    match serde_json::from_slice::<DomainEvent>(&plaintext) {
        Ok(event) => Ok(event),
        Err(strict_err) if wire.kind == EVENT_KIND_E2EE_V1 => {
            decode_e2ee_forward_compat(&plaintext, strict_err)
        }
        Err(strict_err) => Err(EventError::Json(strict_err.to_string())),
    }
}

const KNOWN_DOMAIN_EVENT_TYPES: &[&str] = &[
    "reminderCreated",
    "reminderFieldUpdated",
    "supplySet",
    "occurrenceAnswered",
    "occurrenceReopened",
    "noticeRecorded",
    "noticeResolved",
    "noticeDeleted",
    "watchedSourceUpserted",
    "watchedSourceDeleted",
    "localUserAdopted",
    "profileUpserted",
    "profileArchived",
    "spacingRuleUpserted",
    "spacingRuleDeleted",
    "planUpserted",
    "planDeleted",
    "templateUpserted",
    "templateDeleted",
];

const KNOWN_SCHEDULE_TYPES: &[&str] = &[
    "daily",
    "interval",
    "weekly",
    "monthly",
    "once",
    "none",
    "asNeeded",
    "cycle",
    "phased",
];

fn replace_unknown_schedule_with_none(schedule_slot: &mut Value) -> bool {
    let Some(sched_type) = schedule_slot
        .as_object()
        .and_then(|o| o.get("type"))
        .and_then(Value::as_str)
    else {
        return false;
    };
    if KNOWN_SCHEDULE_TYPES.contains(&sched_type) {
        return false;
    }
    *schedule_slot = json!({ "type": "none" });
    true
}

fn decode_e2ee_forward_compat(
    plaintext: &[u8],
    strict_err: serde_json::Error,
) -> Result<DomainEvent, EventError> {
    let Ok(mut val) = serde_json::from_slice::<Value>(plaintext) else {
        return Err(EventError::Json(strict_err.to_string()));
    };
    let Some(obj) = val.as_object_mut() else {
        return Err(EventError::Json(strict_err.to_string()));
    };
    let Some(event_type) = obj.get("type").and_then(Value::as_str) else {
        return Err(EventError::Json(strict_err.to_string()));
    };
    if !KNOWN_DOMAIN_EVENT_TYPES.contains(&event_type) {
        return Ok(DomainEvent::Unknown);
    }
    let replaced = match event_type {
        "reminderCreated" => obj
            .get_mut("schedule")
            .is_some_and(replace_unknown_schedule_with_none),
        "reminderFieldUpdated" => obj
            .get_mut("patch")
            .and_then(Value::as_object_mut)
            .and_then(|p| p.get_mut("schedule"))
            .is_some_and(replace_unknown_schedule_with_none),
        "templateUpserted" => obj
            .get_mut("schedule")
            .is_some_and(replace_unknown_schedule_with_none),
        _ => false,
    };
    if replaced {
        serde_json::from_value::<DomainEvent>(val).map_err(|e| EventError::Json(e.to_string()))
    } else {
        Err(EventError::Json(strict_err.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_notice_v1_rejects_unknown_event_types_while_e2ee_v1_accepts_them() {
        let key = MasterKey::generate();
        let pub_b64 = key.mailbox_pubkey_base64();
        let pk_bytes = BASE64.decode(pub_b64).unwrap();
        let recipient_arr: [u8; 32] = pk_bytes.try_into().unwrap();
        let recipient_pk = PublicKey::from(recipient_arr);

        let eph_sk = EphemeralSecret::random_from_rng(OsRng);
        let eph_pk = PublicKey::from(&eph_sk);
        let shared = eph_sk.diffie_hellman(&recipient_pk);
        let aead_key =
            sealed_notice_aead_key(shared.as_bytes(), eph_pk.as_bytes(), recipient_pk.as_bytes());
        let nonce_bytes = [9u8; AEAD_NONCE_LEN];
        let hlc = Hlc {
            wall_ms: 5_000,
            counter: 0,
            device_id: "relay".into(),
        };
        let aad = event_aad("evt-s-unk", hlc.wall_ms, hlc.counter, &hlc.device_id);
        let ct = ChaCha20Poly1305::new((&aead_key).into())
            .encrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: br#"{"type":"profileCreated","profileId":"p1"}"#,
                    aad: &aad,
                },
            )
            .unwrap();
        let mut combined = [0u8; SEALED_NONCE_LEN];
        combined[..X25519_KEY_LEN].copy_from_slice(eph_pk.as_bytes());
        combined[X25519_KEY_LEN..].copy_from_slice(&nonce_bytes);
        let sealed_unknown = WireEvent {
            event_id: "evt-s-unk".into(),
            hlc_wall_ms: hlc.wall_ms,
            hlc_counter: hlc.counter,
            device_id: hlc.device_id,
            server_seq: None,
            kind: EVENT_KIND_SEALED_NOTICE_V1.into(),
            nonce: BASE64.encode(combined),
            ciphertext: BASE64.encode(ct),
        };
        assert!(matches!(
            open_envelope(&key, &sealed_unknown),
            Err(EventError::Json(_))
        ));
    }
}

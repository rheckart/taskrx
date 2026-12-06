//! SQLite WAL persistence for users, auth challenges, revocable device sessions,
//! opaque encrypted event envelopes, watched email senders, and mailbox poller state.

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use taskrx_core::events::{PushAck, WireEvent};
use uuid::Uuid;

use crate::{CHALLENGE_MAX_ATTEMPTS, RelayError};

const MIGRATED_USER_NAMESPACE: Uuid = Uuid::from_u128(0x9a41_3e80_7c22_4d9a_b112_5c8f_4409_1d02);

const SCHEMA_SQL: &str = "
CREATE TABLE IF NOT EXISTS users (
    user_id        TEXT PRIMARY KEY,
    email          TEXT NOT NULL UNIQUE,
    mailbox_pubkey TEXT,
    created_at     INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS auth_challenges (
    email      TEXT PRIMARY KEY,
    code_hash  TEXT NOT NULL,
    expires_at INTEGER NOT NULL,
    attempts   INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS sessions (
    session_id   TEXT PRIMARY KEY,
    user_id      TEXT NOT NULL REFERENCES users(user_id) ON DELETE CASCADE,
    device_id    TEXT NOT NULL,
    device_name  TEXT,
    token_hash   TEXT NOT NULL UNIQUE,
    created_at   INTEGER NOT NULL,
    last_seen_at INTEGER NOT NULL,
    revoked_at   INTEGER
);
CREATE INDEX IF NOT EXISTS idx_sessions_user ON sessions(user_id);
CREATE INDEX IF NOT EXISTS idx_sessions_user_device ON sessions(user_id, device_id);

CREATE TABLE IF NOT EXISTS events (
    user_id     TEXT NOT NULL REFERENCES users(user_id) ON DELETE CASCADE,
    server_seq  INTEGER NOT NULL,
    event_id    TEXT NOT NULL,
    hlc_wall_ms INTEGER NOT NULL,
    hlc_counter INTEGER NOT NULL,
    device_id   TEXT NOT NULL,
    kind        TEXT NOT NULL,
    nonce       TEXT NOT NULL,
    ciphertext  TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    PRIMARY KEY (user_id, server_seq),
    UNIQUE (user_id, event_id)
);
CREATE INDEX IF NOT EXISTS idx_events_user_seq ON events(user_id, server_seq);

CREATE TABLE IF NOT EXISTS mailbox_watch_senders (
    user_id TEXT NOT NULL REFERENCES users(user_id) ON DELETE CASCADE,
    email   TEXT NOT NULL,
    PRIMARY KEY (user_id, email)
);
CREATE INDEX IF NOT EXISTS idx_mailbox_watch_email ON mailbox_watch_senders(email);

CREATE TABLE IF NOT EXISTS mailbox_state (
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    cursor     INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS mailbox_seen_emails (
    user_id     TEXT NOT NULL REFERENCES users(user_id) ON DELETE CASCADE,
    external_id TEXT NOT NULL,
    seen_at     INTEGER NOT NULL,
    PRIMARY KEY (user_id, external_id)
);
";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRecord {
    pub session_id: String,
    pub user_id: String,
    pub email: String,
    pub device_id: String,
    pub has_mailbox_pubkey: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedSession {
    pub user_id: String,
    pub email: String,
    pub device_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyOutcome {
    Verified(VerifiedSession),
    InvalidOrExpired,
    InvalidCode,
    TooManyAttempts,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InsertedEvents {
    pub acks: Vec<PushAck>,
    pub inserted: Vec<WireEvent>,
    pub latest_seq: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventsPage {
    pub events: Vec<WireEvent>,
    pub latest_seq: i64,
    pub has_more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedSender {
    pub user_id: String,
    pub email: String,
    pub mailbox_pubkey: String,
}

/// Thread-safe SQLite WAL persistence handle for the relay server.
#[derive(Clone)]
pub struct RelayDb {
    conn: Arc<Mutex<Connection>>,
}

impl RelayDb {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, RelayError> {
        let path_ref = path.as_ref();
        if let Some(parent) = path_ref.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path_ref)?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self, RelayError> {
        let conn = Connection::open_in_memory()?;
        Self::init(conn)
    }

    fn init(conn: Connection) -> Result<Self, RelayError> {
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA busy_timeout = 5000;
            PRAGMA foreign_keys = ON;
            ",
        )?;
        conn.execute_batch(SCHEMA_SQL)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    fn lock(&self) -> Result<MutexGuard<'_, Connection>, RelayError> {
        self.conn
            .lock()
            .map_err(|_| RelayError::Internal("SQLite connection mutex poisoned".to_string()))
    }

    /// Inserts or replaces the active login challenge for `email`.
    pub fn upsert_challenge(
        &self,
        email: &str,
        code_hash: &str,
        expires_at: i64,
        now_ms: i64,
    ) -> Result<(), RelayError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO auth_challenges (email, code_hash, expires_at, attempts, created_at)
             VALUES (?1, ?2, ?3, 0, ?4)
             ON CONFLICT(email) DO UPDATE SET
                 code_hash = excluded.code_hash,
                 expires_at = excluded.expires_at,
                 attempts = 0,
                 created_at = excluded.created_at",
            params![email, code_hash, expires_at, now_ms],
        )?;
        Ok(())
    }

    /// Atomically verifies `code_hash` against `auth_challenges`, enforces TTL and max attempts,
    /// upserts the user row, and creates a revocable device session.
    pub fn verify_challenge_and_create_session(
        &self,
        email: &str,
        code_hash: &str,
        device_name: Option<&str>,
        device_id_override: Option<&str>,
        token_hash: &str,
        now_ms: i64,
    ) -> Result<VerifyOutcome, RelayError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let row: Option<(String, i64, i64)> = tx
            .query_row(
                "SELECT code_hash, expires_at, attempts FROM auth_challenges WHERE email = ?1",
                params![email],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;

        let Some((stored_hash, expires_at, attempts)) = row else {
            return Ok(VerifyOutcome::InvalidOrExpired);
        };

        if now_ms > expires_at {
            tx.execute("DELETE FROM auth_challenges WHERE email = ?1", params![email])?;
            tx.commit()?;
            return Ok(VerifyOutcome::InvalidOrExpired);
        }

        if attempts >= CHALLENGE_MAX_ATTEMPTS {
            return Ok(VerifyOutcome::TooManyAttempts);
        }

        if !ct_eq_bytes(stored_hash.as_bytes(), code_hash.as_bytes()) {
            tx.execute(
                "UPDATE auth_challenges SET attempts = attempts + 1 WHERE email = ?1",
                params![email],
            )?;
            tx.commit()?;
            return Ok(VerifyOutcome::InvalidCode);
        }

        tx.execute("DELETE FROM auth_challenges WHERE email = ?1", params![email])?;

        let user_id: String = match tx
            .query_row(
                "SELECT user_id FROM users WHERE email = ?1",
                params![email],
                |r| r.get(0),
            )
            .optional()?
        {
            Some(existing) => existing,
            None => {
                let id = format!("usr_{}", Uuid::new_v4());
                tx.execute(
                    "INSERT INTO users (user_id, email, mailbox_pubkey, created_at, updated_at)
                     VALUES (?1, ?2, NULL, ?3, ?3)",
                    params![id, email, now_ms],
                )?;
                id
            }
        };

        let device_id = device_id_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("dev_{}", Uuid::new_v4()));

        let clean_name = device_name.map(str::trim).filter(|s| !s.is_empty());
        let session_id = Uuid::new_v4().to_string();

        tx.execute(
            "INSERT INTO sessions
             (session_id, user_id, device_id, device_name, token_hash, created_at, last_seen_at, revoked_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, NULL)",
            params![session_id, user_id, device_id, clean_name, token_hash, now_ms],
        )?;

        tx.commit()?;
        Ok(VerifyOutcome::Verified(VerifiedSession {
            user_id,
            email: email.to_string(),
            device_id,
        }))
    }

    /// Resolves an active (non-revoked) session by SHA-256 token hash.
    pub fn authenticate_token(
        &self,
        token_hash: &str,
        now_ms: i64,
    ) -> Result<Option<SessionRecord>, RelayError> {
        let conn = self.lock()?;
        let row: Option<(String, String, String, String, Option<String>, i64)> = conn
            .query_row(
                "SELECT s.session_id, s.user_id, u.email, s.device_id, u.mailbox_pubkey, s.last_seen_at
                 FROM sessions s
                 JOIN users u ON u.user_id = s.user_id
                 WHERE s.token_hash = ?1 AND s.revoked_at IS NULL",
                params![token_hash],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .optional()?;

        let Some((session_id, user_id, email, device_id, mailbox_pubkey, last_seen_at)) = row else {
            return Ok(None);
        };

        if now_ms.saturating_sub(last_seen_at) >= 60_000 {
            let _ = conn.execute(
                "UPDATE sessions SET last_seen_at = ?1 WHERE session_id = ?2",
                params![now_ms, session_id],
            );
        }

        Ok(Some(SessionRecord {
            session_id,
            user_id,
            email,
            device_id,
            has_mailbox_pubkey: mailbox_pubkey.is_some(),
        }))
    }

    /// Revokes either the specified `device_id` for `user_id` or `current_session_id`.
    pub fn revoke_session(
        &self,
        user_id: &str,
        current_session_id: &str,
        target_device_id: Option<&str>,
        now_ms: i64,
    ) -> Result<(), RelayError> {
        let conn = self.lock()?;
        if let Some(device_id) = target_device_id.map(str::trim).filter(|s| !s.is_empty()) {
            conn.execute(
                "UPDATE sessions
                 SET revoked_at = ?1
                 WHERE user_id = ?2 AND device_id = ?3 AND revoked_at IS NULL",
                params![now_ms, user_id, device_id],
            )?;
        } else {
            conn.execute(
                "UPDATE sessions
                 SET revoked_at = ?1
                 WHERE session_id = ?2 AND revoked_at IS NULL",
                params![now_ms, current_session_id],
            )?;
        }
        Ok(())
    }

    /// Idempotently inserts opaque encrypted `WireEvent`s for `user_id` with monotonic `server_seq`.
    pub fn append_events(
        &self,
        user_id: &str,
        events: Vec<WireEvent>,
        now_ms: i64,
    ) -> Result<InsertedEvents, RelayError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let res = insert_events_tx(&tx, user_id, events, now_ms)?;
        tx.commit()?;
        Ok(res)
    }

    /// Reads encrypted events for `user_id` strictly after `after`, ordered `server_seq ASC`.
    pub fn get_events_after(
        &self,
        user_id: &str,
        after: i64,
        limit: usize,
    ) -> Result<EventsPage, RelayError> {
        let conn = self.lock()?;
        let latest_seq: i64 = conn.query_row(
            "SELECT COALESCE(MAX(server_seq), 0) FROM events WHERE user_id = ?1",
            params![user_id],
            |r| r.get(0),
        )?;

        let fetch_limit = i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX);
        let mut stmt = conn.prepare(
            "SELECT event_id, hlc_wall_ms, hlc_counter, device_id, server_seq, kind, nonce, ciphertext
             FROM events
             WHERE user_id = ?1 AND server_seq > ?2
             ORDER BY server_seq ASC
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![user_id, after, fetch_limit], row_to_wire_event)?;
        let mut events = Vec::new();
        for row in rows {
            events.push(row?);
        }
        let has_more = events.len() > limit;
        if has_more {
            events.truncate(limit);
        }
        Ok(EventsPage {
            events,
            latest_seq,
            has_more,
        })
    }

    /// Updates a user's X25519 mailbox public key and replaces their watched email senders.
    pub fn update_mailbox_config(
        &self,
        user_id: &str,
        mailbox_pubkey: &str,
        watched_emails: &[String],
        now_ms: i64,
    ) -> Result<(), RelayError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let updated = tx.execute(
            "UPDATE users SET mailbox_pubkey = ?1, updated_at = ?2 WHERE user_id = ?3",
            params![mailbox_pubkey, now_ms, user_id],
        )?;
        if updated == 0 {
            return Err(RelayError::Unauthorized("User not found".to_string()));
        }

        tx.execute(
            "DELETE FROM mailbox_watch_senders WHERE user_id = ?1",
            params![user_id],
        )?;
        for email in watched_emails {
            tx.execute(
                "INSERT OR IGNORE INTO mailbox_watch_senders (user_id, email) VALUES (?1, ?2)",
                params![user_id, email],
            )?;
        }

        tx.commit()?;
        Ok(())
    }

    pub fn get_mailbox_cursor(&self) -> Result<Option<i64>, RelayError> {
        let conn = self.lock()?;
        conn.query_row(
            "SELECT cursor FROM mailbox_state WHERE id = 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(RelayError::from)
    }

    pub fn set_mailbox_cursor(&self, cursor: i64, now_ms: i64) -> Result<(), RelayError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO mailbox_state (id, cursor, updated_at)
             VALUES (1, ?1, ?2)
             ON CONFLICT(id) DO UPDATE SET
                 cursor = excluded.cursor,
                 updated_at = excluded.updated_at",
            params![cursor, now_ms],
        )?;
        Ok(())
    }

    pub fn advance_mailbox_cursor_if_newer(
        &self,
        cursor: i64,
        now_ms: i64,
    ) -> Result<(), RelayError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO mailbox_state (id, cursor, updated_at)
             VALUES (1, ?1, ?2)
             ON CONFLICT(id) DO UPDATE SET
                 cursor = MAX(mailbox_state.cursor, excluded.cursor),
                 updated_at = excluded.updated_at",
            params![cursor, now_ms],
        )?;
        Ok(())
    }

    /// Lists all watched email senders joined with users who have registered a `mailbox_pubkey`.
    pub fn list_watched_senders_with_pubkey(&self) -> Result<Vec<WatchedSender>, RelayError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT m.user_id, m.email, u.mailbox_pubkey
             FROM mailbox_watch_senders m
             JOIN users u ON u.user_id = m.user_id
             WHERE u.mailbox_pubkey IS NOT NULL AND u.mailbox_pubkey != ''
             ORDER BY m.rowid ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(WatchedSender {
                user_id: r.get(0)?,
                email: r.get(1)?,
                mailbox_pubkey: r.get(2)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Atomically checks `mailbox_seen_emails`, records `(user_id, external_id)`, and appends the
    /// sealed `WireEvent` with a monotonic `server_seq`. Returns `None` if already seen.
    pub fn store_sealed_notice_if_unseen(
        &self,
        user_id: &str,
        external_id: &str,
        wire: WireEvent,
        now_ms: i64,
    ) -> Result<Option<WireEvent>, RelayError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let seen: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM mailbox_seen_emails WHERE user_id = ?1 AND external_id = ?2",
                params![user_id, external_id],
                |r| r.get(0),
            )
            .optional()?;
        if seen.is_some() {
            return Ok(None);
        }

        let res = insert_events_tx(&tx, user_id, vec![wire], now_ms)?;
        tx.execute(
            "INSERT OR IGNORE INTO mailbox_seen_emails (user_id, external_id, seen_at)
             VALUES (?1, ?2, ?3)",
            params![user_id, external_id, now_ms],
        )?;
        tx.commit()?;
        Ok(res.inserted.into_iter().next())
    }

    /// Upserts a user for migration, returning the resolved `user_id`.
    pub fn upsert_migrated_user(
        &self,
        preferred_user_id: Option<&str>,
        email: &str,
        mailbox_pubkey: &str,
        now_ms: i64,
    ) -> Result<String, RelayError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let existing_by_email: Option<String> = tx
            .query_row(
                "SELECT user_id FROM users WHERE email = ?1",
                params![email],
                |r| r.get(0),
            )
            .optional()?;

        let target_user_id = match preferred_user_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(explicit) => {
                if let Some(existing_id) = existing_by_email
                    && existing_id != explicit
                {
                    return Err(RelayError::BadRequest(format!(
                        "Email {email} already belongs to user_id '{existing_id}', cannot migrate as '{explicit}'"
                    )));
                }
                let existing_email_for_id: Option<String> = tx
                    .query_row(
                        "SELECT email FROM users WHERE user_id = ?1",
                        params![explicit],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(other_email) = existing_email_for_id
                    && other_email != email
                {
                    return Err(RelayError::BadRequest(format!(
                        "user_id '{explicit}' already belongs to '{other_email}', cannot migrate as '{email}'"
                    )));
                }
                explicit.to_string()
            }
            None => existing_by_email.unwrap_or_else(|| {
                format!(
                    "usr_{}",
                    Uuid::new_v5(&MIGRATED_USER_NAMESPACE, email.as_bytes())
                )
            }),
        };

        tx.execute(
            "INSERT INTO users (user_id, email, mailbox_pubkey, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?4)
             ON CONFLICT(user_id) DO UPDATE SET
                 mailbox_pubkey = excluded.mailbox_pubkey,
                 updated_at = excluded.updated_at",
            params![target_user_id, email, mailbox_pubkey, now_ms],
        )?;

        tx.commit()?;
        Ok(target_user_id)
    }

    /// Inserts migrated email watch senders without erasing existing senders.
    pub fn add_watched_emails(&self, user_id: &str, emails: &[String]) -> Result<usize, RelayError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut added = 0usize;
        for email in emails {
            let changed = tx.execute(
                "INSERT OR IGNORE INTO mailbox_watch_senders (user_id, email) VALUES (?1, ?2)",
                params![user_id, email],
            )?;
            added += changed;
        }
        tx.commit()?;
        Ok(added)
    }

    /// Helper used by tests and diagnostics to list a user's watched email addresses.
    pub fn list_user_watched_emails(&self, user_id: &str) -> Result<Vec<String>, RelayError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT email FROM mailbox_watch_senders WHERE user_id = ?1 ORDER BY rowid ASC",
        )?;
        let rows = stmt.query_map(params![user_id], |r| r.get(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Helper used by tests and diagnostics to read a user's mailbox pubkey.
    pub fn get_user_mailbox_pubkey(&self, user_id: &str) -> Result<Option<String>, RelayError> {
        let conn = self.lock()?;
        conn.query_row(
            "SELECT mailbox_pubkey FROM users WHERE user_id = ?1",
            params![user_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(RelayError::from)
    }
}

fn insert_events_tx(
    tx: &rusqlite::Transaction<'_>,
    user_id: &str,
    events: Vec<WireEvent>,
    now_ms: i64,
) -> Result<InsertedEvents, RelayError> {
    let mut latest_seq: i64 = tx.query_row(
        "SELECT COALESCE(MAX(server_seq), 0) FROM events WHERE user_id = ?1",
        params![user_id],
        |r| r.get(0),
    )?;

    let mut acks = Vec::with_capacity(events.len());
    let mut inserted = Vec::new();
    let mut seen_batch = HashSet::new();

    for ev in events {
        if let Some(existing_seq) = tx
            .query_row(
                "SELECT server_seq FROM events WHERE user_id = ?1 AND event_id = ?2",
                params![user_id, ev.event_id],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
        {
            acks.push(PushAck {
                event_id: ev.event_id,
                server_seq: Some(existing_seq),
            });
            continue;
        }
        if !seen_batch.insert(ev.event_id.clone()) {
            continue;
        }

        let next_seq = latest_seq + 1;
        let changed = tx.execute(
            "INSERT OR IGNORE INTO events
             (user_id, server_seq, event_id, hlc_wall_ms, hlc_counter, device_id, kind, nonce, ciphertext, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                user_id,
                next_seq,
                ev.event_id,
                ev.hlc_wall_ms,
                i64::from(ev.hlc_counter),
                ev.device_id,
                ev.kind,
                ev.nonce,
                ev.ciphertext,
                now_ms,
            ],
        )?;
        if changed == 1 {
            latest_seq = next_seq;
            let mut stored = ev;
            stored.server_seq = Some(next_seq);
            acks.push(PushAck {
                event_id: stored.event_id.clone(),
                server_seq: Some(next_seq),
            });
            inserted.push(stored);
        } else {
            let existing_seq: i64 = tx.query_row(
                "SELECT server_seq FROM events WHERE user_id = ?1 AND event_id = ?2",
                params![user_id, ev.event_id],
                |r| r.get(0),
            )?;
            acks.push(PushAck {
                event_id: ev.event_id,
                server_seq: Some(existing_seq),
            });
        }
    }

    Ok(InsertedEvents {
        acks,
        inserted,
        latest_seq,
    })
}

fn row_to_wire_event(row: &rusqlite::Row<'_>) -> rusqlite::Result<WireEvent> {
    let counter_i64: i64 = row.get(2)?;
    let counter = u32::try_from(counter_i64).map_err(|_| {
        rusqlite::Error::FromSqlConversionFailure(
            2,
            rusqlite::types::Type::Integer,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid hlc_counter {counter_i64}"),
            )),
        )
    })?;
    Ok(WireEvent {
        event_id: row.get(0)?,
        hlc_wall_ms: row.get(1)?,
        hlc_counter: counter,
        device_id: row.get(3)?,
        server_seq: row.get(4)?,
        kind: row.get(5)?,
        nonce: row.get(6)?,
        ciphertext: row.get(7)?,
    })
}

fn ct_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    std::hint::black_box(diff) == 0
}

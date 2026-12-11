//! Thread-safe encrypted SQLite WAL event store with HLC clock and CRDT projection.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;

use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

use crate::domain::{
    DEFAULT_PROFILE_ID, InstanceStatus, Notice, NoticeResolution, OccurrenceOverride, Plan,
    PlanStep, PlanStepOffset, Profile, Reminder, ReminderInstance, ReminderKind, SpacingRule,
    WatchedSource, allows_instance_transition, instance_transition_problem, normalize_profile_id,
    with_override,
};
use crate::plan::{PlanProposal, PlanProposedChange, validate_plan};
use crate::template::{Template, clean_opt_string, clean_tags, validate_template};

use super::EventError;
use super::crypto::{EVENT_KIND_SEALED_NOTICE_V1, MasterKey, open_envelope};
use super::hlc::{Hlc, HlcClock};
use super::model::{
    DomainEvent, ImportReport, IngestReport, LegacySnapshot, PushAck, ReminderEventPatch,
    WireEvent,
};
use super::projection::ProjectionState;

const META_KEY_LAST_SERVER_SEQ: &str = "last_server_seq";
const META_KEY_HLC_WALL_MS: &str = "hlc_last_wall_ms";
const META_KEY_HLC_COUNTER: &str = "hlc_last_counter";
const META_KEY_MAILBOX_PUBKEY: &str = "mailbox_pubkey";

/// Fixed UUIDv5 namespace for deterministic legacy snapshot imports (100% idempotent).
const LEGACY_IMPORT_NAMESPACE: Uuid = Uuid::from_u128(0x6b2f_4c19_8a3d_4e7b_9c51_2d8f_0a14_7e33);

fn legacy_event_id(tag: &str, entity_id: &str) -> String {
    Uuid::new_v5(
        &LEGACY_IMPORT_NAMESPACE,
        format!("{tag}:{entity_id}").as_bytes(),
    )
    .to_string()
}

struct StoreInner {
    conn: Connection,
    master_key: MasterKey,
    clock: HlcClock,
    projection: ProjectionState,
}

/// Parameters for [`EventStore::answer_occurrence`].
#[derive(Debug, Clone)]
pub struct AnswerOccurrenceInput {
    pub instance_id: String,
    pub reminder_id: String,
    pub user_id: String,
    pub reminder_kind: ReminderKind,
    pub scheduled_time: i64,
    pub status: InstanceStatus,
    pub completed_at: Option<i64>,
    pub snoozed_until: Option<i64>,
    pub snooze_count_delta: i32,
    pub notes: Option<String>,
    pub units_consumed: Option<f64>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Thread-safe encrypted SQLite WAL HLC event store.
pub struct EventStore {
    inner: Mutex<StoreInner>,
}

impl EventStore {
    /// Opens (or creates) a SQLite WAL event store at `path`.
    pub fn open(
        path: impl AsRef<Path>,
        master_key: MasterKey,
        device_id: impl Into<String>,
    ) -> Result<Self, EventError> {
        let path_ref = path.as_ref();
        if let Some(parent) = path_ref.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| EventError::Sqlite(format!("Failed to create DB directory: {e}")))?;
        }
        let conn = Connection::open(path_ref)?;
        Self::init_with_connection(conn, master_key, device_id.into())
    }

    /// Opens an ephemeral in-memory SQLite event store (useful for tests).
    pub fn open_in_memory(
        master_key: MasterKey,
        device_id: impl Into<String>,
    ) -> Result<Self, EventError> {
        let conn = Connection::open_in_memory()?;
        Self::init_with_connection(conn, master_key, device_id.into())
    }

    fn init_with_connection(
        conn: Connection,
        master_key: MasterKey,
        device_id: String,
    ) -> Result<Self, EventError> {
        // Validate device_id early.
        let _ = HlcClock::new(device_id.clone())?;

        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA busy_timeout = 5000;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS events (
                event_id    TEXT PRIMARY KEY,
                hlc_wall_ms INTEGER NOT NULL,
                hlc_counter INTEGER NOT NULL,
                device_id   TEXT NOT NULL,
                server_seq  INTEGER,
                kind        TEXT NOT NULL,
                nonce       TEXT NOT NULL,
                ciphertext  TEXT NOT NULL,
                pushed      INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_events_hlc
                ON events(hlc_wall_ms, hlc_counter, device_id, event_id);
            CREATE INDEX IF NOT EXISTS idx_events_pushed
                ON events(pushed, hlc_wall_ms, hlc_counter, event_id);
            CREATE INDEX IF NOT EXISTS idx_events_server_seq
                ON events(server_seq);

            CREATE TABLE IF NOT EXISTS meta (
                key   TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            ",
        )?;

        let expected_pubkey = master_key.mailbox_pubkey_base64();
        if let Some(stored_pubkey) = meta_get_conn(&conn, META_KEY_MAILBOX_PUBKEY)? {
            if stored_pubkey != expected_pubkey {
                return Err(EventError::Crypto(
                    "EventStore master key does not match existing database".to_string(),
                ));
            }
        } else {
            meta_set_conn(&conn, META_KEY_MAILBOX_PUBKEY, &expected_pubkey)?;
        }

        let mut projection = ProjectionState::new();
        let mut max_hlc_mark: Option<(i64, u32)> = None;

        {
            let mut stmt = conn.prepare(
                "SELECT event_id, hlc_wall_ms, hlc_counter, device_id, server_seq, kind, nonce, ciphertext
                 FROM events
                 ORDER BY hlc_wall_ms ASC, hlc_counter ASC, device_id ASC, event_id ASC",
            )?;
            let rows = stmt.query_map([], row_to_wire_event)?;
            for row_res in rows {
                let wire = row_res?;
                let domain_event = open_envelope(&master_key, &wire)?;
                let hlc = wire.hlc();
                max_hlc_mark = max_mark(max_hlc_mark, Some((hlc.wall_ms, hlc.counter)));
                projection.apply(hlc, wire.event_id, domain_event);
            }
        }

        let persisted_mark = read_persisted_hlc_mark(&conn)?;
        let initial_mark = max_mark(max_hlc_mark, persisted_mark);
        let clock = HlcClock::from_state(device_id, initial_mark)?;

        Ok(Self {
            inner: Mutex::new(StoreInner {
                conn,
                master_key,
                clock,
                projection,
            }),
        })
    }

    fn lock_inner(&self) -> Result<std::sync::MutexGuard<'_, StoreInner>, EventError> {
        self.inner
            .lock()
            .map_err(|_| EventError::InvalidState("EventStore mutex poisoned".to_string()))
    }

    pub fn mailbox_pubkey_base64(&self) -> Result<String, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner.master_key.mailbox_pubkey_base64())
    }

    /// Encrypts, signs (AEAD), persists locally as unpushed, and projects one `DomainEvent`.
    pub fn append_local(&self, event: DomainEvent, now_ms: i64) -> Result<WireEvent, EventError> {
        let mut batch = self.append_local_batch(vec![event], now_ms)?;
        batch
            .pop()
            .ok_or_else(|| EventError::InvalidState("Missing appended event".to_string()))
    }

    /// Atomically appends a batch of local events in one SQLite transaction.
    pub fn append_local_batch(
        &self,
        events: Vec<DomainEvent>,
        now_ms: i64,
    ) -> Result<Vec<WireEvent>, EventError> {
        if events.is_empty() {
            return Ok(Vec::new());
        }
        if events.iter().any(|e| matches!(e, DomainEvent::Unknown)) {
            return Err(EventError::InvalidState(
                "Cannot emit Unknown domain event".to_string(),
            ));
        }
        let mut inner = self.lock_inner()?;
        let StoreInner {
            conn,
            master_key,
            clock,
            projection,
        } = &mut *inner;

        let mut next_clock = clock.clone();
        let mut staged: Vec<(WireEvent, Hlc, DomainEvent)> = Vec::with_capacity(events.len());
        for event in events {
            let event_id = Uuid::new_v4().to_string();
            let hlc = next_clock.tick(now_ms);
            let wire = master_key.encrypt_event(&event_id, &hlc, &event)?;
            staged.push((wire, hlc, event));
        }

        let tx = conn.transaction()?;
        for (wire, _, _) in &staged {
            insert_event_tx(&tx, wire, false)?;
        }
        write_persisted_hlc_mark(&tx, next_clock.last_state())?;
        tx.commit()?;

        *clock = next_clock;
        let mut out = Vec::with_capacity(staged.len());
        for (wire, hlc, domain_event) in staged {
            projection.apply(hlc, wire.event_id.clone(), domain_event);
            out.push(wire);
        }
        Ok(out)
    }

    /// Validates the local domain lifecycle transition and appends an `OccurrenceAnswered` event.
    pub fn answer_occurrence(
        &self,
        input: AnswerOccurrenceInput,
        now_ms: i64,
    ) -> Result<WireEvent, EventError> {
        let mut inner = self.lock_inner()?;
        let StoreInner {
            conn,
            master_key,
            clock,
            projection,
        } = &mut *inner;

        let current_status = projection.get_instance(&input.instance_id).map(|i| i.status);
        if !allows_instance_transition(current_status, input.status) {
            let reason = current_status
                .and_then(|from| instance_transition_problem(from, input.status))
                .unwrap_or_else(|| "Illegal Reminder Instance transition".to_string());
            return Err(EventError::InvalidState(reason));
        }

        let units_consumed = if input.status == InstanceStatus::Completed {
            input.units_consumed.filter(|u| u.is_finite() && *u > 0.0)
        } else {
            None
        };

        let event = DomainEvent::OccurrenceAnswered {
            instance_id: input.instance_id,
            reminder_id: input.reminder_id,
            user_id: input.user_id,
            reminder_kind: input.reminder_kind,
            scheduled_time: input.scheduled_time,
            status: input.status,
            completed_at: input.completed_at,
            snoozed_until: input.snoozed_until,
            snooze_count_delta: input.snooze_count_delta,
            notes: input.notes,
            units_consumed,
            created_at: input.created_at,
            updated_at: input.updated_at,
        };

        let mut next_clock = clock.clone();
        let event_id = Uuid::new_v4().to_string();
        let hlc = next_clock.tick(now_ms);
        let wire = master_key.encrypt_event(&event_id, &hlc, &event)?;

        let tx = conn.transaction()?;
        insert_event_tx(&tx, &wire, false)?;
        write_persisted_hlc_mark(&tx, next_clock.last_state())?;
        tx.commit()?;

        *clock = next_clock;
        projection.apply(hlc, event_id, event);
        Ok(wire)
    }

    /// Atomically appends an `OccurrenceReopened` event superseding all currently active answers
    /// for `instance_id`.
    pub fn reopen_occurrence(
        &self,
        instance_id: &str,
        updated_at: i64,
        now_ms: i64,
    ) -> Result<WireEvent, EventError> {
        let mut inner = self.lock_inner()?;
        let StoreInner {
            conn,
            master_key,
            clock,
            projection,
        } = &mut *inner;

        let instance = projection.get_instance(instance_id).ok_or_else(|| {
            EventError::NotFound(format!("Instance not found: {instance_id}"))
        })?;
        if !allows_instance_transition(Some(instance.status), InstanceStatus::Pending) {
            let reason = instance_transition_problem(instance.status, InstanceStatus::Pending)
                .unwrap_or_else(|| "Illegal Reminder Instance transition".to_string());
            return Err(EventError::InvalidState(reason));
        }
        let supersedes = projection.active_answer_event_ids(instance_id);
        let event = DomainEvent::OccurrenceReopened {
            instance_id: instance.id,
            reminder_id: instance.reminder_id,
            scheduled_time: instance.scheduled_time,
            supersedes,
            updated_at,
        };

        let mut next_clock = clock.clone();
        let event_id = Uuid::new_v4().to_string();
        let hlc = next_clock.tick(now_ms);
        let wire = master_key.encrypt_event(&event_id, &hlc, &event)?;

        let tx = conn.transaction()?;
        insert_event_tx(&tx, &wire, false)?;
        write_persisted_hlc_mark(&tx, next_clock.last_state())?;
        tx.commit()?;

        *clock = next_clock;
        projection.apply(hlc, event_id, event);
        Ok(wire)
    }

    /// Validates, decrypts, deduplicates, stores, and projects remote `WireEvent`s.
    pub fn ingest_remote(&self, wire_events: &[WireEvent]) -> Result<IngestReport, EventError> {
        let mut report = IngestReport::default();
        if wire_events.is_empty() {
            return Ok(report);
        }

        let mut inner = self.lock_inner()?;
        let StoreInner {
            conn,
            master_key,
            clock,
            projection,
        } = &mut *inner;

        let mut validated: Vec<(&WireEvent, Hlc, DomainEvent)> =
            Vec::with_capacity(wire_events.len());
        for wire in wire_events {
            if wire.event_id.trim().is_empty() || wire.device_id.trim().is_empty() {
                report.rejected += 1;
                continue;
            }
            let Ok(domain_event) = open_envelope(master_key, wire) else {
                report.rejected += 1;
                continue;
            };
            // Sealed notice envelopes may only introduce external notices (never alter reminders or doses).
            if wire.kind == EVENT_KIND_SEALED_NOTICE_V1
                && !matches!(domain_event, DomainEvent::NoticeRecorded { .. })
            {
                report.rejected += 1;
                continue;
            }
            if let Some(seq) = wire.server_seq {
                report.highest_server_seq =
                    Some(report.highest_server_seq.map_or(seq, |prev| prev.max(seq)));
            }
            validated.push((wire, wire.hlc(), domain_event));
        }

        if validated.is_empty() {
            return Ok(report);
        }

        let mut next_clock = clock.clone();
        let mut newly_applied: Vec<(Hlc, String, DomainEvent)> = Vec::new();
        let mut seen_in_batch: HashSet<&str> = HashSet::new();

        let tx = conn.transaction()?;
        for (wire, hlc, domain_event) in validated {
            if !seen_in_batch.insert(wire.event_id.as_str()) {
                report.duplicates += 1;
                continue;
            }
            let exists: Option<i64> = tx
                .query_row(
                    "SELECT 1 FROM events WHERE event_id = ?1",
                    params![wire.event_id],
                    |row| row.get(0),
                )
                .optional()?;

            if exists.is_some() {
                if let Some(seq) = wire.server_seq {
                    tx.execute(
                        "UPDATE events
                         SET pushed = 1, server_seq = COALESCE(server_seq, ?2)
                         WHERE event_id = ?1",
                        params![wire.event_id, seq],
                    )?;
                }
                report.duplicates += 1;
            } else {
                insert_event_tx(&tx, wire, true)?;
                next_clock.observe(&hlc);
                report.accepted += 1;
                newly_applied.push((hlc, wire.event_id.clone(), domain_event));
            }
        }
        write_persisted_hlc_mark(&tx, next_clock.last_state())?;
        tx.commit()?;

        *clock = next_clock;
        for (hlc, event_id, domain_event) in newly_applied {
            projection.apply(hlc, event_id, domain_event);
        }
        Ok(report)
    }

    /// Returns all unpushed local events ordered by `(hlc_wall_ms, hlc_counter, device_id, event_id)`.
    pub fn pending_events(&self) -> Result<Vec<WireEvent>, EventError> {
        let inner = self.lock_inner()?;
        let mut stmt = inner.conn.prepare(
            "SELECT event_id, hlc_wall_ms, hlc_counter, device_id, server_seq, kind, nonce, ciphertext
             FROM events
             WHERE pushed = 0
             ORDER BY hlc_wall_ms ASC, hlc_counter ASC, device_id ASC, event_id ASC",
        )?;
        let rows = stmt.query_map([], row_to_wire_event)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn pending_count(&self) -> Result<usize, EventError> {
        let inner = self.lock_inner()?;
        let count: i64 =
            inner
                .conn
                .query_row("SELECT COUNT(*) FROM events WHERE pushed = 0", [], |row| {
                    row.get(0)
                })?;
        Ok(usize::try_from(count).unwrap_or(0))
    }

    /// Marks acknowledged events as pushed and optionally records their assigned `server_seq`.
    pub fn mark_pushed(&self, acks: &[PushAck]) -> Result<usize, EventError> {
        if acks.is_empty() {
            return Ok(0);
        }
        let mut inner = self.lock_inner()?;
        let tx = inner.conn.transaction()?;
        let mut updated = 0usize;
        for ack in acks {
            let changed = tx.execute(
                "UPDATE events
                 SET pushed = 1, server_seq = COALESCE(?2, server_seq)
                 WHERE event_id = ?1",
                params![ack.event_id, ack.server_seq],
            )?;
            updated += changed;
        }
        tx.commit()?;
        Ok(updated)
    }

    pub fn last_server_seq(&self) -> Result<Option<i64>, EventError> {
        let Some(raw) = self.meta_get(META_KEY_LAST_SERVER_SEQ)? else {
            return Ok(None);
        };
        let seq = raw.parse::<i64>().map_err(|e| {
            EventError::InvalidState(format!("Corrupt last_server_seq metadata '{raw}': {e}"))
        })?;
        Ok(Some(seq))
    }

    pub fn set_last_server_seq(&self, seq: i64) -> Result<(), EventError> {
        self.meta_set(META_KEY_LAST_SERVER_SEQ, &seq.to_string())
    }

    pub fn meta_get(&self, key: &str) -> Result<Option<String>, EventError> {
        let inner = self.lock_inner()?;
        meta_get_conn(&inner.conn, key)
    }

    pub fn meta_set(&self, key: &str, value: &str) -> Result<(), EventError> {
        let inner = self.lock_inner()?;
        meta_set_conn(&inner.conn, key, value)
    }

    /// Idempotently imports legacy Room / Convex snapshot rows using deterministic UUIDv5
    /// `event_id`s, ordering `OccurrenceAnswered` BEFORE `SupplySet` so historical doses never
    /// double-deduct `pills_remaining`.
    pub fn import_legacy_snapshot(
        &self,
        snapshot: &LegacySnapshot,
        now_ms: i64,
    ) -> Result<ImportReport, EventError> {
        #[derive(Clone, Copy)]
        enum EntityCountKind {
            Reminder,
            Instance,
            Supply,
            Notice,
            WatchSource,
        }

        let mut candidates: Vec<(String, EntityCountKind, DomainEvent)> = Vec::new();

        let mut reminders = snapshot.reminders.clone();
        reminders.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));
        for r in &reminders {
            candidates.push((
                legacy_event_id("reminder:create", &r.id),
                EntityCountKind::Reminder,
                DomainEvent::ReminderCreated {
                    reminder_id: r.id.clone(),
                    user_id: r.user_id.clone(),
                    profile_id: normalize_profile_id(Some(&r.profile_id)),
                    kind: r.kind,
                    name: r.name.clone(),
                    rxcui: r.rxcui.clone(),
                    dosage: r.dosage.clone(),
                    instructions: r.instructions.clone(),
                    schedule: r.schedule.clone(),
                    timezone_policy: r.timezone_policy.clone(),
                    priority: r.priority,
                    tags: r.tags.clone(),
                    pills_remaining: None,
                    pills_per_dose: r.pills_per_dose,
                    refill_reminder_days: r.refill_reminder_days,
                    caregiver_ids: r.caregiver_ids.clone(),
                    active: r.active,
                    pauses: r.pauses.clone(),
                    overrides: r.overrides.clone(),
                    notice_rules: r.notice_rules.clone(),
                    created_at: r.created_at,
                    updated_at: r.updated_at,
                },
            ));
        }

        let mut instances = snapshot.instances.clone();
        instances.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));
        for inst in &instances {
            candidates.push((
                legacy_event_id("instance:import", &inst.id),
                EntityCountKind::Instance,
                DomainEvent::OccurrenceAnswered {
                    instance_id: inst.id.clone(),
                    reminder_id: inst.reminder_id.clone(),
                    user_id: inst.user_id.clone(),
                    reminder_kind: inst.reminder_kind,
                    scheduled_time: inst.scheduled_time,
                    status: inst.status,
                    completed_at: inst.completed_at,
                    snoozed_until: inst.snoozed_until,
                    snooze_count_delta: inst.snooze_count,
                    notes: inst.notes.clone(),
                    units_consumed: inst.units_consumed,
                    created_at: inst.created_at,
                    updated_at: inst.updated_at,
                },
            ));
        }

        // Order SupplySet strictly AFTER imported OccurrenceAnswered events so historical
        // completed doses do not double-deduct the imported `pills_remaining`.
        let mut supply_reminders = snapshot.reminders.clone();
        supply_reminders.sort_by(|a, b| a.id.cmp(&b.id));
        for r in &supply_reminders {
            if r.pills_remaining.is_some() {
                candidates.push((
                    legacy_event_id("reminder:supply", &r.id),
                    EntityCountKind::Supply,
                    DomainEvent::SupplySet {
                        reminder_id: r.id.clone(),
                        pills_remaining: r.pills_remaining,
                        updated_at: r.updated_at,
                    },
                ));
            }
        }

        let mut notices = snapshot.notices.clone();
        notices.sort_by(|a, b| a.received_at.cmp(&b.received_at).then_with(|| a.id.cmp(&b.id)));
        for n in &notices {
            candidates.push((
                legacy_event_id("notice:import", &n.id),
                EntityCountKind::Notice,
                DomainEvent::NoticeRecorded {
                    notice_id: n.id.clone(),
                    user_id: n.user_id.clone(),
                    source_kind: n.source_kind,
                    source_value: n.source_value.clone(),
                    title: n.title.clone(),
                    sentence: n.sentence.clone(),
                    received_at: n.received_at,
                    external_id: n.external_id.clone(),
                    resolution: n.resolution,
                    resolved_at: n.resolved_at,
                    created_at: n.created_at,
                    updated_at: n.updated_at,
                },
            ));
        }

        let mut watch_sources = snapshot.watch_sources.clone();
        watch_sources.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));
        for ws in &watch_sources {
            candidates.push((
                legacy_event_id("watch_source:import", &ws.id),
                EntityCountKind::WatchSource,
                DomainEvent::WatchedSourceUpserted {
                    source_id: ws.id.clone(),
                    user_id: ws.user_id.clone(),
                    kind: ws.kind,
                    value: ws.value.clone(),
                    label: ws.label.clone(),
                    created_at: ws.created_at,
                    updated_at: ws.updated_at,
                },
            ));
        }

        let mut report = ImportReport::default();
        if candidates.is_empty() {
            return Ok(report);
        }

        let mut inner = self.lock_inner()?;
        let StoreInner {
            conn,
            master_key,
            clock,
            projection,
        } = &mut *inner;

        let mut next_clock = clock.clone();
        let mut seen_ids: HashSet<String> = HashSet::new();
        let mut staged: Vec<(WireEvent, Hlc, DomainEvent)> = Vec::new();

        let tx = conn.transaction()?;
        for (event_id, count_kind, event) in candidates {
            if !seen_ids.insert(event_id.clone()) {
                report.events_skipped += 1;
                continue;
            }
            let exists: Option<i64> = tx
                .query_row(
                    "SELECT 1 FROM events WHERE event_id = ?1",
                    params![event_id],
                    |row| row.get(0),
                )
                .optional()?;
            if exists.is_some() {
                report.events_skipped += 1;
                continue;
            }

            let hlc = next_clock.tick(now_ms);
            let wire = master_key.encrypt_event(&event_id, &hlc, &event)?;
            insert_event_tx(&tx, &wire, false)?;
            report.events_created += 1;
            match count_kind {
                EntityCountKind::Reminder => report.reminders_imported += 1,
                EntityCountKind::Instance => report.instances_imported += 1,
                EntityCountKind::Supply => {}
                EntityCountKind::Notice => report.notices_imported += 1,
                EntityCountKind::WatchSource => report.watch_sources_imported += 1,
            }
            staged.push((wire, hlc, event));
        }
        write_persisted_hlc_mark(&tx, next_clock.last_state())?;
        tx.commit()?;

        *clock = next_clock;
        for (wire, hlc, domain_event) in staged {
            projection.apply(hlc, wire.event_id, domain_event);
        }
        Ok(report)
    }

    /// Creates or updates a Profile, rejecting empty `profile_id`, `user_id`, or trimmed `name`.
    pub fn upsert_profile(&self, profile: &Profile, now_ms: i64) -> Result<WireEvent, EventError> {
        let profile_id = profile.id.trim();
        if profile_id.is_empty() {
            return Err(EventError::InvalidArgument(
                "Profile id cannot be empty".to_string(),
            ));
        }
        let user_id = profile.user_id.trim();
        if user_id.is_empty() {
            return Err(EventError::InvalidArgument(
                "Profile user_id cannot be empty".to_string(),
            ));
        }
        let name = profile.name.trim();
        if name.is_empty() {
            return Err(EventError::InvalidArgument(
                "Profile name cannot be empty".to_string(),
            ));
        }
        self.append_local(
            DomainEvent::ProfileUpserted {
                profile_id: profile_id.to_string(),
                user_id: user_id.to_string(),
                name: name.to_string(),
                created_at: profile.created_at,
                updated_at: profile.updated_at,
            },
            now_ms,
        )
    }

    /// Archives a non-default Profile; refuses archiving `"self"` with `EventError::InvalidState`.
    pub fn archive_profile(
        &self,
        profile_id: &str,
        archived_at: i64,
        now_ms: i64,
    ) -> Result<WireEvent, EventError> {
        let trimmed = profile_id.trim();
        if trimmed.is_empty() {
            return Err(EventError::InvalidArgument(
                "Profile id cannot be empty".to_string(),
            ));
        }
        if trimmed == DEFAULT_PROFILE_ID {
            return Err(EventError::InvalidState(
                "Cannot archive default 'self' profile".to_string(),
            ));
        }
        self.append_local(
            DomainEvent::ProfileArchived {
                profile_id: trimmed.to_string(),
                archived_at,
            },
            now_ms,
        )
    }

    pub fn list_profiles(
        &self,
        user_id: &str,
        include_archived: bool,
    ) -> Result<Vec<Profile>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner.projection.list_profiles(user_id, include_archived))
    }

    pub fn get_profile(
        &self,
        user_id: &str,
        profile_id: &str,
    ) -> Result<Option<Profile>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner.projection.get_profile(user_id, profile_id))
    }

    pub fn list_reminders(
        &self,
        user_id: &str,
        kind: Option<ReminderKind>,
        include_inactive: bool,
    ) -> Result<Vec<Reminder>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner
            .projection
            .list_reminders(user_id, kind, include_inactive))
    }

    pub fn list_reminders_for_profile(
        &self,
        user_id: &str,
        profile_id: Option<&str>,
        kind: Option<ReminderKind>,
        include_inactive: bool,
    ) -> Result<Vec<Reminder>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner.projection.list_reminders_for_profile(
            user_id,
            profile_id,
            kind,
            include_inactive,
        ))
    }

    pub fn get_reminder(&self, id: &str) -> Result<Option<Reminder>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner.projection.get_reminder(id))
    }

    pub fn get_reminder_rxcui(&self, id: &str) -> Result<Option<String>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner.projection.get_reminder_rxcui(id))
    }

    pub fn list_instances(
        &self,
        user_id: &str,
        reminder_id: Option<&str>,
        reminder_kind: Option<ReminderKind>,
        since: Option<i64>,
        until: Option<i64>,
        status: Option<InstanceStatus>,
    ) -> Result<Vec<ReminderInstance>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner.projection.list_instances(
            user_id,
            reminder_id,
            reminder_kind,
            since,
            until,
            status,
        ))
    }

    pub fn get_instance(&self, id: &str) -> Result<Option<ReminderInstance>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner.projection.get_instance(id))
    }

    pub fn all_instances_for_occurrence(
        &self,
        user_id: &str,
        reminder_id: &str,
        scheduled_time: i64,
    ) -> Result<Vec<ReminderInstance>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner
            .projection
            .all_instances_for_occurrence(user_id, reminder_id, scheduled_time))
    }

    pub fn pending_instances_through(
        &self,
        user_id: &str,
        through: i64,
    ) -> Result<Vec<ReminderInstance>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner
            .projection
            .pending_instances_through(user_id, through))
    }

    pub fn last_completed_for(
        &self,
        user_id: &str,
        reminder_id: &str,
    ) -> Result<Option<ReminderInstance>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner.projection.last_completed_for(user_id, reminder_id))
    }

    pub fn active_answer_event_ids(&self, instance_id: &str) -> Result<Vec<String>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner.projection.active_answer_event_ids(instance_id))
    }

    pub fn list_notices(
        &self,
        user_id: &str,
        resolution: Option<NoticeResolution>,
    ) -> Result<Vec<Notice>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner.projection.list_notices(user_id, resolution))
    }

    pub fn get_notice(&self, id: &str) -> Result<Option<Notice>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner.projection.get_notice(id))
    }

    pub fn find_notice_by_external_id(
        &self,
        user_id: &str,
        external_id: &str,
    ) -> Result<Option<Notice>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner
            .projection
            .find_notice_by_external_id(user_id, external_id))
    }

    pub fn list_watch_sources(&self, user_id: &str) -> Result<Vec<WatchedSource>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner.projection.list_watch_sources(user_id))
    }

    pub fn get_watch_source(&self, id: &str) -> Result<Option<WatchedSource>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner.projection.get_watch_source(id))
    }

    pub fn watched_emails(&self, user_id: &str) -> Result<Vec<String>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner.projection.watched_emails(user_id))
    }

    /// Creates or updates a profile-scoped [`SpacingRule`].
    pub fn upsert_spacing_rule(
        &self,
        rule: &SpacingRule,
        now_ms: i64,
    ) -> Result<WireEvent, EventError> {
        let rule_id = rule.id.trim();
        if rule_id.is_empty() {
            return Err(EventError::InvalidArgument(
                "SpacingRule id cannot be empty".to_string(),
            ));
        }
        let user_id = rule.user_id.trim();
        if user_id.is_empty() {
            return Err(EventError::InvalidArgument(
                "SpacingRule user_id cannot be empty".to_string(),
            ));
        }
        let reminder_a_id = rule.reminder_a_id.trim();
        let reminder_b_id = rule.reminder_b_id.trim();
        if reminder_a_id.is_empty() || reminder_b_id.is_empty() {
            return Err(EventError::InvalidArgument(
                "SpacingRule reminder ids cannot be empty".to_string(),
            ));
        }
        if reminder_a_id == reminder_b_id {
            return Err(EventError::InvalidArgument(
                "SpacingRule must connect two distinct Reminders".to_string(),
            ));
        }
        if rule.min_gap_minutes <= 0 {
            return Err(EventError::InvalidArgument(
                "SpacingRule min_gap_minutes must be positive".to_string(),
            ));
        }
        let profile_id = normalize_profile_id(Some(&rule.profile_id));
        let label = rule
            .label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let mut inner = self.lock_inner()?;
        let StoreInner {
            conn,
            master_key,
            clock,
            projection,
        } = &mut *inner;

        for rid in [reminder_a_id, reminder_b_id] {
            if let Some(rem) = projection.get_reminder(rid)
                && normalize_profile_id(Some(&rem.profile_id)) != profile_id
            {
                return Err(EventError::InvalidArgument(format!(
                    "Reminder '{rid}' belongs to profile '{}', not '{profile_id}'",
                    rem.profile_id
                )));
            }
        }

        let event = DomainEvent::SpacingRuleUpserted {
            rule_id: rule_id.to_string(),
            user_id: user_id.to_string(),
            profile_id,
            reminder_a_id: reminder_a_id.to_string(),
            reminder_b_id: reminder_b_id.to_string(),
            min_gap_minutes: rule.min_gap_minutes,
            label,
            active: rule.active,
            created_at: rule.created_at,
            updated_at: rule.updated_at,
        };

        let mut next_clock = clock.clone();
        let event_id = Uuid::new_v4().to_string();
        let hlc = next_clock.tick(now_ms);
        let wire = master_key.encrypt_event(&event_id, &hlc, &event)?;

        let tx = conn.transaction()?;
        insert_event_tx(&tx, &wire, false)?;
        write_persisted_hlc_mark(&tx, next_clock.last_state())?;
        tx.commit()?;

        *clock = next_clock;
        projection.apply(hlc, event_id, event);
        Ok(wire)
    }

    pub fn delete_spacing_rule(
        &self,
        rule_id: &str,
        deleted_at: i64,
        now_ms: i64,
    ) -> Result<WireEvent, EventError> {
        let trimmed = rule_id.trim();
        if trimmed.is_empty() {
            return Err(EventError::InvalidArgument(
                "SpacingRule id cannot be empty".to_string(),
            ));
        }
        self.append_local(
            DomainEvent::SpacingRuleDeleted {
                rule_id: trimmed.to_string(),
                deleted_at,
            },
            now_ms,
        )
    }

    pub fn list_spacing_rules(
        &self,
        user_id: &str,
        profile_id: Option<&str>,
        include_inactive: bool,
    ) -> Result<Vec<SpacingRule>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner
            .projection
            .list_spacing_rules(user_id, profile_id, include_inactive))
    }

    pub fn get_spacing_rule(&self, id: &str) -> Result<Option<SpacingRule>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner.projection.get_spacing_rule(id))
    }

    /// Creates or updates a profile-scoped anchored [`Plan`].
    ///
    /// Strictly persists ONLY `PlanUpserted` — never mutates linked Reminders automatically
    /// (ADR 0024). Use [`crate::plan::plan_proposals`] + [`Self::apply_plan_proposals`] after
    /// explicit user approval.
    pub fn upsert_plan(&self, plan: &Plan, now_ms: i64) -> Result<WireEvent, EventError> {
        validate_plan(plan).map_err(EventError::InvalidArgument)?;
        let profile_id = normalize_profile_id(Some(&plan.profile_id));
        let anchor_date = plan.anchor_date.as_deref().map(|d| d.trim().to_string());

        let mut inner = self.lock_inner()?;
        let StoreInner {
            conn,
            master_key,
            clock,
            projection,
        } = &mut *inner;

        for step in &plan.steps {
            let rid = step.reminder_id.trim();
            if let Some(rem) = projection.get_reminder(rid)
                && normalize_profile_id(Some(&rem.profile_id)) != profile_id
            {
                return Err(EventError::InvalidArgument(format!(
                    "Plan step '{}' references Reminder '{rid}' in profile '{}', not '{profile_id}'",
                    step.id, rem.profile_id
                )));
            }
        }

        let normalized_steps: Vec<PlanStep> = plan
            .steps
            .iter()
            .map(|step| PlanStep {
                id: step.id.trim().to_string(),
                reminder_id: step.reminder_id.trim().to_string(),
                offset: match &step.offset {
                    PlanStepOffset::MinutesFromAnchor { offset_minutes } => {
                        PlanStepOffset::MinutesFromAnchor {
                            offset_minutes: *offset_minutes,
                        }
                    }
                    PlanStepOffset::CivilDayTime { offset_days, time } => {
                        PlanStepOffset::CivilDayTime {
                            offset_days: *offset_days,
                            time: time.trim().to_string(),
                        }
                    }
                },
                action: step.action,
                label: step
                    .label
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
            })
            .collect();

        let event = DomainEvent::PlanUpserted {
            plan_id: plan.id.trim().to_string(),
            user_id: plan.user_id.trim().to_string(),
            profile_id,
            name: plan.name.trim().to_string(),
            anchor_at: plan.anchor_at,
            anchor_date,
            steps: normalized_steps,
            active: plan.active,
            created_at: plan.created_at,
            updated_at: plan.updated_at,
        };

        let mut next_clock = clock.clone();
        let event_id = Uuid::new_v4().to_string();
        let hlc = next_clock.tick(now_ms);
        let wire = master_key.encrypt_event(&event_id, &hlc, &event)?;

        let tx = conn.transaction()?;
        insert_event_tx(&tx, &wire, false)?;
        write_persisted_hlc_mark(&tx, next_clock.last_state())?;
        tx.commit()?;

        *clock = next_clock;
        projection.apply(hlc, event_id, event);
        Ok(wire)
    }

    pub fn delete_plan(
        &self,
        plan_id: &str,
        deleted_at: i64,
        now_ms: i64,
    ) -> Result<WireEvent, EventError> {
        let trimmed = plan_id.trim();
        if trimmed.is_empty() {
            return Err(EventError::InvalidArgument(
                "Plan id cannot be empty".to_string(),
            ));
        }
        self.append_local(
            DomainEvent::PlanDeleted {
                plan_id: trimmed.to_string(),
                deleted_at,
            },
            now_ms,
        )
    }

    pub fn list_plans(
        &self,
        user_id: &str,
        profile_id: Option<&str>,
        include_inactive: bool,
    ) -> Result<Vec<Plan>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner
            .projection
            .list_plans(user_id, profile_id, include_inactive))
    }

    pub fn get_plan(&self, id: &str) -> Result<Option<Plan>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner.projection.get_plan(id))
    }

    /// Explicitly applies human-approved [`PlanProposal`]s as ordinary `ReminderFieldUpdated`
    /// events in one atomic SQLite transaction (ADR 0024).
    ///
    /// Rejects the entire batch without writing anything if any proposal has a refusal, lacks a
    /// concrete change, targets a missing/stopped/wrong-profile Reminder, has a malformed
    /// schedule, or attempts to write an `OccurrenceOverride` onto a Medication (ADR 0013).
    pub fn apply_plan_proposals(
        &self,
        proposals: &[PlanProposal],
        updated_at: i64,
        now_ms: i64,
    ) -> Result<Vec<WireEvent>, EventError> {
        if proposals.is_empty() {
            return Ok(Vec::new());
        }

        let mut inner = self.lock_inner()?;
        let StoreInner {
            conn,
            master_key,
            clock,
            projection,
        } = &mut *inner;

        let mut working_overrides: HashMap<String, Vec<OccurrenceOverride>> = HashMap::new();
        let mut events: Vec<DomainEvent> = Vec::with_capacity(proposals.len());

        for proposal in proposals {
            if let Some(refusal) = proposal.refusal {
                return Err(EventError::InvalidState(format!(
                    "Cannot apply refused PlanProposal '{}' (reason: {})",
                    proposal.step_id,
                    refusal.wire()
                )));
            }
            let Some(change) = &proposal.change else {
                return Err(EventError::InvalidState(format!(
                    "PlanProposal '{}' carries no change to apply",
                    proposal.step_id
                )));
            };
            let reminder = projection
                .get_reminder(proposal.reminder_id.trim())
                .ok_or_else(|| {
                    EventError::NotFound(format!("Reminder not found: {}", proposal.reminder_id))
                })?;
            if !reminder.active {
                return Err(EventError::InvalidState(format!(
                    "Reminder '{}' is stopped and cannot be updated by a Plan proposal",
                    reminder.id
                )));
            }
            let expected_profile = normalize_profile_id(Some(&proposal.profile_id));
            if normalize_profile_id(Some(&reminder.profile_id)) != expected_profile {
                return Err(EventError::InvalidState(format!(
                    "Reminder '{}' belongs to profile '{}', not '{expected_profile}'",
                    reminder.id, reminder.profile_id
                )));
            }

            let patch = match change {
                PlanProposedChange::UpdateSchedule { schedule } => {
                    if !crate::parser::is_well_formed_schedule(schedule) {
                        return Err(EventError::InvalidArgument(format!(
                            "PlanProposal '{}' produced a malformed schedule",
                            proposal.step_id
                        )));
                    }
                    ReminderEventPatch {
                        schedule: Some(schedule.clone()),
                        ..Default::default()
                    }
                }
                PlanProposedChange::AddOverride {
                    occurrence_override,
                } => {
                    if reminder.kind != ReminderKind::Task {
                        return Err(EventError::InvalidState(format!(
                            "OccurrenceOverride cannot be applied to Medication '{}'",
                            reminder.id
                        )));
                    }
                    if occurrence_override.to <= occurrence_override.from {
                        return Err(EventError::InvalidArgument(format!(
                            "OccurrenceOverride target must be strictly after source for '{}'",
                            reminder.id
                        )));
                    }
                    let current = working_overrides
                        .entry(reminder.id.clone())
                        .or_insert_with(|| reminder.overrides.clone());
                    let next = with_override(current, occurrence_override.clone());
                    *current = next.clone();
                    ReminderEventPatch {
                        overrides: Some(next),
                        ..Default::default()
                    }
                }
            };

            events.push(DomainEvent::ReminderFieldUpdated {
                reminder_id: reminder.id,
                patch,
                updated_at,
            });
        }

        let mut next_clock = clock.clone();
        let mut staged: Vec<(WireEvent, Hlc, DomainEvent)> = Vec::with_capacity(events.len());
        for event in events {
            let event_id = Uuid::new_v4().to_string();
            let hlc = next_clock.tick(now_ms);
            let wire = master_key.encrypt_event(&event_id, &hlc, &event)?;
            staged.push((wire, hlc, event));
        }

        let tx = conn.transaction()?;
        for (wire, _, _) in &staged {
            insert_event_tx(&tx, wire, false)?;
        }
        write_persisted_hlc_mark(&tx, next_clock.last_state())?;
        tx.commit()?;

        *clock = next_clock;
        let mut out = Vec::with_capacity(staged.len());
        for (wire, hlc, domain_event) in staged {
            projection.apply(hlc, wire.event_id.clone(), domain_event);
            out.push(wire);
        }
        Ok(out)
    }

    /// Creates or updates a reusable [`Template`], validating its fields and sanitizing
    /// medication-only attributes on Task templates (ADR 0001).
    pub fn upsert_template(
        &self,
        template: &Template,
        now_ms: i64,
    ) -> Result<WireEvent, EventError> {
        validate_template(template).map_err(EventError::InvalidArgument)?;
        let is_med = template.kind == ReminderKind::Medication;
        self.append_local(
            DomainEvent::TemplateUpserted {
                template_id: template.id.trim().to_string(),
                user_id: template.user_id.trim().to_string(),
                name: template.name.trim().to_string(),
                kind: template.kind,
                dosage: if is_med {
                    clean_opt_string(template.dosage.as_deref())
                } else {
                    None
                },
                instructions: clean_opt_string(template.instructions.as_deref()),
                schedule: template.schedule.clone(),
                timezone_policy: template.timezone_policy.clone(),
                tags: clean_tags(&template.tags),
                pills_per_dose: if is_med { template.pills_per_dose } else { None },
                refill_reminder_days: if is_med {
                    template.refill_reminder_days
                } else {
                    None
                },
                rxcui: if is_med {
                    clean_opt_string(template.rxcui.as_deref())
                } else {
                    None
                },
                created_at: template.created_at,
                updated_at: template.updated_at,
            },
            now_ms,
        )
    }

    /// Deletes a [`Template`] by appending a `TemplateDeleted` tombstone event.
    pub fn delete_template(
        &self,
        template_id: &str,
        deleted_at: i64,
        now_ms: i64,
    ) -> Result<WireEvent, EventError> {
        let trimmed = template_id.trim();
        if trimmed.is_empty() {
            return Err(EventError::InvalidArgument(
                "Template id cannot be empty".to_string(),
            ));
        }
        self.append_local(
            DomainEvent::TemplateDeleted {
                template_id: trimmed.to_string(),
                deleted_at,
            },
            now_ms,
        )
    }

    pub fn list_templates(
        &self,
        user_id: &str,
        kind: Option<ReminderKind>,
    ) -> Result<Vec<Template>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner.projection.list_templates(user_id, kind))
    }

    pub fn get_template(&self, id: &str) -> Result<Option<Template>, EventError> {
        let inner = self.lock_inner()?;
        Ok(inner.projection.get_template(id))
    }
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

fn insert_event_tx(
    tx: &rusqlite::Transaction<'_>,
    wire: &WireEvent,
    pushed: bool,
) -> Result<(), EventError> {
    tx.execute(
        "INSERT INTO events
         (event_id, hlc_wall_ms, hlc_counter, device_id, server_seq, kind, nonce, ciphertext, pushed)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            wire.event_id,
            wire.hlc_wall_ms,
            i64::from(wire.hlc_counter),
            wire.device_id,
            wire.server_seq,
            wire.kind,
            wire.nonce,
            wire.ciphertext,
            i64::from(pushed),
        ],
    )?;
    Ok(())
}

fn meta_get_conn(conn: &Connection, key: &str) -> Result<Option<String>, EventError> {
    conn.query_row(
        "SELECT value FROM meta WHERE key = ?1",
        params![key],
        |row| row.get(0),
    )
    .optional()
    .map_err(EventError::from)
}

fn meta_set_conn(conn: &Connection, key: &str, value: &str) -> Result<(), EventError> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

fn read_persisted_hlc_mark(conn: &Connection) -> Result<Option<(i64, u32)>, EventError> {
    let wall_opt = meta_get_conn(conn, META_KEY_HLC_WALL_MS)?;
    let counter_opt = meta_get_conn(conn, META_KEY_HLC_COUNTER)?;
    match (wall_opt, counter_opt) {
        (Some(w), Some(c)) => {
            let wall_ms = w.parse::<i64>().map_err(|e| {
                EventError::InvalidState(format!("Corrupt hlc_last_wall_ms '{w}': {e}"))
            })?;
            let counter = c.parse::<u32>().map_err(|e| {
                EventError::InvalidState(format!("Corrupt hlc_last_counter '{c}': {e}"))
            })?;
            Ok(Some((wall_ms, counter)))
        }
        _ => Ok(None),
    }
}

fn write_persisted_hlc_mark(
    conn: &Connection,
    mark: Option<(i64, u32)>,
) -> Result<(), EventError> {
    if let Some((wall_ms, counter)) = mark {
        meta_set_conn(conn, META_KEY_HLC_WALL_MS, &wall_ms.to_string())?;
        meta_set_conn(conn, META_KEY_HLC_COUNTER, &counter.to_string())?;
    }
    Ok(())
}

fn max_mark(a: Option<(i64, u32)>, b: Option<(i64, u32)>) -> Option<(i64, u32)> {
    match (a, b) {
        (None, x) | (x, None) => x,
        (Some(x), Some(y)) => Some(x.max(y)),
    }
}

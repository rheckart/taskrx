# Self-hosted E2EE event relay replacing Convex and Clerk

**Status:** Accepted  
**Supersedes:** Convex backend (`packages/convex/`, `infra/convex/`), Convex wire DTOs/push builders, and Clerk authentication across Android and Desktop  
**Retains:** [ADR 0016](./0016-the-desktop-is-a-companion-not-a-deliverer.md), [ADR 0018](./0018-an-instance-id-is-derived-from-its-occurrence.md), [ADR 0019](./0019-single-rust-core-and-qt6-desktop.md)

TaskRx previously synced plaintext domain documents through a self-hosted Convex deployment backed by PostgreSQL (`infra/convex/`, `packages/convex/`) with Clerk issuing JWTs on both Android and Desktop. That architecture required a multi-container database/backend stack, coupled sign-in to a third-party identity provider, kept user health/task records unencrypted on the server, and held Desktop Companion data in memory only.

We now replace Convex and Clerk with an end-to-end encrypted (E2EE), Hybrid Logical Clock (HLC) event log in `packages/core` synced through a minimal, self-hosted Rust + SQLite WAL relay (`apps/relay/`, `infra/relay/`).

## Decision

### 1. Unified E2EE HLC event store (`packages/core/src/events/`)

- **Local SQLite WAL event store (`EventStore`):** Both Android (via UniFFI `FfiEventStore`) and Desktop link `packages/core::events` (`rusqlite` bundled SQLite with `WAL`, `synchronous = NORMAL`, `busy_timeout = 5000`). Local writes append encrypted `WireEvent` rows and commit to disk immediately (`< 1 ms`), before any network round-trip.
- **Zero-trust client-side cryptography (`events/crypto.rs`):**
  - Each user holds a 256-bit `MasterKey` encoded as a checksummed `TRXK-XXXX-...` Recovery Key (Base32 + 2-byte SHA-256 checksum).
  - `e2ee_v1` event envelopes encrypt serialized `DomainEvent` JSON using an HKDF-SHA256 derived subkey (`taskrx-e2ee-v1-events`) and ChaCha20-Poly1305 AEAD, binding `event_id|hlc_wall_ms|hlc_counter|device_id` as AAD.
  - `sealed_notice_v1` envelopes allow the server-side Fastmail JMAP poller to seal incoming notices to a user's X25519 `mailbox_pubkey` (derived via `taskrx-e2ee-v1-mailbox-x25519`) using ephemeral X25519 Diffie-Hellman + HKDF-SHA256 (`taskrx-e2ee-v1-sealed-notice`) + ChaCha20-Poly1305 (`nonce = base64(eph_pk[32] || aead_nonce[12])`), without ever storing plaintext notices or holding decryption keys.
- **Deterministic CRDT projection (`events/hlc.rs`, `events/projection.rs`):**
  - Events carry `(Hlc { wall_ms, counter, device_id }, event_id)` total ordering.
  - Reminders project via per-field LWW registers (`ReminderEventPatch` with explicit tri-state `PatchField::Unchanged | Set | Clear`).
  - Medication supply projects as a deterministic PN-counter (`SupplySet` anchor minus active `Completed` doses after/superseding the anchor), preventing double-deduction across sync replays, offline completions, and `OccurrenceReopened` undo.
  - `OccurrenceReopened` causally supersedes earlier `OccurrenceAnswered` `event_id`s for the same occurrence (ADR 0008, 0018).
  - `LocalUserAdopted` rebinds pre-sign-in local rows onto the authenticated `userId` without losing data.

### 2. Self-hosted Rust + SQLite Relay (`apps/relay/`, `infra/relay/`)

- `taskrx-relay` (`apps/relay/`) is a single Rust binary (Axum + Tokio + bundled SQLite WAL) running as a non-root (`10001:10001`), read-only container (`mem_limit: 128m`) in `infra/relay/`.
- **Passwordless auth & device sessions (`apps/relay/src/auth.rs`):**
  - `POST /v1/auth/start` generates a 6-digit CSPRNG code (10-minute TTL, max 5 attempts) delivered via Fastmail JMAP EmailSubmission (or returned as `"devCode"` when `RELAY_DEV_ECHO_CODE=1` in local dev, or logged to stderr when mail credentials are unset).
  - `POST /v1/auth/verify` issues a revocable CSPRNG per-device Bearer token (`trx_<32B base64url>`, stored as SHA-256 hash in `sessions`).
  - `GET /v1/auth/me` and `POST /v1/auth/revoke` inspect and revoke active device sessions.
- **Opaque relay & live stream (`apps/relay/src/api.rs`, `apps/relay/src/db.rs`):**
  - `POST /v1/events` and `GET /v1/events?after=<seq>&limit=<n>` store and serve encrypted `WireEvent` envelopes ordered by monotonic `server_seq` per `user_id`, deduplicating idempotently on `(user_id, event_id)`.
  - `GET /v1/stream?after=<seq>` streams live Server-Sent Events (`event: delta`) with gap-free catch-up before subscribing to the broadcast hub and 25-second keepalives.
  - `PUT /v1/mailbox/config` persists the user's X25519 `mailbox_pubkey` and normalized `watched_emails` for the 5-minute Fastmail JMAP poller (`apps/relay/src/mailbox.rs`).
  - `GET /v1/rxnorm/search` and `GET /v1/rxnorm/rxcui/{rxcui}` proxy NIH RxNorm drug lookup for signed-in clients.

### 3. Offline-first Android & Desktop clients

- **Android (`apps/android/`):**
  - `AppContainer` opens `events.db` through UniFFI `FfiEventStore`, persists the Recovery Key, `deviceId`, and `RelaySession` sealed by `AndroidKeyStore` AES-256-GCM in `MasterKeyStore`, and connects via `RelayAuthGateway`, `RelayHttpClient`, `RelaySyncCoordinator` (push/pull/SSE + `BackgroundPullWorker`), and `RelayDrugSearch`.
  - `FireTimeCheck` performs a fast `GET /v1/events` delta pull bounded to 4 seconds fail-open by `FireGate` (ADR 0016), evaluating `isMomentAnswered` from local `EventStore` projection state.
  - Notifications (`AlarmManager.setAlarmClock` for medications, `WorkManager` for tasks, frozen channel IDs, debug-only `HarnessRunner`, no `USE_EXACT_ALARM`) remain unchanged.
- **Desktop Companion (`apps/desktop/`):**
  - `taskrx-desktop-service` opens a per-user encrypted SQLite WAL `EventStore` under `$XDG_DATA_HOME/taskrx/events-<user>.db` and stores the Bearer token + `TRXK-...` Recovery Key in the OS Secret Service keyring (`service: "taskrx-desktop"`, `account: "relay-session"`).
  - Cached state renders immediately on startup before any network call completes; local edits append to SQLite WAL immediately and sync via HTTP + SSE in the background against `TASKRX_RELAY_URL` (default `https://taskrx.caballus.tech`). Desktop still delivers zero notifications (ADR 0016).

### 4. Zero-data-loss migrations & Convex/Clerk removal

- **Android automatic migration (`RoomToEventStoreMigrator`):** On startup when legacy `taskrx.db` exists, Android opens `TaskRxDatabase` through `MIGRATION_1_2`, `MIGRATION_2_3`, and `MIGRATION_3_4`, snapshots all reminders, instances, notices, and watched sources into `EventStore.importLegacySnapshotJson`, verifies entity counts, records legacy user IDs for `LocalAdoption`, and preserves `taskrx.db` untouched on disk.
- **One-time Convex export migrator (`taskrx-relay migrate-convex`):** Imports `npx convex export` directories (`<table>/documents.jsonl`) or JSON snapshots, maps Convex `_id` references to `localId`, encrypts all records via `EventStore::import_legacy_snapshot`, verifies projected counts and `pillsRemaining` parity, and idempotently writes wire events, watched email senders, and `mailboxState` cursor into `relay.db`.
- **Legacy cleanup:** `packages/convex/`, `infra/convex/`, Convex wire modules (`sync::{push,payloads,server_docs,server_schedule}` and Android `:core` equivalents), Clerk SDKs/config, and Convex golden fixtures (`push`, `server-docs`, `server-schedule`) are deleted. `packages/core::events::model` retains a compact `schedule_from_legacy_json` helper so `LegacySnapshot` continues decoding historical Convex float64 schedules without `sync::server_schedule`.

## Consequences

- **Minimal self-hosted footprint:** A single static-linked Rust + SQLite WAL container replaces Convex + Postgres + Clerk, with zero plaintext domain data stored on the relay server.
- **True offline-first UX on both platforms:** Both Android and Desktop render immediately from local encrypted SQLite WAL databases and converge deterministically across arbitrary offline intervals and clock skew.
- **Single-language verification:** No TypeScript product code remains in the repository; verification gates run directly via Cargo (`packages/core`, `apps/relay`, `apps/desktop`), Gradle (`apps/android`), CMake/`qmllint`/`ctest` (`apps/desktop/qt`), and `npm run verify` (harness guard checks).

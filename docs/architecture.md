# TaskRx Architecture

TaskRx has two native clients sharing one Rust domain core and E2EE HLC SQLite event store (`packages/core`, crate `taskrx_core`, ADR 0019, 0020), syncing opaque encrypted envelopes through a self-hosted Rust + SQLite WAL relay (`apps/relay`, `infra/relay`) with passwordless email sign-in:

- **Android (`apps/android`)**: offline-first Kotlin app (Jetpack Compose, `EventStore` SQLite WAL + Room v4 migrator, AlarmManager, WorkManager) that calls `packages/core` through a pure-JVM UniFFI 0.29 Kotlin facade (`:core`). The reasons for the move from Expo/React Native (`archive/expo-rn`) are in `docs/specs/kotlin-and-self-hosted-convex.md`; the move off Convex and Clerk is in `docs/adr/0020-self-hosted-e2ee-event-relay.md`.
- **Desktop Companion (`apps/desktop`)**: offline-first Linux/Omarchy desktop client built in C++20 and Qt6 Quick (`apps/desktop/qt/`), wired via `taskrx-desktop-ffi` and `taskrx-desktop-service` directly to `packages/core` and a local encrypted SQLite WAL `EventStore` (ADR 0016, 0019, 0020). It renders cached state before any network call completes, commits writes locally, and syncs in the background; the phone stays the sole notification deliverer.

## High-level diagram

```
┌──────────────────────────────────────────────┐        ┌──────────────────────────────────┐
│  Android app (apps/android)                  │        │ Self-hosted Relay (apps/relay)   │
│                                              │        │  Rust + SQLite WAL (infra/relay) │
│  ┌────────────────────────────────────────┐  │        │                                  │
│  │ EventStore SQLite WAL (events.db)      │  │        │ SQLite tables:                   │
│  │  - encrypted WireEvents + projection   │  │        │  - users, auth_challenges        │
│  │  - MasterKeyStore (AndroidKeyStore)    │  │        │  - sessions (SHA-256 token hash) │
│  │  - RoomToEventStoreMigrator (v1->v4)   │  │        │  - events (opaque e2ee_v1 /      │
│  └────────────────────────────────────────┘  │        │    sealed_notice_v1 envelopes)   │
│           │                                  │        │  - mailbox_watch_senders         │
│           ▼                                  │        │  - mailbox_state, _seen_emails   │
│  ┌────────────────────────────────────────┐  │        │                                  │
│  │ :core (JVM Kotlin facade)              │  │        │ HTTP + SSE API:                  │
│  │   └─ UniFFI 0.29 ────────────────────┐ │  │        │  - POST /v1/auth/{start,verify}  │
│  │      packages/core (Rust)            │ │  │        │  - GET  /v1/auth/me, /revoke     │
│  │  - events (HLC, ChaCha20-Poly1305,   │ │  │        │  - POST/GET /v1/events           │
│  │    X25519 sealed notices, CRDT)      │ │  │        │  - GET  /v1/stream (SSE deltas)  │
│  │  - schedule + horizons (64/32)       │ │  │        │  - PUT  /v1/mailbox/config       │
│  │  - timeline, sweep, adherence,       │ │  │        │  - GET  /v1/rxnorm/{search,      │
│  │    refill, parser, notices, sync,    │ │  │        │      rxcui,ndc,image}            │
│  │    nag, barcode/NDC, templates       │ │  │        └───────────┬──────────────────────┘
│  └────────────────────────────────────────┘  │                    │
│           │                                  │                    │
│           ├──▶ AlarmManager / WorkManager    │                    │ 5-min JMAP poller
│           │    (setAlarmClock / OneTimeWork) │                    │ (seals with X25519
│           │                                  │                    │  mailbox_pubkey)
│  ┌────────┴───────────────────────────────┐  │  HTTPS + SSE       │
│  │ RelaySyncCoordinator + FireTimeCheck   │◀─┼────────────────────┼───▶ Fastmail JMAP,
│  │  - POST/GET /v1/events, /v1/stream     │  │  Bearer token      │     NIH RxNorm &
│  └────────────────────────────────────────┘  │                    ▲     NLM DailyMed
└──────────────────────────────────────────────┘                    │
                                                                    │ HTTPS + SSE
┌──────────────────────────────────────────────┐                    │
│  Desktop Companion (apps/desktop)            │────────────────────┘
│  - Qt6 Quick UI + taskrx-desktop-ffi         │
│  - taskrx-desktop-service + EventStore WAL   │
│  - Secret Service keyring (token + TRXK-...) │
│  - zero notifications delivered (ADR 0016)   │
└──────────────────────────────────────────────┘
```

Shared pure domain rules and the E2EE HLC event store live in `packages/core` (`taskrx_core`, Rust). The Android project is split into two Gradle modules: `:core` is pure JVM with no Android imports and acts as a thin Kotlin facade calling generated `uniffi.taskrx_core` bindings over JNA (`libtaskrx_core.so`), with Kover gating the Kotlin facade at 100% line and branch coverage (`uniffi.*` generated glue excluded). `:app` is the Android application: `EventStore` repositories, `MasterKeyStore`, non-destructive Room v4 migration, notifications, Compose screens, passwordless Relay auth, HTTP/SSE sync, and packaged ABI libraries in `app/src/main/jniLibs/`. A domain rule never lives in `:app`, and the desktop Companion links `packages/core` directly through `apps/desktop/crates/taskrx-desktop-service` and `apps/desktop/crates/taskrx-desktop-ffi` into the C++20/Qt6 Quick UI (`apps/desktop/qt/`).

## Data-flow rules

1. **Local encrypted SQLite WAL (`EventStore`) is the source of truth on device.** Both Android (`events.db`) and Desktop (`events-<user>.db`) append local `DomainEvent`s encrypted into `WireEvent` rows before any network call.
2. **The Relay (`taskrx-relay`) stores only opaque encrypted envelopes.** The client holds the 256-bit Master Recovery Key (`TRXK-...`), derives the `e2ee_v1` ChaCha20-Poly1305 subkey and `mailbox_x25519_secret` via HKDF-SHA256, and never sends plaintext domain data or decryption keys to the server.
3. **The notification scheduler reads from local `EventStore`, never from the network.** This is why reminders fire offline.
4. **Schedule computation is pure and deterministic.** Given a single reminder config, the current time, and a device timezone, `packages/core` resolves `effective_zone(reminder, device_tz)` (`FollowLocalClock` or `FixedZone { zone_id }`, falling back safely to `device_tz` on unrecognized zone IDs — ADR 0024) and returns the next N occurrences (`Daily`, `Weekly`, `Monthly`, `Interval`, `Cycle`, `Phased`, `Once`, `AsNeeded`, or `None`). No storage calls or sibling-reminder lookups ever happen inside `next_occurrences`.
5. **Notification horizon is global, not per-reminder, and there is one per Tier.** `selectMedicationHorizon` picks the 64 soonest occurrences across ALL active *medication* reminders; when both A@21:00 and B@10min-from-now exist, B always wins over A regardless of what A already had scheduled. `selectTaskHorizon` does the same for tasks on a separate budget of 32. The two read disjoint sets of Reminders, so neither can shorten the other (ADR 0003), and they are armed through different OS subsystems, so neither can exhaust the other's capacity (ADR 0007). A full task budget costs a dose nothing.
6. **Causal ordering and conflict convergence are deterministic.** Events are totally ordered by `(Hlc { wall_ms, counter, device_id }, event_id)` in `packages/core/src/events/`. Reminder mutations project via per-field LWW patches (`ReminderEventPatch`), `OccurrenceReopened` causally supersedes earlier answer events (ADR 0008), and `core/sync/Conflict.kt` + `Policy.kt` (`MAX_ATTEMPTS = 5`, backoff `1s..30s`) remain tested under `:core`.
7. **Medication supply is a deterministic PN-counter with walk-based refill projection (ADR 0021).** `SupplySet` sets an anchor `pills_remaining`, and every active (non-superseded) `Completed` medication `OccurrenceAnswered` deducts its frozen `units_consumed` (captured from the occurrence's `dose_units`, an explicit custom override, or `pills_per_dose`, defaulting to `1.0`). Reopening an occurrence (`OccurrenceReopened`) restores the exact `units_consumed`, and replaying events across devices never double-deducts. Refill projection (`project_refill`) and trip/packing projection (`project_supply_needed`) walk future occurrences and sum per-occurrence `dose_units` rather than dividing by an average daily rate.
8. **An unanswered Occurrence becomes Missed by a sweep, not by a query.** Instances are minted lazily, so a moment nobody answers has no row at all. The sweep planner in `:core` (`core/sweep/Planner.kt`) decides which moments have run out of time; `MissedSweepRunner` in `:app` persists the verdicts via `EventStore`, serialized so two foregrounds cannot mint one moment twice. The Grace Period (2h) and lookback (7 days) are ADR 0005.
9. **A Reminder with no Schedule never reaches the timeline.** `none` produces no Occurrences, so the Backlog screen is rendered from `reminders` projection rows; completing one mints its Instance at the moment of the act, with `scheduledTime = completedAt` (ADR 0002).

## State machines

Every lifecycle in the app is explicit and pure, in `:core` where more than one surface acts
on it. Surfaces read the same functions instead of re-deriving a status or a Kind check.
ADR 0011 is the catalog, with diagrams.

| Lifecycle | States | Module |
|---|---|---|
| Reminder Instance | pending, snoozed, missed, completed, skipped | `core/domain/InstanceLifecycle.kt` |
| Reminder | active, paused(window), course_completed (finite Phased), stopped | `core/domain/ReminderLifecycle.kt` |
| Sync queue entry | waiting, dead-lettered | `core/sync/QueueLifecycle.kt` |
| Notification arming | desired, armed exact/degraded, fired | `core/notifications/Reschedule.kt` |
| Permission gate | undetermined, authorized, partial, denied | `core/notifications/PermissionState.kt` |
| Session | loading, signed out, signed in | `auth/AuthGateway.kt`, `Session.kt` |
| As-needed dose | none yet, waiting (gap/limit), ready, window passed | `core/asneeded/AsNeeded.kt` |
| Refill warning | unprojectable, outlook; raised, standing, retired | `core/refill/Projection.kt`, `Reconcile.kt` |
| Missed sweep | no row, pending, snoozed-expired → missed | `core/sweep/Planner.kt` |
| Spacing rule wait | clear, waiting (within user-declared `min_gap_minutes`) | `core/spacing/Spacing.kt` |

`InstanceLifecycle` and `ReminderLifecycle` answer two questions apart: the actions a person
is offered for a state, and the rewrites the store accepts. `ANSWERABLE_STATUSES` and
`UNDOABLE_STATUSES` are derived from the Instance table, and `ReminderInstancesRepository`
refuses any status change the table does not have.

## Local E2EE EventStore & Room v4 migration

Both clients store events in SQLite WAL (`packages/core/src/events/store.rs`):

- `events` (`event_id` PK, `hlc_wall_ms`, `hlc_counter`, `device_id`, `server_seq`, `kind`, `nonce`, `ciphertext`, `pushed`)
- `meta` (`key` PK, `value`) storing `last_server_seq`, `hlc_last_wall_ms`, `hlc_last_counter`, `mailbox_pubkey`, and Android migration markers (`migrated_room_v4`, `legacy_room_user_ids`).

Projected state (`ProjectionState` in `packages/core/src/events/projection.rs`) reconstructs (while preserving unrecognized future event types via two-step `open_envelope` -> `DomainEvent::Unknown`, ADR 0021):

- **Profiles** (`id`, `user_id`, `name`, `active`, `created_at`, `updated_at`; ADR 0023). Every account implicitly has the default `"self"` profile when no explicit profile row exists.
- **Reminders** (`id`, `user_id`, `profile_id`, `kind`, `name`, `dosage`, `instructions`, `schedule`, `timezone_policy`, `priority`, `tags`, `pills_remaining`, `pills_per_dose`, `refill_reminder_days`, `caregiver_ids`, `active`, `pauses`, `overrides`, `notice_rules`, `created_at`, `updated_at`, plus optional `rxcui`). Appointments follow ADR 0001 strictly (no third `Kind`): they are `Task` reminders tagged `"appointment"` with readable doctor/clinic/phone/location lines in `instructions`.
- **Templates** (`id`, `user_id`, `name`, `kind`, `dosage`, `instructions`, `schedule`, `timezone_policy`, `tags`, `pills_per_dose`, `refill_reminder_days`, `rxcui`, `created_at`, `updated_at`) projected from E2EE `TemplateUpserted` / `TemplateDeleted` events; templates carry no scheduling semantics of their own.
- **Reminder Instances** (`id` deterministic UUIDv5 via `instance_id_for`, `reminder_id`, `user_id`, `reminder_kind`, `scheduled_time`, `status`, `completed_at`, `snoozed_until`, `snooze_count`, `units_consumed`, `notes`, `created_at`, `updated_at`). `completed` is what a medication-only model would call "taken", and `completed_at` is the ingestion timestamp on a medication (ADR 0001). An Instance inherits its `profile_id` from its Reminder.
- **Spacing Rules** (`id`, `user_id`, `profile_id`, `reminder_a_id`, `reminder_b_id`, `min_gap_minutes`, `label`, `active`, `created_at`, `updated_at`; ADR 0024).
- **Anchored Plans** (`id`, `user_id`, `profile_id`, `name`, `anchor_at`, `steps`, `active`, `created_at`, `updated_at`; ADR 0024).
- **Notices** (`id`, `user_id`, `source_kind`, `source_value`, `title`, `sentence`, `received_at`, `external_id`, `resolution`, `resolved_at`, `created_at`, `updated_at`).
- **Watched Sources** (`id`, `user_id`, `kind`, `value`, `label`, `created_at`, `updated_at`).

On Android, `RoomToEventStoreMigrator` checks on startup whether legacy `taskrx.db` exists and has not yet been imported. When present, it opens `TaskRxDatabase` through `MIGRATION_1_2`, `MIGRATION_2_3`, and `MIGRATION_3_4` so upgrades from any prior Room schema preserve every row, exports a `LegacySnapshot` into `EventStore.importLegacySnapshotJson`, verifies entity counts, records `legacy_room_user_ids` for `LocalAdoption`, and leaves `taskrx.db` intact on disk.

## Relay schema (`apps/relay/src/db.rs`)

`taskrx-relay` stores seven tables in SQLite WAL (`relay.db`):

- `users`: `user_id` PK, normalized `email` UNIQUE, optional X25519 `mailbox_pubkey`, timestamps.
- `auth_challenges`: `email` PK, SHA-256 `code_hash`, `expires_at` (10 min), `attempts` (max 5).
- `sessions`: `session_id` PK, `user_id`, `device_id`, `device_name`, SHA-256 `token_hash` UNIQUE, `revoked_at`.
- `events`: `(user_id, server_seq)` PK, `UNIQUE(user_id, event_id)`, `hlc_wall_ms`, `hlc_counter`, `device_id`, `kind`, `nonce`, `ciphertext`, `created_at`. The relay never decrypts `ciphertext`.
- `mailbox_watch_senders`: `(user_id, email)` PK for watched-sender routing in the JMAP poller.
- `mailbox_state`: singleton cursor (`id = 1`) for the Fastmail JMAP mailbox poll.
- `mailbox_seen_emails`: `(user_id, external_id)` PK preventing duplicate sealed notice emission.

Existing Convex deployments can migrate once via `taskrx-relay migrate-convex` (`apps/relay/src/migrate.rs`), which imports `npx convex export` tables (`<table>/documents.jsonl`) or JSON snapshots, maps Convex `_id` references to `localId`, encrypts all events with the user's `TRXK-...` key, verifies counts and `pillsRemaining` parity, and idempotently populates `relay.db` (see `infra/relay/README.md`).

## Sync implementation

### Android (`RelaySyncCoordinator`, `BackgroundPullWorker`, `FireTimeCheck`)

1. `RelaySyncCoordinator` watches `AuthGateway.status`, `Connectivity.connected`, local writes, and foreground events.
2. **Push:** reads `EventStore.pendingEventsJson()` and posts batches to `POST /v1/events`, calling `EventStore.markPushedJson` with server `PushAck`s.
3. **Pull & SSE stream:** pages `GET /v1/events?after=<lastServerSeq>&limit=200`, subscribes to `GET /v1/stream?after=<lastServerSeq>` for real-time `event: delta` pushes with exponential backoff (`backoffMillis`), ingests remote envelopes via `EventStore.ingestRemoteEventsJson`, updates `last_server_seq`, and triggers notification callbacks:
   - `onNoticesApplied`: surfaces heads-up pings for newly matched notices.
   - `onScheduleApplied`: re-arms local `AlarmManager` / `WorkManager` horizons.
   - `onAnswersApplied`: dismisses notifications already answered on another device (`NotificationsModule.dismissAnsweredElsewhere`).
4. **Mailbox config sync:** pushes the local X25519 `mailbox_pubkey` and normalized watched email addresses via `PUT /v1/mailbox/config`.
5. **Closed-app sync:** `BackgroundPullWorker` (periodic `WorkManager` job every 15 minutes with network) runs `RelaySyncCoordinator.pullOnce` so desktop edits reach the phone's alarms without opening the app (ADR 0016). `TaskRxApplication.workManagerConfiguration` raises the WorkManager scheduler limit to 50 jobs so Task-Tier work requests never starve the periodic pull.
6. `core/sync/Badge.kt` derives the `synced | pending | syncing | offline | error` status badge.

### Desktop Companion (`taskrx-desktop-service`)

`connection.rs` opens the per-user `EventStore` at `$XDG_DATA_HOME/taskrx/events-<user>.db` immediately upon reading credentials from the OS Secret Service keyring (`service: "taskrx-desktop"`, `account: "relay-session"`). Initial UI snapshots render immediately from SQLite WAL (`< 1 ms`), local user actions commit directly to `EventStore` and update the Qt6 UI immediately, and the background Tokio worker pushes/pulls `/v1/events`, syncs `/v1/mailbox/config`, and streams `/v1/stream` SSE deltas.

## External notices

Outside messages — a share, an app notification, an email — can *propose* a move or a new
task. Nothing applies itself; ADR 0014 has the full reasoning and the retention decision.

```
   share sheet ──────┐
   app notification ─┼──▶ NoticeIntake (device) ──▶ EventStore (e2ee_v1) ──▶ Relay
   mailbox (JMAP) ───┘            │                                           │
                                  │ watched? → dedup? → keep a sentence       │ sealed_notice_v1
                                  ▼                                           ▼ (X25519)
                          Notice + Proposal ──▶ person answers ──▶ OccurrenceOverride
```

**The device funnel** (`app/notices/NoticeIntake.kt`) is the one place device-captured roads end. In
order: normalise the source value and check it against `watch_sources`; de-duplicate on
`external_id`; trim title and body; choose the kept sentence with `core/notices/Intake.kt`;
write `NoticeRecorded` to `EventStore`. When a rule makes a move available, the same heads-up the
pull path posts follows the write, so a notice caught on the phone announces itself exactly as
a mailbox notice does. It never parses a date — the extractor runs when the
Proposals screen reads the row, so there is one implementation.

**The notification listener** (`app/notices/NotificationListener.kt`) records the package
name of *every* posted notification in a device-only seen list (`app/settings/SeenApps.kt`,
capped at 200, never synced) and reads title and text only for a package that is already a
watched app source. That is the whole reason for the two-step design: an unapproved app's
notification leaves nothing behind but its name. Android may withhold text, so a notice with a
title and no date is a normal state.

**The mailbox poller** (`apps/relay/src/mailbox.rs`, polling every 5 minutes) is the only road
that runs with no phone. It reads `JMAP_TOKEN` from the server environment; absent, it returns
`PollStatus::NoToken` and stores nothing. It asks Fastmail for messages received after
`mailbox_state.cursor` (minus a ten-minute overlap), keeps only those from a sender in
`mailbox_watch_senders` (including unwrapped forwarded senders), keeps at most two spans containing
a month name or digit without parsing dates, discards the body, seals a `DomainEvent::NoticeRecorded`
envelope to each watching user's X25519 `mailbox_pubkey` via `seal_notice_envelope`, and publishes
it to the user's SSE stream.

Proposals and the refusals live in `core/notices/Proposal.kt`: a notice may be applied to a
task by hand or by a rule, a move is an `OccurrenceOverride` (ADR 0013), medications never
move, and an answered, opened or past-grace occurrence never moves.

## Notification flow

### Scheduling

1. User saves a medication → repo appends to `EventStore` (SQLite WAL) and triggers sync.
2. `NotificationScheduler` reads all active reminders from `EventStore`, plus the Instances already Completed or Skipped for a moment still ahead (a dose taken early). Those moments are left out of both desired sets, because the Schedule only predicts moments and cannot know they were answered. Each selection asks for that many extra first, so the budget stays full.
3. Each Tier's desired set is computed from its own budget: `selectMedicationHorizon(reminders, now, 64)` returns the 64 soonest occurrences **across all medication reminders**, and `selectTaskHorizon(reminders, now, 32)` the 32 soonest across all tasks. Both are global rather than per-reminder, so a reminder with a closer next occurrence always displaces one with a farther next occurrence regardless of how many triggers the farther reminder already has. Neither selection sees the other Kind's reminders at all.
4. **Diff, don't rebuild — in one pass over both Tiers:** read the currently armed ids from both Tiers, compare against the union of the two desired sets:
   - Cancel only the notifications that are in neither desired set.
   - Create only the notifications that are missing, each with its own Tier's trigger.
   - Deterministic IDs `${reminderId}-${scheduledTime}` for a dose, `nag-${reminderId}-${scheduledTime}-${index}` for a repeat-until-answered medication nag, and `task-${reminderId}-${scheduledTime}` for a task make the diff safe. The namespaces must stay disjoint: the diff sees both Tiers' armed ids, so a pass that knew about only one Tier would cancel the other's as stale.
   - Idempotent: two consecutive reschedules with unchanged data cancel and create nothing.
5. **Repeat-until-answered Nag (`nag_plan` in `packages/core/src/notifications/nag.rs`):** Medication-tier only and controlled by a device-local Settings toggle (`AppSettings.nagEnabled`, default on). Unanswered medication occurrences arm follow-up alarms at `+5`, `+15`, and `+30` minutes strictly inside the 2-hour Grace Period (`GRACE_PERIOD_MS`) without shrinking the 64-dose Medication Horizon or mutating occurrence status (`pending` stays `pending`). When a nag fires, `NotificationPoster` updates the active solo or merged slot card in place under its canonical occurrence/slot tag, alerts at most once per `(slot, nagIndex)` wave (coalescing sibling alarms via a short burst cache and `GROUP_ALERT_SUMMARY`), surfaces `"Reminder N of M"` in the card's subtext, and clears or shrinks the card automatically on answer or Grace Period expiry (`setTimeoutAfter` + `MissedSweepRunner` cleanup).
6. A dose is armed with `AlarmManager.setAlarmClock` (`AlarmClockGateway`); see the decision below. A task is armed as a WorkManager `OneTimeWorkRequest` (`WorkRequestGateway`); see ADR 0007. `RearmReceiver` re-arms both Tiers after boot.
7. When a dose's alarm fires, `AlarmReceiver` first checks whether that moment was already answered on another device (`FireTimeCheck` calling `GET /v1/events?after=<lastSeq>&limit=200` over `RelayTransport` with the Bearer token, ingesting any new events into `EventStore`, and checking `isMomentAnswered`), and stays quiet only on that positive answer (ADR 0016). `FireGate` bounds the wait at four seconds and fails open: signed out, no network, a refused or slow server, a store or library that will not load, all post the dose. The bound and the read are per moment, not per dose: Android delivers a process's alarms one at a time, each held until the last receiver finishes, so the doses of one instant share one read of it and one four-second clock, counted from the first alarm (`FireGate.process`; a later dose gets at least `LATE_FLOOR_MS`). The read is kept for 30 seconds, so a snoozed dose firing again for the same instant reads afresh. Before the check starts, the receiver arms a `DoseBackup`: the same spec on the same alarm primitive, 15 seconds out, cancelled once the dose has posted or the server has answered. If the process dies during the check, the backup fires and posts without asking. A "take another dose" prompt posts without asking and arms no backup. Every outcome is logged under `alarm`.
8. When a notification fires and the user taps it, `TapHandler` opens the answer screen with the reminder id and `scheduledTime` (`core/notifications/Tap.kt`). It is Kind-neutral: a task tap lands on the same answer screen, which already speaks both Kinds.
9. Answering writes an `OccurrenceAnswered` event to `EventStore` and triggers sync. Its id is derived from the Occurrence (`core/domain/InstanceId.kt`, ADR 0018), and CRDT projection converges identically across devices.

### The Today screen

Today has two tabs, one per Kind, and they answer different questions.

- **Medications** keeps the single-day timeline: a day bar that pages back without limit and forward to today, the day's rows in time order, the NEXT highlight on the first moment still to come, and a slot bar for doses due together. The day is `localDayBounds(now, dayOffset)`.
- **Tasks** is not one day. `assembleTasksTab` in `:core` (`core/tasks/TasksTab.kt`) gathers its rows: a projection of the task Reminders over `taskWindow` (seven local days back through day +7), the stored task rows from before that window (an old snooze nobody came back to read as missed), and one invented pending row at the latest moment of an active task that has no row there at all. `sectionTasks` (`core/tasks/TaskSections.kt`) then splits the task rows of that wider window into **Overdue**, **Due today** and **Upcoming**. Overdue is every `missed` or past-due `pending` task, however old — an unanswered task does not expire with the sweep's seven-day lookback (ADR 0015) — one row per task at its latest such moment, most overdue first. Due today is the local day minus the rows Overdue took. Upcoming is tomorrow through day +7, grouped by local day. The tab has no day bar and no NEXT highlight, because neither means anything across a week. An Overdue row says "Overdue" (display-only: the stored status stays `pending` or `missed`) and carries inline Done and Skip, which answer through `BatchAnswers` with the task's own wording. The tab badge counts Overdue plus the answerable rows of Due today; Upcoming is ahead, so it is not a badge.
- **Catch up** is reached from the More menu, not a banner. It remains the place to clear every missed occurrence of a recurring task, including the older ones Overdue hides behind its latest-miss row.

### Answering doses together

Doses due at the same moment for the same Profile can be answered in one tap, from the Today screen or from the shade. `batch_slots_with_spacing` in `packages/core` (`core/batch/Batch.kt`) is the single rule: answerable medication rows that share `(profile_id, scheduled_time)`, two or more, **partitioned deterministically by `batch_group`** whenever an active `SpacingRule` connects two reminders (ADR 0023, 0024). Tasks never join, profiles never blend, and spaced medications are never merged into the same batch.

- **Today:** a slot bar above the first row of each `(profile_id, scheduled_time, batch_group)` batch, with Take all, Snooze all and Skip all.
- **Shade:** each `(profileId, scheduledTime, batchGroup)` slot renders **at most one notification card**. A single dose posts under its canonical `medicationNotificationId` (shared by base, nag, and snooze deliveries) with the monochrome pill icon (`ic_notif_pill`) and `Take`, `Snooze`, and `Skip` actions. When two or more doses share `(profileId, scheduledTime, batchGroup)`, `NotificationPoster` consolidates them into a single `batchNotificationIdForGroup` `InboxStyle` slot card listing each dose and dosage with `Take all`, `Snooze all`, and `Skip all`, cancelling the redundant individual cards and coalescing sibling alarms so the slot alerts once per wave. Tapping a merged slot card fires `TapHandler.ACTION_BATCH` to open `SlotAnswerScreen` (`dose/slot`) for per-dose or batch answering without ever re-merging split spacing groups or blending profiles.
- **Partial & cross-device cleanup:** answering one dose of a batch shrinks the slot card in place (or restores the remaining solo dose card when only one dose remains). `NotificationsModule.dismissAnsweredElsewhere` clears shade cards for remote completions, skips, misses, and future snoozes, and `MissedSweepRunner` clears medication cards once the 2-hour Grace Period passes while leaving task cards (which keep the bell icon `ic_popup_reminder` in group `taskrx-tasks` with `Done` and `Skip`) untouched.
- **Buttons:** each is a `PendingIntent` with its own data URI carrying profile and optional batch group (`taskrx://batch/<profile>/<time>[/<group>]/<action>`, `taskrx://dose/<tag>/<profile>/<time>/<action>`, or `taskrx://task/<tag>/<profile>/<time>/<action>`), because a PendingIntent's identity ignores extras. `BatchActionReceiver` runs `BatchAnswers` with the app closed, scoping `EXTRA_WHOLE_MOMENT` strictly to `(profileId, scheduledTime, batchGroup)`. Adding, editing, or deleting a `SpacingRule` changes `SnoozeStore`'s `spacingSignature` and forces `Tier.Medication` alarms and live snoozes to re-arm with updated `batchGroup` metadata.
- **`BatchAnswers`** differs from the answer screen on purpose: a dose that already has an answer is left alone (the answer screen opens such a moment on its recorded answer, with Undo); one clock reading serves the batch so every snooze comes back together as a batch; the reschedule runs once at the end.

### The two channels

`medication_reminders` is HIGH importance so a dose bypasses Do Not Disturb and alerts audibly. `task_reminders` is DEFAULT: it sounds and appears in the shade, and does not push past DND or take over the screen. Separate channels also let a person silence their task reminders without touching their doses, which one shared channel would not allow. Both id strings are frozen — Android keys the user's per-channel overrides to them.

### Alarm decision: why `setAlarmClock`

`AlarmManager.setAlarmClock` is the strongest Android guarantee available for a scheduled notification. It is exact, wakes the device, bypasses Doze, and is the primitive the stock Clock app uses, so vendor aggressive-kill policies (Xiaomi MIUI, Oppo ColorOS, Huawei EMUI, Vivo FuntouchOS; see [dontkillmyapp.com](https://dontkillmyapp.com/)) generally respect it. `setExactAndAllowWhileIdle` is exact and survives Doze but has no such OEM resilience, and is the direct cause of the "reminder never fired" class of bug on those devices. Before the move to Kotlin this was reached through `react-native-notify-kit`; the app now calls the platform directly.

**Tradeoff (product decision):** `setAlarmClock` causes the system to render a persistent alarm-clock glyph in the status bar while any alarm is pending. With a 64-dose rolling horizon there is always at least one pending, so the icon is effectively permanent. For a medication reminder app this is judged acceptable and arguably a feature: it visibly signals that reminders are armed.

**Degradation:** if `SCHEDULE_EXACT_ALARM` is not granted, the app surfaces that as a `degraded` permission gap rather than crashing or dropping the reminder. Device case 4 covers the fallback.

### Permission model

Permissions declared in `apps/android/app/src/main/AndroidManifest.xml`:

- `POST_NOTIFICATIONS` (Android 13+ runtime permission). Requested on the signed-in path, once per run, and re-read on every foreground. Without it Android discards every notification, silently.
- `SCHEDULE_EXACT_ALARM` (user-granted special app access, following the documented Android 14+ lifecycle: declare, check `canScheduleExactAlarms()`, send the user to `ACTION_REQUEST_SCHEDULE_EXACT_ALARM`, recheck, reschedule, degrade if denied).
- `RECEIVE_BOOT_COMPLETED` (the boot receiver re-arms both Tiers).
- `WAKE_LOCK`, `INTERNET`, `ACCESS_NETWORK_STATE`.
- `CAMERA` (`android.hardware.camera`, `required="false"`) for optional NDC barcode scanning; manual NDC entry works without a camera.
- `<queries>` intent declaration for `android.speech.action.RECOGNIZE_SPEECH` so Voice Intake can check for platform speech-recognition availability on API 30+.
- **Notification access** (`BIND_NOTIFICATION_LISTENER_SERVICE`, granted through
  `ACTION_NOTIFICATION_LISTENER_SETTINGS`) for the notification-listener road. It is a
  user-granted special access with no runtime check API; `PermissionPlatform.notificationListenerAllowed()`
  reads the enabled-listeners list fresh every time. Without it the listener road is inert.

**Deliberately NOT declared: `USE_EXACT_ALARM`.** Google Play restricts it to apps whose core function is an alarm clock or calendar; medication reminders are not a verifiably approved category, and declaring it is a Play-review liability. `setAlarmClock` works with `SCHEDULE_EXACT_ALARM` alone.

The pure derivation lives in `core/notifications/PermissionState.kt`: whether to prompt (`shouldRequestNotificationPermission`) and what to say when the answer leaves reminders undeliverable (`derivePermissionGap`).

Neither half is allowed to be silent. A `blocking` gap (POST_NOTIFICATIONS refused or never granted) and a `degraded` one (exact alarms off) both render as a banner above the Today timeline, each with the button that resolves it. The remedy routes to the OS prompt, the per-app notification settings, or the alarm settings, and the platform is re-read afterwards. Device case 12 asserts the whole chain from a revoked, never-asked state through to a notification actually posting.

## Testing

- `packages/core`: pure Rust domain, golden fixture suites (`tests/golden.rs`, 11 domain suites), HLC/crypto/CRDT/fuzz convergence tests (`tests/event_engine.rs`), and contract tests (`cd packages/core && cargo test && cargo clippy --all-targets -- -D warnings`), including DST edge cases (`time/local_day.rs`).
- `apps/relay`: integration and unit tests covering auth challenge/verify/revoke, event push/pull idempotency, SSE live stream, JMAP mailbox poller sealing, RxNorm proxy, and Convex export migration (`cd apps/relay && cargo test && cargo clippy --all-targets -- -D warnings`).
- `apps/android/core`: JUnit 5 facade tests run at `TZ=UTC` against the host-built `libtaskrx_core.so` (`:core:buildHostRustCore` + `jna.library.path`), with Kover enforcing 100% line and branch coverage on the Kotlin facade (`./gradlew :core:test :core:koverVerify`, excluding `uniffi.*` generated glue).
- `apps/android/app`: JVM unit tests with Robolectric (`./gradlew :app:testDebugUnitTest`). They load the host `libtaskrx_core.so` (sharing `uniffi.` and `com.sun.jna.` in the parent JVM classloader via `org.robolectric.packagesToNotAcquire`), verify zero-data-loss v1→v4 Room migrations (`SafeMigrationNoDataLossTest`, `RoomToEventStoreMigratorTest`), `RelaySyncCoordinator` & `RelayHttpClient` loopback HTTP/SSE sync, `MasterKeyStore`, reschedule diff and Tier arming, missed sweep persistence, Adherence/Refill reads, and permission gates.
- `apps/desktop`: Rust workspace tests + clippy (`cd apps/desktop && cargo test && cargo clippy --all-targets -- -D warnings`) and Qt6 offscreen `ctest` suite (`apps/desktop/qt/bin/test`, plus `qmllint`).
- `apps/android/scripts/notification-harness.sh`: an adb-driven bash script. `--all` runs the nine local-only cases (killed-app, `setAlarmClock` primitive in use, Doze, exact-alarm-denied fallback, boot reschedule, 30-med stress, weekly schedule, task-Tier delivery, task flood vs dose), `--auth` the signed-in ones, and case 12 is signed-in and excluded from `--all` because it revokes the POST_NOTIFICATIONS grant every other delivery case depends on. Case 14 (`notice_intake`) is signed-in and drives a notice through the real intake: stored, then a duplicate, then a different one stored. It emits JSON to `.omo/evidence/`. See `docs/poc-results.md` for the verdicts and the rig preconditions (the app must be signed out, and cases 3 and 5 need separate invocations because each leaves the keyguard up).
- The harness deep link `taskrx:///harness/<action>/<id>/<delayMs>/<nonce>` and the code behind it exist only in debug builds (`app/src/debug`). Notifications are local, so the harness works on a fresh install without signing in.

The gate commands are in the README.

## Security

- **End-to-end encryption (`e2ee_v1` / `sealed_notice_v1`):** All reminders, instances, notices, and watched sources are encrypted client-side with ChaCha20-Poly1305 derived from the user's `TRXK-...` Master Recovery Key before leaving the device. The relay server stores only opaque ciphertext, nonces, and HLC metadata.
- **Passwordless auth & revocable device tokens:** `taskrx-relay` emails 6-digit single-use verification codes (max 5 attempts, 10-minute TTL) and issues revocable per-device Bearer tokens (`trx_<32B base64url>`) stored as SHA-256 hashes.
- **Device secret storage:** Android seals the Recovery Key and Relay session in `MasterKeyStore` using a non-exportable `AndroidKeyStore` AES-256-GCM key; Desktop stores credentials in the OS Secret Service keyring (`service: "taskrx-desktop"`, `account: "relay-session"`).
- No secrets are committed. Relay runtime tokens live in the server environment (see `infra/relay`); Android's `RELAY_URL` comes from the ignored `apps/android/local.properties`.
- Release builds refuse cleartext HTTP; only the debug manifest allows it.
- The harness deep link exists only in debug builds, so it is not in a release APK.
- **Notices & sealed envelopes:** Device-side `NoticeIntake` keeps only source, title, and up to two date-bearing sentences before encrypting; the Relay's JMAP poller selects up to two spans, discards the email body, and immediately seals the `NoticeRecorded` event with the user's X25519 `mailbox_pubkey` so zero plaintext notice content is ever written to the relay `events` table.
- **Notification access is a broad permission.** The listener receives every notification; it stores a package name from each, and reads text only from an app the person approved. The Settings copy says so.
- **The mailbox token** (`JMAP_TOKEN`) is a deployment-wide environment variable, never in the database, and the poll is a no-op without it.

## Implemented companion & deferred items

- **Desktop Companion (`apps/desktop`)**: built on `packages/core` (ADR 0016, 0018, 0019, 0020) using `taskrx-desktop-service`, `taskrx-desktop-ffi`, and C++20/Qt6 Quick (`apps/desktop/qt/`). Opens a per-user encrypted SQLite WAL `EventStore` offline-first, syncs over HTTP + SSE with `taskrx-relay`, never delivers notifications, and derives occurrence Instance IDs identically (UUIDv5).
- **Deferred**:
  - iOS. Shared domain rules and E2EE event store live in `packages/core` with UniFFI bindings, keeping a future Swift client straightforward.
  - A web client.
  - Drug interaction checking.
  - Push notifications (currently local-only; caregiver alerts via FCM deferred).
  - A forward-to-TaskRx email address for notices; the three intake roads cover where notices arrive (ADR 0014).

### Taking a medication as needed

A medication can be taken **as needed** (ADR 0010): the Schedule variant `AsNeededTimes(minGapMinutes, maxPer24h?)`, which has no Occurrences. `asNeededStatus` in `:core` reads the moments its doses were taken (Completed Instances) and says when the next is allowed. Today shows each as a card at the top of the Medications tab only once a dose is allowed, and for an hour after that moment; before then it stays off the screen, and the card carries a single Take button. Log a dose shows when each as-needed medication was last taken and when the next is allowed. The notification scheduler arms one "you can take another dose" prompt at that moment (id `ready-<reminderId>-<readyAt>`, Medication Tier) and arms nothing once it has passed. Its Take button records a dose through `DoseRecorder`; Skip writes nothing. Adherence leaves these medications out.

### Pausing

A medication can be paused (ADR 0009) from the Reminders screen: from now or a later day, until a chosen day or until the person resumes. A pause is a window on the Reminder (`pauses`), and `nextOccurrences` leaves out every moment inside one, so the Horizon, the timeline, the Missed sweep, Catch up and the refill projection all agree without each knowing about it. Pausing and resuming reschedule the notifications straight after, like Stop. Resuming ends the window at that moment rather than deleting it, so the sweep's seven-day lookback does not turn the paused doses into Missed ones.

### Recording a dose nobody scheduled

"+ Dose" on Today opens a list of every medication (stopped ones last). Picking one records a Completed Reminder Instance at a time today, defaulting to now; a time that has not happened yet is refused. The timeline already shows an Instance the Schedule did not predict. There is no "unscheduled" flag, so such a dose counts as Completed toward Adherence like any other.

### Complex regimens, multi-profile, spacing rules, timezones, and anchored plans (ADRs 0021–0024)

- **Variable doses & supply projection (ADR 0021):** `TimeDose` allows different unit counts per scheduled time; `Completed` instances freeze `units_consumed` so later schedule edits never rewrite past supply math; `project_supply_needed` calculates exact trip/packing needs over any date range.
- **Cycle & Phased regimens (ADR 0022):** `ScheduleTimes::Cycle` models repeating active/rest-day schedules anchored to a civil date (e.g., 21 on / 7 off). `ScheduleTimes::Phased` models finite multi-stage schedules (tapers, loading doses); once the final stage ends, derived status becomes `CourseCompleted` rather than emitting `Missed` verdicts.
- **Multi-profile commitments (ADR 0023):** Every Reminder carries an immutable `profile_id` (defaulting silently to `"self"` for single-person accounts). Adherence, refill reconciliation, batch slots, shade notifications, spacing rules, and plans are strictly profile-scoped and never blend across profiles.
- **Spacing Rules, `TimezonePolicy`, and Anchored Plans (ADR 0024):**
  - `SpacingRule` splits shared batches automatically across Today and the Android notification shade and exposes non-clinical arithmetic wait state (`spacing_status`) without drug-interaction adjudication.
  - `TimezonePolicy` lets calendar schedules follow the device clock (`FollowLocalClock`) or stay pinned to a fixed IANA zone (`FixedZone { zone_id }`) across travel, falling back safely to the device zone on unknown IDs.
  - Anchored `Plan` coordinates multi-reminder routines around a named anchor `T0` by emitting human-approved `PlanProposal`s (`plan_proposals` -> `apply_plan_proposals`), keeping `next_occurrences` single-reminder pure and preserving ADR 0014's ban on external notices moving medications.

### Intake, Lookup, Templates, Appointments & Ergonomics

- **NDC Barcode Scan:** `parse_ndc_barcode` in `packages/core/src/barcode/` normalizes 10/11-digit NDCs, UPC-A, EAN-13, GTIN-14, and GS1 DataMatrix/GS1-128 payloads without silently guessing ambiguous 10-digit layouts. Android combines CameraX + ML Kit barcode scanning with the Relay's authenticated `GET /v1/rxnorm/ndc` candidate picker and a manual NDC fallback.
- **Manufacturer Label / Pill Images:** The Relay proxies official NLM DailyMed label images by numeric `rxcui` (`GET /v1/rxnorm/image`, same-origin redirect guard, 5 MiB cap). Android caches fetched bytes locally on disk (`cacheDir/pill_images/<rxcui>`) for the Edit Reminder and Answer screens and degrades silently when offline or unavailable.
- **E2EE Synced Templates:** `TemplateUpserted` and `TemplateDeleted` events replicate reusable Medication and Task presets across Android and Desktop Companion (`Save as template` / `From template`) without introducing separate scheduling semantics.
- **Appointments & Local Contacts:** Following ADR 0001, an appointment is a `Task` reminder tagged `"appointment"`. Android provides an Appointments screen backed by a device-local `DoctorContactsStore` (never synced) with one-tap `tel:` and `geo:` intents; Desktop Companion provides an Appointments filter and add preset.
- **Voice Intake, Theme Override & Android i18n:** Android supports speech-to-text intake (`ACTION_RECOGNIZE_SPEECH` feeding `:core`'s `ReminderParser`, always reviewed before saving), a device-local 3-way theme override (`System / Light / Dark`), and externalized UI string resources (`res/values/strings.xml` + `strings_screens.xml`; the natural-language parser lexicon remains English).

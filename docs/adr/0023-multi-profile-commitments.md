# A Profile separates whose commitment it is from who holds the account

**Status:** Accepted  
**Extends:** [ADR 0003](./0003-two-tier-notification-delivery.md), [ADR 0016](./0016-the-desktop-is-a-companion-not-a-deliverer.md), [ADR 0018](./0018-an-instance-id-is-derived-from-its-occurrence.md), [ADR 0020](./0020-self-hosted-e2ee-event-relay.md)

TaskRx currently has only `user_id`, which identifies the signed-in Relay account (`users` and `events` in `apps/relay`, `MasterKey` ownership in `packages/core/src/events/`). That forces a single-account owner managing commitments for others — a child, an aging parent, or a pet — to either mix everyone's doses into one timeline, one Adherence statistic, and one "Take all" batch, or create separate Recovery Keys and sign in and out of separate accounts.

## Decision

### 1. `Profile` aggregate and `profile_id` separate from `user_id`

- Introduce a `Profile` entity (`id`, `user_id`, `name`, `active`, `created_at`, `updated_at`) projected deterministically from encrypted `DomainEvent`s (`ProfileUpserted` / `ProfileArchived`) inside `ProjectionState`.
- `user_id` remains the cryptographic / Relay account owner (`LocalUserAdopted` continues to rebind `user_id`); `profile_id` identifies *whose* commitment a Reminder belongs to within that account.
- `Reminder` gains `#[serde(default = "default_profile_id")] pub profile_id: String`, defaulting to `"self"` whenever absent. `ScheduledOccurrence`, `TimelineRow`, and `NotificationSpec` likewise carry `profile_id`.
- **Zero-migration default:** All existing encrypted events, Room v4 imports, Convex migrations, and single-user accounts carry no `profileId` on the wire and project cleanly onto `"self"` with zero SQLite table migration or data backfill.

### 2. Immutable `profile_id` on `Reminder`; `ReminderInstance` and `instance_id_for` stay unchanged

- A Reminder's `profile_id` is fixed at creation (`ReminderCreated`) and is **not mutable** in `ReminderEventPatch`, for the same reason `kind` is immutable: moving a medication from one person to another is stopping the old Reminder and creating a new one, never silently reassigning another person's historical adherence log.
- **`ReminderInstance` does NOT carry `profile_id`**, and `instance_id_for(reminder_id, scheduled_time)` (ADR 0018) remains completely unchanged (`UUIDv5` of `"<reminderId>@<scheduledTime>"`). Because `reminder_id` already uniquely binds to one Reminder and its immutable `profile_id`, keeping `ReminderInstance` free of redundant `profile_id` avoids duplicating ownership on every answer event and keeps two-device convergence byte-for-byte compatible.

### 3. Batching and Android shade isolation by `(profile_id, scheduled_time)`

- `batch_slots` (`packages/core/src/batch/mod.rs`) groups answerable medication rows by **`(profile_id, scheduled_time)`** instead of `scheduled_time` alone. Two doses at 08:00 for two different Profiles are never combined into one "Take all" tap.
- `batch_notification_id` disambiguates non-default profiles (`batch-{profile_id}-{scheduled_time}` while keeping `batch-{scheduled_time}` for `"self"`, or migrating cleanly).
- Android `NotificationPoster.doses`, `BatchActionReceiver`, and `PendingIntent` data URIs (`taskrx://$scope/$profileId/$time/$action`) scope by `profile_id` so concurrent batches for different Profiles at the same instant neither overwrite each other in the notification shade nor get swept together by `EXTRA_WHOLE_MOMENT`.

### 4. Per-Profile Adherence, Refill reconciliation, and device-global Horizons

- **Adherence:** `compute_adherence` filters `instances` through parent `Reminder.profile_id` so one dependent's skipped doses never dilute another's Adherence.
- **Refill reconciliation collision fix:** `reconcile_refills` (`packages/core/src/refill/reconcile.rs`) currently keys `standing_by_name` solely by `"Refill <name>"`, and `plan_refill` (`packages/core/src/refill/planner.rs`) omits `profile_id`. `reconcile_refills` keys standing Refill Reminders by **`(profile_id, name)`**, and `plan_refill` propagates `medication.profile_id` onto each raised Refill Backlog task so two Profiles sharing a medication name never collide.
- `project_timeline`, `assemble_tasks_tab`, and `project_supply_needed` filter or scope by `profile_id`.
- **Device-global Horizons:** The phone's OS notification Horizons (`select_medication_horizon` at 64, `select_task_horizon` at 32) remain **device-global across all active Profiles**, because Android's alarm and work budgets belong to the device process rather than per Profile.

### 5. Profile-prefixed notifications only when `> 1` active Profile exists

- When only one active Profile exists (the default `"self"` experience), notification titles, bodies, and Today chrome stay completely unchanged — zero visual noise for single-person users.
- When **more than one active Profile exists**, notification titles (`medication_spec`, `task_spec`, `as_needed_ready_spec`, `snooze_spec`, and batch titles) prefix the Profile's display name (for example, `"[Mom] Atorvastatin"`) so lock-screen alerts immediately tell the caregiver whose dose is due.

### 6. Sequencing after Phase 2 and before Phase 4

- Multi-Profile (Phase 3) lands **after** Complex Regimens (ADR 0022 / Phase 2) and **before** Spacing Rules & Plans (ADR 0024 / Phase 4). Phase 2 touches only `ScheduleTimes`, `occurrences.rs`, and schedule editors, whereas Phase 3 cuts across `EventStore`, `TimelineRow`, `batch_slots`, Android `NotificationPoster` PendingIntent URIs, `AdherenceReader`, `reconcile_refills`, and nearly every Android and Desktop screen. Landing Phase 3 after Phase 2 avoids stalling Phase 2 behind a whole-app UI/notification refactor while ensuring Phase 4's `SpacingRule` and `Plan` are `profile_id`-scoped from day one.
- Relies on Phase 1's two-step `open_envelope` `DomainEvent::Unknown` forward-compatibility path (ADR 0021) so older clients persist `ProfileUpserted` / `ProfileArchived` events safely without losing `last_server_seq` on `taskrx-relay`.

## Considered Options

- **Putting Multi-Profile before Complex Regimens (Phase 2):** Rejected. Stalls `Cycle`/`Phased` behind cross-cutting `EventStore`, notification PendingIntent, and UI refactoring while yielding zero overlap benefits.
- **Adding `profile_id` onto `ReminderInstance`:** Rejected. Redundant with `Reminder.profile_id` (since `reminder_id` already has immutable `profile_id`), bloats every `OccurrenceAnswered` event, and complicates legacy migration for zero gain.
- **Using separate Relay accounts and switching `MasterKey`s:** Rejected. Breaks device-global OS Horizon arming (a signed-out account's alarms would not fire) and forces constant key switching.
- **Using `tags` on Reminders to simulate people:** Rejected. Tags are mutable cosmetic labels; they cannot enforce immutable ownership, prevent cross-person `batch_slots` "Take all" taps, or disambiguate `"Refill <name>"` tasks.

## Consequences

- Single-profile users experience zero migration and identical UI/notification copy.
- Multi-profile households get isolated timelines, Adherence, Refill reconciliation, supply counts, and `(profile_id, scheduled_time)` notification batches while sharing one `EventStore` and `taskrx-relay` sync stream.
- All Reminders under a Profile share the account's `MasterKey`; Profile separation is organizational, not a cryptographic ACL.

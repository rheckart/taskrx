# An Occurrence carries its own dose, and Refill walks the schedule

**Status:** Accepted  
**Extends:** [ADR 0008](./0008-a-taking-can-be-undone-by-the-person.md), [ADR 0009](./0009-a-pause-is-a-window-not-a-stop.md), [ADR 0019](./0019-single-rust-core-and-qt6-desktop.md), [ADR 0020](./0020-self-hosted-e2ee-event-relay.md)

TaskRx originally kept one constant dose size per Reminder (`pills_per_dose: Option<f64>`). That single assumption leaked into three places:

1. `ScheduledOccurrence` (`packages/core/src/schedule/occurrences.rs`) carried no unit count at all.
2. `ProjectionState::build_reminder` (`packages/core/src/events/projection.rs`) subtracted `completed_after * per_dose` from the `SupplySet` anchor, so editing `pills_per_dose` later silently rewrote how many pills past takings had spent, and recording a half-dose or double-dose could not update supply accurately.
3. `project_refill` (`packages/core/src/refill/projection.rs`) divided `pills_remaining / pills_per_dose` into an integer occurrence count and indexed directly into `next_occurrences`, which fails whenever future Occurrences spend different quantities (for example, split morning/evening doses or tapering phases in ADR 0022), and offered no way to ask how many units are needed for a travel or calendar window.

## Decision

### 1. Each Occurrence carries `dose_units`

- `ScheduledOccurrence` adds `pub dose_units: Option<f64>` (`packages/core/src/schedule/occurrences.rs`).
- For medications, `dose_units` is populated from the schedule step's dose (or `reminder.pills_per_dose` when finite and `> 0.0`); for tasks or medications with no positive finite dose size, it is `None`.
- Because `f64` does not implement `Eq`, `ScheduledOccurrence` drops `Eq` while keeping `PartialEq`, matching `Reminder`. UniFFI 0.29 exports `Option<f64>` directly.

### 2. `units_consumed` is frozen at completion time

- `ReminderInstance` (`domain/reminder.rs`), `DomainEvent::OccurrenceAnswered` and `LegacyInstance` (`events/model.rs`), `AnswerOccurrenceInput` (`events/store.rs`), `AnswerRecord` (`events/projection.rs`), and `FfiAnswerOccurrenceInput` (`ffi.rs`) gain `#[serde(default, skip_serializing_if = "Option::is_none")] pub units_consumed: Option<f64>`. All four public/wire types (`ScheduledOccurrence`, `ReminderInstance`, `LegacyInstance`, and `FfiAnswerOccurrenceInput`) drop `Eq` while keeping `PartialEq`.
- Existing encrypted `WireEvent` payloads and legacy Room/Convex JSON fixtures that omit `unitsConsumed` deserialize cleanly with `units_consumed: None`.
- `EventStore::answer_occurrence` sanitizes `units_consumed.filter(|u| u.is_finite() && *u > 0.0)` without auto-filling `None`, preserving explicit vs. legacy distinction.
- When a person marks an Occurrence `Completed`, the client freezes the actual quantity consumed into `units_consumed` (an explicit override when logged differently, otherwise the Occurrence's `dose_units` or `reminder.pills_per_dose`). Subsequent edits to `pills_per_dose` never rewrite historical consumption.
- **Preserving frozen units across `ChangeCompletedTime`:** When `InstanceAcc::project` (`events/projection.rs`) applies a higher-HLC `Completed` event whose `units_consumed` is `None` (such as `ChangeCompletedTime`), it preserves the latest non-superseded `Completed` answer's `Some(units_consumed)` instead of dropping it to `None`, and exposes `units_consumed` on `ReminderInstance` only when the winning status is `Completed`. Android's `ReminderInstancesRepository.changeCompletedAt` likewise preserves `unitsConsumed`.
- `OccurrenceReopened` (ADR 0008, ADR 0020) causally supersedes prior `OccurrenceAnswered` event IDs for that Instance, so undoing a completion automatically refunds that Instance's exact frozen `units_consumed`.

### 3. Exact deterministic PN-counter in `ProjectionState::build_reminder`

- Instead of `completed_after * per_dose`, `ProjectionState::build_reminder` collects all active (non-superseded) `Completed` Instances whose `winning_key > anchor.key`, **sorts them deterministically** (by `winning_key` / `instance_id`, since `instances_by_reminder` is a `HashSet<String>` whose iteration order is non-deterministic for floating-point summation), and sums:
  `p.instance.units_consumed.filter(|u| u.is_finite() && *u > 0.0).unwrap_or(per_dose)`
  where `per_dose` is `pills_per_dose.filter(|p| p.is_finite() && *p > 0.0).unwrap_or(DEFAULT_PILLS_PER_DOSE)` (`1.0`). Guarding `is_finite()` avoids `INFINITY` corruption.
- Binary floating-point dust (such as `0.3 - 0.1 - 0.1 - 0.1`) is cleaned (`round(v * 1e6) / 1e6` when inputs `>= 1e-6` and `v.abs() < 1e9`, consistent with `supply_after_refill` in `packages/core/src/refill/supply.rs`) and clamped at `>= 0.0`.
- Mixed legacy (`None`) and explicit (`Some`) Instances under one `SupplySet` anchor converge identically regardless of event delivery order or hash iteration order.

### 4. Walk-based `project_refill` with relative tolerance and horizon parity

- `project_refill` checks `pills_per_dose.filter(|p| p.is_finite() && *p > 0.0)` first for `NoDoseSize` parity, then requests `REFILL_PROJECTION_MAX_OCCURRENCES + 1` (`513`) Occurrences from `next_occurrences` (not `(pills_remaining / pills_per_dose).floor() + 1`, because variable doses with `dose_units < pills_per_dose` can span more Occurrences than uniform division predicts).
- A pure `project_refill_over_occurrences` helper walks `occurrences.iter().enumerate()` up to `REFILL_PROJECTION_MAX_OCCURRENCES` (`512`), deducting `dose_units.filter(|u| u.is_finite() && *u > 0.0).unwrap_or(pills_per_dose)` using a **relative tolerance `tol = cost * 1e-9`** (never a flat `+ 1e-9`, so `0.0` remaining with a `1e-10` dose never counts as covered, while `0.3` covers three `0.1` doses), and cleaning float dust after subtracting `cost` when `cost >= 1e-6` and `remaining < 1e9`.
- If occurrence `i` (including `i == 512`) cannot be covered (`remaining + tol < cost`), `occurrences_remaining = i as i64` and `runs_out_at = Some(occurrences[i].fire_at)`.
- **Early-stop parity invariant:** If all returned Occurrences are covered without running out (including `i == 512` covered, or when `None`, `AsNeeded`, `Once`, an open `PauseWindow` from ADR 0009, or the schedule horizon stops emission early), `runs_out_at` is `None`, `days_remaining` is `None`, `needs_refill` is `false`, and `occurrences_remaining = covered.saturating_add(tail_from_remaining)` where `tail_from_remaining` computes `((remaining + tail_tol) / pills_per_dose).floor() as i64` (saturating for extreme ratios such as `1e300 / 1e-10`), preserving exact parity with all existing golden cases.

### 5. Travel and window packing via `project_supply_needed`

- `packages/core/src/refill/projection.rs` adds `SupplyNeed` (`uniffi::Record`, `PartialEq` without `Eq`: `reminder_id`, `name`, `dosage`, `occurrence_count: i64`, `units_needed: f64`, `pills_remaining: Option<f64>`, `shortfall_units: Option<f64>`) and pure `project_supply_needed(reminders: &[Reminder], from_ms: i64, to_ms: i64, tz: &TimeZone) -> Vec<SupplyNeed>`, exported via `crate::ffi` with `resolve_tz` validation.
- `[from_ms, to_ms]` is inclusive on both ends (returning empty when `to_ms < from_ms`). Because `next_occurrences` excludes `from_ms` and caps `Daily` at 60 days / `Weekly` at 56 days (golden-pinned), `project_supply_needed` passes `from_ms.saturating_sub(1)` into an internal horizon-spanning `occurrences_in_window` walk in `schedule/occurrences.rs` filtered to `<= to_ms`, so 90-day travel windows do not truncate `Daily` or `Weekly` schedules while leaving `next_occurrences` golden caps untouched.
- Includes only active scheduled medications (`kind == Medication && active`, excluding `None` and `AsNeeded`, and omitting entries whose `occurrence_count == 0` inside `[from_ms, to_ms]`), falls back `dose_units` to `DEFAULT_PILLS_PER_DOSE` (`1.0`), cleans `units_needed` before computing `shortfall_units` (`None` when `pills_remaining` is `None`/non-finite, else `Some(0.0)` when `units_needed <= rem.max(0.0) + units_needed * 1e-9`, otherwise `Some(clean(units_needed - rem.max(0.0)))`), and sorts deterministically by `(name.to_lowercase(), name, reminder_id)`.

### 6. E2EE forward-compatibility via two-step `open_envelope` decode

- Before Phase 2–4 events (`Cycle`, `Phased`, `Profile`, `SpacingRule`, `Plan`) ship over `taskrx-relay`, older/Phase 1 clients must ingest unknown encrypted events without rejecting them and advancing `last_server_seq` past them (or failing `EventStore::open` on stored rows).
- `events/model.rs` adds `#[serde(skip_serializing)] DomainEvent::Unknown`, which `ProjectionState::apply` treats as a no-op. Local writes (`MasterKey::encrypt_event`, `seal_notice_envelope`, `EventStore::append_local` / `append_local_batch`) reject `DomainEvent::Unknown` with `EventError::InvalidState`, and `ingest_remote` keeps `sealed_notice_v1` restricted strictly to `DomainEvent::NoticeRecorded`.
- `open_envelope` (`events/crypto.rs`) decodes in two steps: first strict `serde_json::from_slice::<DomainEvent>(&plaintext)`; on error, **only for `EVENT_KIND_E2EE_V1`** (never `sealed_notice_v1`), it inspects `serde_json::Value`:
  - Unknown event `"type"` tags decode to `Ok(DomainEvent::Unknown)` while keeping the original ciphertext verbatim in SQLite `events`, so upgrading the client later replays the full event cleanly.
  - Known `"reminderCreated"` or `"reminderFieldUpdated"` events whose `"schedule"` (or `"patch"."schedule"`) carries an unrecognized `"type"` tag temporarily substitute `{"type":"none"}` during read-path decoding (leaving stored ciphertext untouched) and re-parse into `DomainEvent`.
  - Strict `serde_json::from_str::<ScheduleTimes>` stays unchanged (no `#[serde(other)]` on `ScheduleTimes::None`) so invalid local or FFI schedule writes still fail strictly.

## Considered Options

- **Keep multiplying `completed_after * pills_per_dose`:** Rejected. Cannot express variable per-occurrence doses and corrupts history whenever `pills_per_dose` changes.
- **Emit separate `SupplyAdjusted` events alongside `OccurrenceAnswered`:** Rejected. Breaks single-event atomicity on `Completed` and complicates `OccurrenceReopened` refunds (ADR 0020).
- **Use flat `1e-9` tolerance or reuse `next_occurrences` directly for `project_supply_needed`:** Rejected. Flat `1e-9` miscounts near-zero remaining supply against tiny doses, and `next_occurrences`'s 56/60-day golden caps would silently undercount multi-month packing windows.
- **Add `#[serde(other)]` directly on `ScheduleTimes::None`:** Rejected. Putting `#[serde(other)]` on `ScheduleTimes` weakens strict validation on local writes and API boundaries; the two-step `open_envelope` decode keeps `ScheduleTimes` strict while protecting `e2ee_v1` sync reads.

## Consequences

- `ScheduledOccurrence`, `ReminderInstance`, `LegacyInstance`, `FfiAnswerOccurrenceInput`, and `SupplyNeed` drop `Eq` while keeping `PartialEq`.
- Refill forecasts and travel packing share the same occurrence-level dose arithmetic in `packages/core`, with zero duplication in `:app` or `apps/desktop`.
- Older clients ignore the optional `unitsConsumed` field on `OccurrenceAnswered` via `serde(default)` without crashing, though their local projection falls back to `pills_per_dose` until updated.

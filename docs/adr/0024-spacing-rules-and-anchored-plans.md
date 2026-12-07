# Spacing Rules and anchored Plans stay user-declared commitments, not clinical adjudication

**Status:** Accepted  
**Extends:** [ADR 0010](./0010-an-as-needed-medication-has-no-occurrences.md), [ADR 0013](./0013-a-move-is-an-override-on-one-occurrence.md), [ADR 0014](./0014-a-notice-is-evidence-not-a-commitment.md), [ADR 0019](./0019-single-rust-core-and-qt6-desktop.md), [ADR 0023](./0023-multi-profile-commitments.md)

Three real scheduling needs remain after variable doses, complex regimens, and profiles:

1. **Separating incompatible times:** People often know from a label or pharmacist that two medications should be taken hours apart (e.g., thyroid hormone 4 hours apart from calcium). Putting them in the same 08:00 "Take all" batch invites taking them together by mistake, yet TaskRx refuses on principle (`CONTEXT.md`) to adjudicate drug interactions.
2. **Travel across timezones:** Calendar schedules (`Daily`, `Weekly`, `Monthly`, `Cycle`, `Phased`) resolve against the device's local clock by default, which is right for breakfast or bedtime routines, but wrong for a dose or appointment pinned to a fixed home/clinic timezone.
3. **Coordinated multi-reminder schedules:** A multi-step prep or recovery routine shares one anchor moment `T0` (e.g., procedure day minus 2 days, minus 1 day, day 0), and shifting `T0` should re-propose the coordinated times without coupling `next_occurrences` across Reminders.

## Decision

### 1. Profile-scoped, user-declared `SpacingRule` and automatic `batch_slots` split

- A `SpacingRule` (`id`, `profile_id`, `reminder_a_id`, `reminder_b_id`, `min_gap_minutes`, optional `label`, `active`, `created_at`, `updated_at`) is scoped to one `profile_id` (ADR 0023) and expresses a **user-declared minimum separation** between two Reminders — structurally identical to how `AsNeeded` (ADR 0010) expresses a user-entered gap without clinical authority.
- **Zero clinical adjudication:** TaskRx carries no drug-interaction database, performs no RxNorm interaction checking, and emits no medical safety claims or "safe to take" verdicts. A `SpacingRule` reports only the arithmetic of what the person declared.
- **Automatic `batch_slots` split & Android shade safety:** `batch_slots` (`packages/core/src/batch/mod.rs`) never combines two medication rows into the same batch if an active `SpacingRule` connects them, even when they share `(profile_id, scheduled_time)`. Because Android `NotificationPoster.doses` and `BatchActionReceiver` (`EXTRA_WHOLE_MOMENT`) currently collect all `EXTRA_DOSE` notifications sharing `scheduledTime` in the shade, `NotificationSpec`, `batch_notification_id`, and `NotificationPoster` carry a deterministic `batch_group` (or exclude spaced medications from shade batching) so Android never silently re-merges a batch that `batch_slots` split.
- A pure `spacing_status` read helper computes from Completed Instances whether a recently taken dose still leaves its spaced partner inside `min_gap_minutes`, paralleling `as_needed_status` (ADR 0010).

### 2. `TimezonePolicy` (`FollowLocalClock` | `FixedZone`)

- `Reminder` gains `#[serde(default)] pub timezone_policy: TimezonePolicy`, with variants:
  - **`FollowLocalClock`** (default): calendar schedules resolve wall-clock times in the device's current `TimeZone`. Existing Reminders with no field default here with zero migration.
  - **`FixedZone { zone_id: String }`**: calendar schedules resolve wall-clock times in the fixed IANA timezone (`time::zone` / `resolve_tz`), so crossing timezones keeps the commitment pinned to that zone's civil calendar and DST rules rather than shifting with the traveler's clock.
- `effective_zone(reminder, device_tz)` resolves inside `occurrences.rs`, **falling back to `device_tz` if a synced `zone_id` is unrecognized** (for example, an older tzdb), keeping single-reminder evaluation pure, deterministic, and crash-free across `next_occurrences`, `latest_occurrence_before`, `project_timeline`, `project_refill`, and `project_supply_needed`. (`Interval` remains elapsed-time based and already timezone-invariant.)

### 3. Anchored `Plan` generating human-approved Proposals (extending ADR 0014)

- A `Plan` is a named, `profile_id`-scoped anchor (`id`, `profile_id`, `name`, `anchor_at` / civil anchor, and plan steps/links) associating coordinated Reminders with one start moment `T0`.
- **Single-reminder `next_occurrences` purity stays intact:** `next_occurrences(reminder, ...)` continues to take a single `&Reminder` (`docs/architecture.md` rule 4) and never joins `Plan` rows or inspects sibling Reminders.
- **Boundary with ADR 0014:** External `Notice`s (emails, app notifications, shares) **still never move medications** — ADR 0014's clinical-schedule guard remains absolute for outside messages. By contrast, when the user creates or shifts their own `Plan` anchor `T0`, a pure planner emits **Proposals** reusing ADR 0014's confirm-before-apply pattern ("nothing changes a Reminder by itself"). Once the person explicitly approves those Proposals, concrete Reminder schedules or `OccurrenceOverride`s (ADR 0013) are written as ordinary events.
- Once approved, Horizon selection, Missed sweep, Undo, and Refill evaluate ordinary standalone Reminders with zero runtime coupling to `Plan`.
- Relies on Phase 1's two-step `open_envelope` `DomainEvent::Unknown` forward-compatibility path (ADR 0021) so older clients preserve synced `SpacingRule` and `Plan` events cleanly over `taskrx-relay`.

## Considered Options

- **Bundling an RxNorm/clinical drug-interaction checker:** Rejected. Violates `CONTEXT.md` Scope ("TaskRx is a reminder app that logs. It is not a health record"); incomplete or stale clinical rules create silent false-negative harm.
- **Splitting `batch_slots` in `:core` while leaving `NotificationPoster` keyed solely by `scheduledTime`:** Rejected. `EXTRA_WHOLE_MOMENT` in `BatchActionReceiver` would silently re-merge spaced doses back into one shade batch.
- **Dynamically computing offsets from a `Plan` inside `next_occurrences`:** Rejected. Breaks single-reminder schedule purity (`docs/architecture.md` rule 4), complicates offline alarm arming and `Undo`, and causes silent shifts whenever an anchor changes without explicit user approval.
- **Implementing `FixedZone` by converting schedules into `Interval`:** Rejected. A fixed IANA zone like `America/New_York` still observes its own DST calendar rules, which fixed elapsed hours cannot preserve.

## Consequences

- `SpacingRule` gives users deterministic protection against accidental same-moment batching (on both Today and the notification shade) without turning TaskRx into clinical decision support.
- `TimezonePolicy` handles international travel safely (including unknown-zone fallback) without altering stay-at-home schedules.
- `Plan` extends ADR 0014's confirmation workflow to user-authored anchors while preserving ADR 0014's ban on external notices moving medications.

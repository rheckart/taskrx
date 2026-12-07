# Complex regimens live in ScheduleTimes as bounded, civil-anchored Cycles and Phases

**Status:** Accepted  
**Extends:** [ADR 0009](./0009-a-pause-is-a-window-not-a-stop.md), [ADR 0011](./0011-explicit-state-machines.md), [ADR 0012](./0012-monthly-clamps-to-the-last-day.md), [ADR 0019](./0019-single-rust-core-and-qt6-desktop.md), [ADR 0021](./0021-variable-dose-occurrences-and-walk-refill.md)

The existing `ScheduleTimes` variants (`Daily`, `Interval`, `Weekly`, `Monthly`, `Once`, `None`, `AsNeeded`) cover steady routines and single moments, not regimens whose cadence turns on and off or steps through stages:

- **Repeating cycles:** e.g., 21 active days followed by 7 rest days (or pulsed weekly/biweekly blocks).
- **Finite phased regimens:** e.g., a 15-day prednisone taper (3 units/day for 5 days, 2 units/day for 5 days, 1 unit/day for 5 days, then finished) or a loading schedule followed by maintenance.

Modeling these as chained `Once` reminders or asking the user to remember to tap Stop after the last taper day breaks continuity of history and supply, and leaves a recurring Reminder emitting phantom `Missed` verdicts once the course is over.

## Decision

### 1. Two new `ScheduleTimes` variants with flat `PhaseRule`

`packages/core/src/domain/schedule.rs` adds two variants to `ScheduleTimes`:

- **`ScheduleTimes::Cycle`:** repeating active/off calendar cycle anchored on a civil date (`anchor_date: String`, `"YYYY-MM-DD"`), `active_days`, `off_days`, `times: Vec<String>`, and optional cycle `dose_units` (or distinct off-day behavior where configured).
- **`ScheduleTimes::Phased`:** ordered finite list of stages (`anchor_date: String`, `phases: Vec<PhaseRule>`), where `PhaseRule` is a **flat, acyclic `uniffi::Record`** (`duration_days`, `times: Vec<String>`, optional `dose_units: Option<f64>`). An empty `times` vector represents a rest/off stage with no Occurrences.

**UniFFI 0.29 & trait bounds:** `PhaseRule` has no recursive `ScheduleTimes` field so UniFFI 0.29 generates clean Kotlin/Swift bindings without boxed cycles. Because `PhaseRule` carries per-phase `dose_units: Option<f64>` (and `Cycle` if carrying `Option<f64>`), both `PhaseRule` and `ScheduleTimes` drop `Eq` while keeping `PartialEq`, matching `Reminder` (ADR 0021).

Per-phase and per-cycle `dose_units` flow directly into `ScheduledOccurrence.dose_units` (ADR 0021), so `project_refill` and `project_supply_needed` account for tapers and active/off cycles automatically without special cases.

### 2. Civil `"YYYY-MM-DD"` anchors, DST-safe

- Both `Cycle` and `Phased` anchor to a civil calendar date (`jiff::civil::Date` parsed from `"YYYY-MM-DD"`), never a raw Unix millisecond timestamp divided by `86_400_000`.
- Across a 23-hour spring-forward or 25-hour fall-back day, local calendar arithmetic (`checked_add(1.days())` and `instant_at`, matching `Daily` and `Monthly` in ADR 0012) advances one calendar day at a time so wall-clock times stay put and phase boundaries never drift by an hour.

### 3. Adaptive horizons, start-jumping, and bounded backward `latest_occurrence_before`

- Existing golden-pinned horizon caps in `occurrences.rs` (`DAILY_HORIZON_DAYS = 60`, `WEEKLY_HORIZON_DAYS = 56`, `MONTHLY_HORIZON_DAYS = 400`) stay untouched in `next_occurrences`.
- For `Cycle` and `Phased`, `next_occurrences` uses **start-jumping (`max(local_date(from_ms, tz), anchor_date)`)** and **adaptive bounded horizons** sized to span an off-phase gap up to a hard safety ceiling, avoiding O(years) empty scans while never dropping long-cycle Occurrences.
- **`latest_occurrence_before` uses a bounded backward local-day walk:** Extending `next_occurrences(now - span_ms - 1, count)` across long `Cycle` off-blocks or `Phased` courses fails because `DAILY_HORIZON_DAYS` (60) or `count` truncates before reaching `now`. Instead, `latest_occurrence_before` uses a bounded backward local-day walk from `local_date(now, tz)` down to `max(anchor_date, today - lookback)` (plus checking `overrides` with `o.to < now`), staying fast and exact across multi-week rest gaps.

### 4. Derived `CourseCompleted` lifecycle state without skipping `plan_missed_sweep`

- Under ADR 0011, `ReminderPhase` (`domain/lifecycle.rs`) gains `CourseCompleted` as a derived state alongside `Active`, `Paused(PauseWindow)`, and `Stopped`.
- Evaluating whether a finite `"YYYY-MM-DD"` course has finished requires a `TimeZone` (via `reminder_phase_in_zone` or `is_course_completed` alongside `reminder_phase`): a `Phased` regimen enters `CourseCompleted` once `now` is past its final scheduled moment (accounting for any open `OccurrenceOverride`) while `active` remains `true`.
- Once `CourseCompleted`, `can_pause` is `false` and `reminder_actions` offers only `Stop` (archive).
- **Sweep safety invariant:** `CourseCompleted` MUST NOT cause `plan_missed_sweep` (`packages/core/src/sweep/mod.rs`) to skip the Reminder early! Instead, `next_occurrences` simply stops emitting moments after the course ends. That guarantees post-course days generate zero phantom `Missed` verdicts while genuinely unanswered doses inside the 7-day sweep lookback (`SWEEP_LOOKBACK_MS`) right before the course ended are still marked `Missed`.

### 5. Rollout order and E2EE forward-compatibility prerequisite

- **Phase order:** Complex Regimens (Phase 2) stays **before** Multi-Profile (ADR 0023 / Phase 3) and Spacing Rules / Plans (ADR 0024 / Phase 4). Phase 2 is strictly localized to `ScheduleTimes`, `occurrences.rs`, and schedule pickers/formatters with zero Phase 3 rework.
- **Sync forward-compatibility:** Phase 1's two-step `open_envelope` decode (ADR 0021) protects older `e2ee_v1` clients when `Cycle` or `Phased` arrives inside `reminderCreated` / `reminderFieldUpdated`: unknown `ScheduleTimes` tags fall back temporarily to `ScheduleTimes::None` during read projection without mutating stored ciphertext, while `ScheduleTimes` parsing remains strict on local writes. A one-time `seq = 0` backfill handles any clients upgrading from pre-Phase-1 builds that previously rejected unknown variants.

## Considered Options

- **Auto-creating child Reminders or chained `Once` tasks for each phase:** Rejected. Scatters adherence, supply count, and notification history across multiple Reminder IDs and leaves orphan rows if edited mid-course.
- **Recursive `PhaseRule { schedule: ScheduleTimes }`:** Rejected. Unsafe for UniFFI 0.29 binding generation and allows invalid nested phased-inside-phased graphs.
- **Skipping `CourseCompleted` reminders in `plan_missed_sweep`:** Rejected. Would silently suppress real `Missed` verdicts for doses inside the 7-day sweep lookback near the end of a taper.
- **Extending `next_occurrences(now - span)` backward for `latest_occurrence_before`:** Rejected. Truncates at `DAILY_HORIZON_DAYS` (60) / `count` whenever a cycle rest phase exceeds the forward cap.

## Consequences

- `PhaseRule` and `ScheduleTimes` drop `Eq` while keeping `PartialEq`; exhaustive `match` arms across Rust, Kotlin bindings, and Desktop projections handle `Cycle` and `Phased`.
- Finite courses never need a manual Stop alarm to avoid phantom `Missed` verdicts, while unanswered tail doses remain catchable during the 7-day lookback.
- E2EE forward-compatibility (ADR 0021's two-step `open_envelope` decode) prevents multi-device sync loss when one device adopts `Cycle` or `Phased` before another.

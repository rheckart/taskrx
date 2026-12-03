<!-- headroom:rtk-instructions -->

# RTK (Rust Token Killer) - Token-Optimized Commands

When running shell commands, **always prefix with `rtk`**. This reduces context
usage by 60-90% with zero behavior change. If rtk has no filter for a command,
it passes through unchanged — so it is always safe to use.

## Key Commands

```bash
# Git (59-80% savings)
rtk git status          rtk git diff            rtk git log

# Files & Search (60-75% savings)
rtk ls <path>           rtk read <file>         rtk grep <pattern>
rtk find <pattern>      rtk diff <file>

# Test (90-99% savings) — shows failures only
rtk pytest tests/       rtk cargo test          rtk test <cmd>

# Build & Lint (80-90% savings) — shows errors only
rtk tsc                 rtk lint                rtk cargo build
rtk prettier --check    rtk mypy                rtk ruff check

# Analysis (70-90% savings)
rtk err <cmd>           rtk log <file>          rtk json <file>
rtk summary <cmd>       rtk deps                rtk env

# GitHub (26-87% savings)
rtk gh pr view <n>      rtk gh run list         rtk gh issue list

# Infrastructure (85% savings)
rtk docker ps           rtk kubectl get         rtk docker logs <c>

# Package managers (70-90% savings)
rtk pip list            rtk pnpm install        rtk npm run <script>
```

## Rules

- In command chains, prefix each segment: `rtk git add . && rtk git commit -m "msg"`
- For debugging, use raw command without rtk prefix
- `rtk proxy <cmd>` runs command without filtering but tracks usage
<!-- /headroom:rtk-instructions -->

## The project

TaskRx is offline-first medication and task reminders for Android, paired with a desktop Companion (ADR 0016, 0019, 0020).

- `packages/core` holds the unified Rust domain core (`taskrx_core`, ADR 0019) and E2EE HLC SQLite `EventStore` (`src/events/`, ADR 0020), exported to Android via UniFFI 0.29 (`packages/core/scripts/build-uniffi.sh`) and used directly by the desktop and relay crates.
- `apps/relay` is the self-hosted Rust + SQLite WAL E2EE event relay (`taskrx-relay`), providing passwordless email OTP auth, revocable Bearer sessions, opaque encrypted event push/pull + SSE deltas, a 5-minute Fastmail JMAP poller (`sealed_notice_v1`), an RxNorm proxy, and `migrate-convex` (ADR 0020).
- `infra/relay` holds the hardened non-root Docker image, Compose manifests, `.env.example`, hot backup script, and zero-data-loss VPS migration runbook.
- `apps/android` is the Android app: Kotlin, Jetpack Compose, E2EE SQLite `EventStore` (with automatic non-destructive Room v4 migration), AlarmManager, and WorkManager, built with Gradle. `:core` is a pure-JVM Kotlin facade (no Android imports) calling `packages/core` (`libtaskrx_core.so` via UniFFI/JNA), gated at 100% line/branch coverage on the Kotlin facade by Kover; `:app` is the Android layer and packages the Android ABI `.so`s under `app/src/main/jniLibs/`. See `apps/android/README.md`.
- `apps/desktop` is the desktop Companion: Rust (`taskrx-desktop-service` with offline-first `EventStore` + Secret Service keyring, and `taskrx-desktop-ffi`) + C++20 / Qt6 Quick UI (`apps/desktop/qt/`). See `apps/desktop/README.md`.
- `docs/architecture.md` describes the data flow, E2EE event log, sync, and notifications. `CONTEXT.md` is the domain language.
- The old Expo app (`apps/mobile`) and the TypeScript domain package (`packages/shared`) live on the `archive/expo-rn` branch. Code comments that cite one of their files as the origin of a rule mean that branch.

## Verification gates

```bash
npm run verify    # from the repo root: harness guard check (+ Prettier check when installed)
cd packages/core && cargo test && cargo clippy --all-targets -- -D warnings
cd apps/relay && cargo test && cargo clippy --all-targets -- -D warnings
cd apps/android && ./gradlew :core:test :core:koverVerify :app:testDebugUnitTest :app:assembleDebug
cd apps/desktop && cargo test && cargo clippy --all-targets -- -D warnings
/usr/lib/qt6/bin/qmllint --unqualified disable apps/desktop/qt/src/*.qml
apps/desktop/qt/bin/test
```

## Agent skills

### Issue tracker

Issues live on GitHub (`origin`, private `rheckart/taskrx`). `docs/agents/issue-tracker.md` still describes the retired Forgejo setup and is out of date.

### Triage labels

Uses the default label vocabulary (needs-triage, needs-info, ready-for-agent, ready-for-human, wontfix). See `docs/agents/triage-labels.md`.

### Domain docs

Single-context layout: `CONTEXT.md` + `docs/adr/` at the repo root. See `docs/agents/domain.md`.

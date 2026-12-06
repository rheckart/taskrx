# One Rust domain core (`packages/core`), and a Qt6 desktop Companion

**Status:** Accepted  
**Supersedes:** [ADR 0017](./0017-the-desktop-is-rust-with-kotlin-as-the-reference.md) (dual Kotlin/Rust rule implementations, Rune UI, and golden JSON fixtures)  
**Retains:** [ADR 0016](./0016-the-desktop-is-a-companion-not-a-deliverer.md), [ADR 0018](./0018-an-instance-id-is-derived-from-its-occurrence.md)

Under ADR 0017, TaskRx kept two implementations of every shared domain rule: Kotlin in `apps/android/core` as the reference, and Rust in `apps/desktop/crates/taskrx-desktop-core` as a port pinned by 14 golden JSON fixture suites (`apps/android/core/golden/`). Any change to scheduling, adherence, sync conflict resolution, refill projection, notice parsing, or timeline assembly had to be written twice and validated across a JSON boundary, while the desktop UI targeted the pre-release Rune toolkit.

We now unify all shared domain rules into a **single Rust core (`packages/core`)** and move the desktop Companion UI to **C++20 and Qt6 Quick (`apps/desktop/qt/`)**.

## Decision

### 1. Single domain core in `packages/core`

- Crate `taskrx_core` (`packages/core/`) holds every pure domain rule (`adherence`, `asneeded`, `backlog`, `batch`, `catchup`, `domain`, `notices`, `notifications`, `parser`, `refill`, `schedule`, `snooze`, `sweep`, `sync`, `tasks`, `time`, `timeline`, `undo`) with no clock and no I/O.
- Timezone and DST resolution uses `jiff` (with bundled tzdb) matching `java.time` semantics across spring-forward gaps and fall-back overlaps.
- Rust exports its cross-language API through UniFFI 0.29 (`uniffi.taskrx_core` configured in `packages/core/uniffi.toml`, exported from `crate::ffi`).

### 2. Android consumes `packages/core` through a thin `:core` facade

- `apps/android/core/src/main/kotlin/com/taskrx/core/**` preserves the public `com.taskrx.core.*` types and signatures expected by `:app`, acting as a thin pure-JVM Kotlin facade (enum/data mappers in `com.taskrx.core.internal`) calling generated UniFFI bindings (`apps/android/core/src/main/kotlin/uniffi/taskrx_core/taskrx_core.kt`). `:core` continues to forbid Android imports.
- `packages/core/scripts/build-uniffi.sh` builds the unstripped host library for `uniffi-bindgen`, emits the generated Kotlin bindings, strips a host `libtaskrx_core.so` for JVM/Robolectric unit tests, and cross-compiles stripped Android `.so` artifacts for `arm64-v8a`, `armeabi-v7a`, and `x86_64` into `apps/android/app/src/main/jniLibs/`.
- `:core:buildHostRustCore` compiles the host `.so` into `apps/android/core/build/rust-host/` for Gradle test tasks (`jna.library.path`). `:app` unit tests set `org.robolectric.packagesToNotAcquire=uniffi.,com.sun.jna.` so multiple Robolectric sandboxes (e.g. `@Config(application = ...)`) share a single native callback vtable and handle map.
- ProGuard (`apps/android/app/proguard-rules.pro`) keeps `uniffi.taskrx_core.**`.
- **Golden fixture retirement:** Once `:core:test` and `:app:testDebugUnitTest` pass directly against `libtaskrx_core.so`, the 14 golden JSON files (`apps/android/core/golden/`) and the Kotlin golden-writing test harness (`com.taskrx.core.golden`) are deleted; there is no longer a second implementation to synchronize. `apps/android/core` keeps `:core:koverVerify` at 100% line and branch coverage on the Kotlin facade (`com.taskrx.core.*`), excluding generated `uniffi.*` glue and `@Serializable` wire-DTO classes whose synthetic `SerializationConstructorMarker` branches are compiler-generated.

### 3. Desktop Companion uses `packages/core` + C++20/Qt6 Quick

- `apps/desktop/crates/taskrx-desktop-service` links directly to `packages/core` alongside Clerk OAuth PKCE loopback sign-in, OS keyring refresh-token storage, and Convex real-time subscriptions on Tokio. Desktop data stays in memory only (ADR 0016).
- `apps/desktop/crates/taskrx-desktop-ffi` exposes `libtaskrx_desktop_ffi.so` (`include/taskrx_desktop_ffi.h`), providing JSON snapshots, action dispatch, live startup, clock tick, and the 14 headless scenes.
- `apps/desktop/qt/` renders a native C++20 / Qt6 Quick (Material) application built with CMake, watching Omarchy's `colors.toml` and Hyprland corner rounding live and enforcing single-instance locking on Linux.

### 4. Preserved Android invariants

Unifying the rule core changes none of Android's delivery, manifest, channel, or migration guarantees:

- Never declare `USE_EXACT_ALARM` in `AndroidManifest.xml`.
- Keep notification channel IDs `medication_reminders` and `task_reminders` frozen.
- Keep `AlarmManager.setAlarmClock` for doses, `WorkManager` for tasks, and `RearmReceiver` for boot/time re-arming.
- Keep `TaskRxDatabase` at version 4 with non-destructive migrations (`SafeMigrationNoDataLossTest`).

## Consequences

- **One place to change domain behavior.** A bug fix or schedule change in `packages/core` takes effect on both Android (after rebuilding bindings/`.so`s when ABI/FFI signatures change) and desktop immediately.
- **Native toolchain prerequisites.** Android builds package prebuilt `.so`s from `apps/android/app/src/main/jniLibs/`; Gradle unit test runs require Cargo/rustc for `:core:buildHostRustCore`; regenerating `jniLibs/` via `packages/core/scripts/build-uniffi.sh` additionally requires Android NDK (`27.2.12479018`) and Rust targets (`aarch64-linux-android`, `armv7-linux-androideabi`, `x86_64-linux-android`). Desktop builds require Rust + Qt6/CMake.
- **Verification gates across the repo:**
  - Root: `npm run verify` (typecheck, lint, Convex tests, `verify-harness-guards.sh`)
  - Domain core: `cd packages/core && cargo test`
  - Android: `cd apps/android && ./gradlew :core:test :core:koverVerify :app:testDebugUnitTest :app:assembleDebug`
  - Desktop: `cd apps/desktop && cargo test && cargo clippy --all-targets -- -D warnings` and `apps/desktop/qt/bin/test` (plus `qmllint`)

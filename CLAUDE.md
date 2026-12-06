## The project

TaskRx is offline-first medication and task reminders for Android, paired with a desktop Companion (ADR 0016, 0019, 0020).

- `packages/core` holds the single unified Rust domain core (`taskrx_core`, ADR 0019) and E2EE HLC SQLite `EventStore` (`src/events/`, ADR 0020), exported to Android via UniFFI 0.29 (`packages/core/scripts/build-uniffi.sh`) and consumed directly by `apps/desktop` and `apps/relay`.
- `apps/relay` is the self-hosted Rust + SQLite WAL E2EE event relay (`taskrx-relay`, ADR 0020), handling passwordless email OTP auth, revocable Bearer sessions, opaque encrypted event push/pull + SSE deltas, a 5-minute Fastmail JMAP mailbox poller, RxNorm lookup proxy, and `migrate-convex`.
- `infra/relay` contains the hardened Docker image, Compose configs, `.env.example`, hot backup script, and VPS migration runbook.
- `apps/android` is the Android app: Kotlin, Jetpack Compose, E2EE SQLite `EventStore` (with automatic non-destructive Room v4 migration), AlarmManager, and WorkManager, built with Gradle. `:core` is a pure-JVM Kotlin facade calling `packages/core` (`libtaskrx_core.so` over UniFFI/JNA), with Kover gating the Kotlin facade at 100% line/branch coverage; `:app` is the Android layer and packages the Android ABI `.so`s under `app/src/main/jniLibs/`. See `apps/android/README.md`.
- `apps/desktop` is the desktop Companion (ADR 0016, 0019, 0020): `taskrx-desktop-service` (offline-first `EventStore` + Secret Service keyring) and `taskrx-desktop-ffi` in Rust linking directly to `packages/core`, paired with a native C++20 / Qt6 Quick UI in `apps/desktop/qt/`. See `apps/desktop/README.md`.
- `docs/architecture.md` describes the data flow, E2EE event store, sync, and notifications. `CONTEXT.md` is the domain language. `docs/adr/` holds the decisions.
- The old Expo app (`apps/mobile`) and the TypeScript domain package (`packages/shared`) are on the `archive/expo-rn` branch. Comments that cite their files as the origin of a rule point there.

## Verification gates

All applicable gates must pass before work counts as done:

```bash
npm run verify    # from the repo root: harness guard check (+ Prettier check when installed)
cd packages/core && cargo test && cargo clippy --all-targets -- -D warnings
cd apps/relay && cargo test && cargo clippy --all-targets -- -D warnings
cd apps/android && ./gradlew :core:test :core:koverVerify :app:testDebugUnitTest :app:assembleDebug
cd apps/desktop && cargo test && cargo clippy --all-targets -- -D warnings
/usr/lib/qt6/bin/qmllint --unqualified disable apps/desktop/qt/src/*.qml
apps/desktop/qt/bin/test
```

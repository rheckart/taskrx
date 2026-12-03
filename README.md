# TaskRx

Offline-first medication and task reminders for Android, paired with a native Qt6 desktop
Companion (ADR 0016, 0019, 0020). Both clients share one Rust domain core and E2EE HLC SQLite
event store (`packages/core`), syncing opaque encrypted envelopes through a self-hosted Rust +
SQLite WAL relay (`apps/relay`, `infra/relay`) with passwordless email sign-in.

[![Android](https://img.shields.io/badge/platform-Android-green)](./apps/android)

The stack has evolved from the earlier React Native + Expo app (preserved on
`archive/expo-rn`, together with `packages/shared`) and the retired Convex + Clerk backend:
all shared domain rules and E2EE event projection now live once in `packages/core`
([docs/adr/0019-single-rust-core-and-qt6-desktop.md](./docs/adr/0019-single-rust-core-and-qt6-desktop.md),
[docs/adr/0020-self-hosted-e2ee-event-relay.md](./docs/adr/0020-self-hosted-e2ee-event-relay.md)).

## Repo layout

```
.
├── apps/
│   ├── android/          # Kotlin app (Gradle). See its README.
│   │   ├── core/         #   :core, pure JVM Kotlin facade calling packages/core via UniFFI
│   │   ├── app/          #   :app, Android: EventStore, Room v4 migrator, notifications, Compose, sync, jniLibs
│   │   └── scripts/      #   adb notification harness and its guard check
│   ├── desktop/          # Desktop Companion (Rust service + C-ABI + C++20/Qt6 Quick UI)
│   └── relay/            # Self-hosted Rust + SQLite WAL E2EE relay (`taskrx-relay`)
├── packages/
│   └── core/             # Single unified Rust domain core + E2EE HLC EventStore (taskrx_core + UniFFI bindgen)
├── infra/
│   └── relay/            # Hardened Docker image, Compose, hot backup, and VPS runbook
├── docs/
│   ├── architecture.md
│   ├── CHANGELOG.md
│   ├── adr/              # Architecture decision records
│   ├── specs/            # Design specs
│   ├── poc-results.md    # Device evidence for the POC criteria
│   ├── poc-notification-tests.md
│   └── poc-stress-tests.md
├── CONTEXT.md            # Domain language
└── README.md
```

## Prerequisites

- Rust (`cargo` / `rustc`) for `packages/core`, `apps/relay`, and `apps/desktop`.
- JDK 17 and the Android SDK (`compileSdk` 36) for the Android app. Rebuilding Android
  ABI `.so` artifacts via `packages/core/scripts/build-uniffi.sh` also requires the Android
  NDK (`27.2.12479018`) and Rust targets `aarch64-linux-android`, `armv7-linux-androideabi`,
  and `x86_64-linux-android`.
- CMake and Qt6 Quick (with `qmllint`) for the desktop Companion UI (`apps/desktop/qt/`).
- Node.js 18 or later (for optional Prettier/Husky tooling and `npm run verify`).
- Docker (or direct `cargo run` in `apps/relay`), to run the self-hosted E2EE relay.
- A physical Android device or an emulator. For the device harness use an image
  without Play Store (`google_apis`, not `google_apis_playstore`); the harness
  needs `adb shell cmd appops`, which Play Store images restrict.

## Setup

Run the self-hosted E2EE relay: see [infra/relay/README.md](./infra/relay/README.md) and root
`.env.example`.

Build and run the Android app: see [apps/android/README.md](./apps/android/README.md). The app
reads `RELAY_URL` from `apps/android/local.properties`; when empty it builds local-only
with its encrypted SQLite `EventStore` and still generates/imports a `TRXK-...` Recovery Key.

Build and run the desktop Companion: see [apps/desktop/README.md](./apps/desktop/README.md).
Set `TASKRX_RELAY_URL` to override the default relay URL (`https://taskrx.caballus.tech`).

## Verification gates

From the repo root:

```bash
npm run verify
```

This runs the harness guard check (`apps/android/scripts/verify-harness-guards.sh`) and Prettier
check when installed.

For the Rust domain core and E2EE relay:

```bash
cd packages/core && cargo test && cargo clippy --all-targets -- -D warnings
cd apps/relay && cargo test && cargo clippy --all-targets -- -D warnings
```

For the Android app:

```bash
cd apps/android && ./gradlew :core:test :core:koverVerify :app:testDebugUnitTest :app:assembleDebug
```

`:core:koverVerify` enforces 100% line and branch coverage on `:core`'s Kotlin facade
(`uniffi.*` generated bindings excluded). The `:app` tests are JVM unit tests (Robolectric,
in-memory `EventStore` + Room migration fixtures); no device is needed.

For the desktop Companion:

```bash
cd apps/desktop && cargo test && cargo clippy --all-targets -- -D warnings
/usr/lib/qt6/bin/qmllint --unqualified disable apps/desktop/qt/src/*.qml
apps/desktop/qt/bin/test
```

## Device harness

`apps/android/scripts/notification-harness.sh` drives a debug build over adb through a hidden
`taskrx:///harness/<action>/<id>/<delayMs>/<nonce>` deep link and checks the result against OS state (`dumpsys alarm`,
`dumpsys notification`, logcat). It writes JSON evidence to `.omo/evidence/`.

```bash
apps/android/scripts/notification-harness.sh --list
apps/android/scripts/notification-harness.sh --all
```

`--all` runs the nine local-only cases. The rig rules (app signed out, cases 3 and 5 run
separately) are in [docs/poc-results.md](./docs/poc-results.md).

## Architecture

See [docs/architecture.md](./docs/architecture.md) for the data flow, E2EE event store, sync,
and the notification design. The domain language is in [CONTEXT.md](./CONTEXT.md).

## Contributing

- Use conventional commits.
- Do not commit `.env` files, `local.properties`, recovery keys, or secrets.
- Do not add `USE_EXACT_ALARM` to the manifest. It is a Play-policy liability for medication apps.
- Keep the notification primitive `AlarmManager.setAlarmClock` for doses. The choice is deliberate
  and OEM-resilient (see docs/architecture.md).
- Keep the channel ids `medication_reminders` and `task_reminders`. Android keys the user's
  overrides to them.
- Do not put Android imports in `apps/android/core`.

## License

MIT. See [LICENSE](LICENSE).

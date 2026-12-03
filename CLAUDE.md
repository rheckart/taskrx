<!-- convex-ai-start -->

This project uses [Convex](https://convex.dev) as its backend.

When working on Convex code, **always read
`packages/convex/convex/_generated/ai/guidelines.md` first** for important guidelines on
how to correctly use Convex APIs and patterns. The file contains rules that
override what you may have learned about Convex from training data.

Convex agent skills for common tasks can be installed by running
`npx convex ai-files install`.

<!-- convex-ai-end -->

## The project

TaskRx is offline-first medication and task reminders for Android, paired with a desktop Companion (ADR 0016, 0019).

- `packages/core` holds the single unified Rust domain core (`taskrx_core`, ADR 0019) exported to Android via UniFFI 0.29 (`packages/core/scripts/build-uniffi.sh`) and consumed directly by the desktop crates.
- `apps/android` is the Android app: Kotlin, Jetpack Compose, Room, AlarmManager and WorkManager, built with Gradle. `:core` is a pure-JVM Kotlin facade calling `packages/core` (`libtaskrx_core.so` over UniFFI/JNA), with Kover gating the Kotlin facade at 100% line/branch coverage; `:app` is the Android layer and packages the Android ABI `.so`s under `app/src/main/jniLibs/`. See `apps/android/README.md`.
- `apps/desktop` is the desktop Companion (ADR 0016, 0019): `taskrx-desktop-service` and `taskrx-desktop-ffi` in Rust linking directly to `packages/core`, paired with a native C++20 / Qt6 Quick UI in `apps/desktop/qt/`. See `apps/desktop/README.md`.
- `packages/convex` holds the Convex functions (TypeScript). This is the only TypeScript product code. The Convex guidelines above apply to it.
- `infra/convex` runs Convex self-hosted on Postgres in Docker. See its README.
- `docs/architecture.md` describes the data flow, local schema, sync and notifications. `CONTEXT.md` is the domain language. `docs/adr/` holds the decisions.
- The old Expo app (`apps/mobile`) and the TypeScript domain package (`packages/shared`) are on the `archive/expo-rn` branch. Comments that cite their files as the origin of a rule point there.

## Verification gates

All applicable gates must pass before work counts as done:

```bash
npm run verify    # from the repo root: typecheck, lint, packages/convex tests, harness guard check
cd packages/core && cargo test
cd apps/android && ./gradlew :core:test :core:koverVerify :app:testDebugUnitTest :app:assembleDebug
cd apps/desktop && cargo test && cargo clippy --all-targets -- -D warnings
apps/desktop/qt/bin/test
```

The shell here may be zsh. Use `npm run typecheck`, never bare `npx tsc`.

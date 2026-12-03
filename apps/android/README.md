# TaskRx for Android (Kotlin)

The Kotlin app. It replaced the Expo app, which is preserved on the `archive/expo-rn` branch. Plan: `docs/specs/kotlin-and-self-hosted-convex.md`.
Two Gradle modules:

- `:core` - pure JVM Kotlin facade delegating every domain rule (parser, schedule, adherence,
  refill, sweep, notification delivery, sync conflict, retry policy, the Convex call shapes) to
  `packages/core` (`libtaskrx_core.so`) via UniFFI 0.29 (`uniffi.taskrx_core`). Gated at 100% line
  and branch coverage on the Kotlin facade by Kover (excluding generated `uniffi.*` glue and
  `@Serializable` wire-DTO classes). A rule never lives in `:app`.
- `:app` - the Android application: Room storage, notifications, Compose screens, sign-in, sync, and
  packaged `libtaskrx_core.so` ABI libraries (`arm64-v8a`, `armeabi-v7a`, `x86_64`) in
  `app/src/main/jniLibs/`.

Requirements: JDK 17, the Android SDK (`sdk.dir` in `local.properties`), `compileSdk` 36, `minSdk` 33
(Android 13), and Cargo/rustc (used by `:core:buildHostRustCore` to build the host `.so` for JVM and
Robolectric tests). Regenerating UniFFI bindings and Android `jniLibs/` via
`packages/core/scripts/build-uniffi.sh` also requires the Android NDK (`27.2.12479018`) and Rust
Android targets (`aarch64-linux-android`, `armv7-linux-androideabi`, `x86_64-linux-android`). The
Convex client library needs 26; 33 was chosen so every device has the notification permission prompt
and the exact-alarm permission, and the app carries no code for older releases.

## Build

    ./gradlew :app:assembleDebug        # app/build/outputs/apk/debug/app-debug.apk
    ./gradlew :app:assembleRelease

## Run

    adb install -r app/build/outputs/apk/debug/app-debug.apk
    adb shell am start -n com.taskrx.mobile/.MainActivity

`applicationId` is `com.taskrx.mobile`, the same as the old Expo build, so the Android notification
channels (`medication_reminders`, `task_reminders`) and their per-user overrides carry over.

## Test

    ./gradlew :core:test :core:koverVerify :app:testDebugUnitTest :app:assembleDebug

This is the gate. `:app` tests are JVM unit tests (Robolectric, in-memory Room); nothing needs a
device or emulator. They never load the Convex native library: Robolectric runs
`TestTaskRxApplication`, which builds a local-only graph whatever `local.properties` says.

## Configuration

Two values, read at build time from `apps/android/local.properties` (gitignored) or, failing that,
from environment variables of the same name, into `BuildConfig`:

    CONVEX_URL=http://10.0.2.2:3220
    CLERK_PUBLISHABLE_KEY=pk_test_...

- `CONVEX_URL` - the Convex deployment. `http://10.0.2.2:3220` is the host machine's self-hosted
  backend (`infra/convex`, port 3220) as seen from the Android emulator. For a physical phone use the
  machine's LAN IP and see "Point the app at it" in `infra/convex/README.md` (it applies here
  too), or `adb reverse tcp:3220 tcp:3220` and `http://127.0.0.1:3220`. Release builds refuse
  cleartext HTTP; only the debug manifest allows it, so a release build needs an `https://` URL.
- `CLERK_PUBLISHABLE_KEY` - the same Clerk application the Expo app used
  (it was `EXPO_PUBLIC_CLERK_PUBLISHABLE_KEY` in the old app). Its instance needs a JWT template
  named `convex` (the deployment's `auth.config.ts` expects `applicationID: "convex"`) and email
  code as a sign-in strategy.

If either is empty the build is **local-only**: no sign-in screen, no sync, one fixed local user,
drug search says it needs a connection. Both must be set for sign-in and sync. Changing them needs a
rebuild; a stale build is the usual cause of "it is still offline".

## Release build

    ./gradlew :app:assembleRelease      # app/build/outputs/apk/release/app-release.apk

Release builds are shrunk with R8 (minify and resource shrinking) and signed with the upload key.
The keep rules the libraries do not ship themselves are in `app/proguard-rules.pro`.

- Signing is read from `local.properties` or, failing that, from environment variables of the same
  name: `RELEASE_STORE_FILE` (path to the keystore), `RELEASE_STORE_PASSWORD`, `RELEASE_KEY_ALIAS`,
  `RELEASE_KEY_PASSWORD`. If any of the four is missing the build still succeeds and produces
  `app-release-unsigned.apk`, which is what CI and the gate get. Never commit these values.
- The upload keystore is `~/.taskrx-keys/taskrx-upload.jks` (alias `taskrx-upload`), outside the repo.
  **Back it up** (and its password) somewhere safe. If it is lost, Play will not accept updates to
  the app. Check the signature with `apksigner verify --print-certs <apk>`.
- Release builds refuse cleartext HTTP (only the debug manifest allows it), so `CONVEX_URL` must be
  an `https://` URL for a release build to sync.
- A passing `assembleRelease` does not prove R8 kept what the reflection-heavy libraries need
  (convex-mobile over JNA, Clerk, Room, kotlinx.serialization). A missing keep rule shows up as a
  crash at run time. Install the release APK and exercise sign-in, sync and a reminder before
  trusting it.

## Releasing to a phone (Obtainium)

    scripts/release.sh 0.2.0          # build, check the signature, publish a GitHub Release
    scripts/release.sh 0.2.0 --build  # build and check only; writes build/taskrx-v0.2.0.apk

Obtainium watches the repo's GitHub Releases and installs the APK attached to the newest one. The
repo is private, so Obtainium needs a GitHub token with read access to it (Obtainium's settings).
The version is `X.Y.Z` and must go up each time: `versionCode` is `X*10000 + Y*100 + Z`, and Android
ignores an update whose code does not rise. Publishing needs a clean, pushed commit. A phone with a
debug build installed must uninstall it once: the debug and upload keys differ.

## Sign-in and sync

- Email passcode sign-in and sign-up (`ui/auth`), over the Clerk Android SDK (`auth/ClerkAuthGateway`).
  Signed out with a key configured, the only screen is sign-in; signed in, the day. The header carries
  the sync badge (synced / pending / syncing / offline / error) and the Today screen a Sign out.
- The Clerk user id is the local `userId` and the Convex `subject`; local rows written signed out
  (user `local-user`) are not pushed.
- Convex is given the Clerk `convex` JWT template token (`auth/ConvexAuth.kt`). The published
  `com.clerk:clerk-convex-kotlin` was not used: it requests the default session token, which has no
  `aud: convex` claim.
- Push (`sync/PushWorker`): drains `sync_queue` oldest first, on foreground and when connectivity
  returns; one drain at a time; backoff 1s to 30s; dead-letter on the fifth failure.
- Pull (`sync/PullSync`): live subscriptions to `reminders.list` and `reminderInstances.list`,
  merged by `:core`'s conflict rules (the local row wins ties; a local Completed is never overwritten).
- Drug search calls the server's `rxnorm.search` action (`sync/ConvexDrugSearch`).
- Everything the sync code needs from the Convex library goes through `sync/ConvexGateway`, which the
  tests fake.

Real sign-in needs a person with an inbox for the emailed code; it is checked by hand.

## Device harness (debug builds only)

`scripts/notification-harness.sh` drives a debug build over adb through the hidden deep link
`taskrx:///harness/<action>/<id>/<delayMs>/<nonce>` and verifies from OS state (`dumpsys alarm`,
`dumpsys notification`, logcat). The deep link and the code behind it exist only in debug builds
(`app/src/debug`); `scripts/verify-harness-guards.sh` checks the script reports a missing device as
one. The harness works signed out against the local user. Its signed-in cases (8, 9, 12, 13) report
`SIGNED OUT` until someone signs in on the device. Start from a fresh install or `pm clear`.

Cases 15-19 (`--fire`) check the fire-time check (ADR 0016): answered elsewhere stays quiet,
offline posts, a slow server posts at the bound, a process killed mid-check is posted by the
backup alarm, and two doses at one minute offline both post within one bound. They run on an **emulator only** (they refuse anything else) against the local
deployment: start `npx convex dev` in `packages/convex`, build with
`./gradlew :app:assembleDebug -PCONVEX_URL=http://127.0.0.1:3210` (the property wins over
`local.properties` for that build only), install, and sign in. A development Clerk instance
accepts `+clerk_test` addresses with the code `424242`; when sign-ups are restricted, create the
user through Clerk's Backend API first.

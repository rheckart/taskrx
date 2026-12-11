# TaskRx for Android (Kotlin)

The Kotlin app. It replaced the Expo app, which is preserved on the `archive/expo-rn` branch.
Two Gradle modules:

- `:core` - pure JVM Kotlin facade delegating every domain rule (parser, schedule, adherence,
  refill, sweep, notification delivery, repeat-until-answered nag planning, NDC barcode parsing,
  reusable templates, sync conflict, retry policy, E2EE `EventStore` and `RecoveryKeys`) to
  `packages/core` (`libtaskrx_core.so`) via UniFFI 0.29 (`uniffi.taskrx_core`).
  Gated at 100% line and branch coverage on the Kotlin facade by Kover (excluding generated
  `uniffi.*` glue). A rule never lives in `:app`.
- `:app` - the Android application: `EventStore` repositories, non-destructive Room v4 migrator,
  `MasterKeyStore`, notifications (including medication nag follow-ups), Compose screens, NDC
  barcode scanning (CameraX + ML Kit), DailyMed label image disk cache, Appointments & local
  doctor contacts, voice intake, passwordless Relay sign-in, HTTP/SSE sync, and packaged
  `libtaskrx_core.so` ABI libraries (`arm64-v8a`, `armeabi-v7a`, `x86_64`) in
  `app/src/main/jniLibs/`.

Requirements: JDK 17, the Android SDK (`sdk.dir` in `local.properties`), `compileSdk` 36, `minSdk` 33
(Android 13), and Cargo/rustc (used by `:core:buildHostRustCore` to build the host `.so` for JVM and
Robolectric tests). Regenerating UniFFI bindings and Android `jniLibs/` via
`packages/core/scripts/build-uniffi.sh` also requires the Android NDK (`27.2.12479018`) and Rust
Android targets (`aarch64-linux-android`, `armv7-linux-androideabi`, `x86_64-linux-android`).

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

This is the gate. `:app` tests are JVM unit tests (Robolectric, in-memory `EventStore` + Room v1–v4
migration tests); nothing needs a device or emulator. Robolectric runs `TestTaskRxApplication`, which
builds a local-only graph whatever `local.properties` says.

## Configuration

Read at build time from `apps/android/local.properties` (gitignored) or, failing that, from an
environment variable of the same name, into `BuildConfig`:

    RELAY_URL=http://10.0.2.2:8080

- `RELAY_URL` - the self-hosted `taskrx-relay` endpoint (`infra/relay`, port 8080). `http://10.0.2.2:8080`
  reaches the host machine from the Android emulator; for a physical phone use the machine's LAN IP
  or `adb reverse tcp:8080 tcp:8080` with `http://127.0.0.1:8080`. Release builds refuse cleartext
  HTTP; only the debug manifest allows it, so a release build needs an `https://` URL.

If `RELAY_URL` is empty the build is **local-only**: no sign-in screen, no sync, one fixed local
user (`local-user`), drug search uses offline mode. Changing `RELAY_URL` requires a rebuild.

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
- Release builds refuse cleartext HTTP (only the debug manifest allows it), so `RELAY_URL` must be
  an `https://` URL for a release build to sync.
- A passing `assembleRelease` does not prove R8 kept what UniFFI/JNA and `kotlinx.serialization`
  need. Install the release APK and exercise sign-in, sync, and a reminder before trusting it.

## Releasing to a phone (Obtainium)

    scripts/release.sh 0.2.0          # build, check the signature, publish a GitHub Release
    scripts/release.sh 0.2.0 --build  # build and check only; writes build/taskrx-v0.2.0.apk

Obtainium watches the repo's GitHub Releases and installs the APK attached to the newest one. The
repo is private, so Obtainium needs a GitHub token with read access to it (Obtainium's settings).
The version is `X.Y.Z` and must go up each time: `versionCode` is `X*10000 + Y*100 + Z`, and Android
ignores an update whose code does not rise. Publishing needs a clean, pushed commit. A phone with a
debug build installed must uninstall it once: the debug and upload keys differ.

## Sign-in and sync

- Passwordless email OTP sign-in and Recovery Key (`TRXK-...`) import (`auth/RelayAuthGateway`,
  `ui/auth`). Signed out with `RELAY_URL` configured, the user can sign in or continue offline;
  signed in, `LocalAdoption` adopts pre-sign-in `local-user` rows and the header carries the sync
  badge (`synced` / `pending` / `syncing` / `offline` / `error`).
- Secrets (`deviceId`, `TRXK-...` Master Recovery Key, Bearer session `{ token, userId, email }`)
  live in `MasterKeyStore`, sealed with a non-exportable AES-256-GCM key in `AndroidKeyStore`.
- Sync (`sync/RelaySyncCoordinator`): pushes unpushed encrypted `WireEvent`s (`POST /v1/events`),
  pulls missed deltas (`GET /v1/events`), keeps an SSE delta stream (`GET /v1/stream`), publishes
  the X25519 `mailbox_pubkey` + watched email senders (`PUT /v1/mailbox/config`), and runs a
  periodic 15-minute `BackgroundPullWorker`.
- Drug lookup & label images query the Relay's authenticated RxNorm/DailyMed proxy endpoints:
  `GET /v1/rxnorm/search` (`sync/RelayDrugSearch`), `GET /v1/rxnorm/ndc` (`ui/scan/NdcLookupService`),
  and `GET /v1/rxnorm/image` (`images/PillImageRepository`, cached on disk by `rxcui` under
  `cacheDir/pill_images/` and rendered on the Edit Reminder and Answer screens).

## Features & device-local preferences

- **Repeat-until-answered Nag:** Medication-tier follow-ups planned by `:core`'s `nagPlan` at
  `+5`, `+15`, and `+30` minutes inside the 2-hour grace period without shrinking the 64-dose
  horizon. Each nag replaces the base dose notification in place in the shade; controlled by the
  device-local Settings toggle (`AppSettings.nagEnabled`, default on).
- **NDC Barcode Scan:** CameraX + ML Kit scanner (`ui/scan/`) backed by `:core`'s `parseNdcBarcode`,
  the Relay `GET /v1/rxnorm/ndc` candidate picker, and manual NDC entry when a camera or network
  is unavailable (`CAMERA` permission is optional).
- **E2EE Synced Templates:** Save any reminder as a reusable template and pre-fill new reminders
  from templates (`data/TemplatesRepository`, synced via `TemplateUpserted` / `TemplateDeleted`).
- **Appointments & Local Contacts:** `Task` reminders tagged `"appointment"` (ADR 0001), paired
  with a device-local `DoctorContactsStore` (never synced) and one-tap `tel:` / `geo:` intents.
- **Voice Intake, Theme Override & i18n:** Speech-to-text intake (`ACTION_RECOGNIZE_SPEECH` ->
  `ReminderParser`, always confirmed before saving), a device-local 3-way theme override
  (`System / Light / Dark`), and externalized UI string resources in `res/values/strings.xml` +
  `res/values/strings_screens.xml` (the natural-language parser lexicon remains English).

## Device harness (debug builds only)

`scripts/notification-harness.sh` drives a debug build over adb through the hidden deep link
`taskrx:///harness/<action>/<id>/<delayMs>/<nonce>` and verifies from OS state (`dumpsys alarm`,
`dumpsys notification`, logcat). The deep link and the code behind it exist only in debug builds
(`app/src/debug`); `scripts/verify-harness-guards.sh` checks the script reports a missing device as
one. The harness works signed out against the local user. Its signed-in cases (8, 9, 12, 13) report
`SIGNED OUT` until someone signs in on the device. Start from a fresh install or `pm clear`.

Cases 15-19 (`--fire`) check the fire-time check (ADR 0016): answered elsewhere stays quiet,
offline posts, a slow server posts at the bound, a process killed mid-check is posted by the
backup alarm, and two doses at one minute offline both post within one bound. They run on an
**emulator only** against a local `taskrx-relay` instance: start `taskrx-relay` in `apps/relay` (or
`infra/relay`), build with `./gradlew :app:assembleDebug -PRELAY_URL=http://127.0.0.1:8080`,
install, and sign in.

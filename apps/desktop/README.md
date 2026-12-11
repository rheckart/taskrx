# TaskRx desktop Companion

The desktop shows and answers; the phone delivers (ADR 0016). A single unified Rust domain core (`packages/core`, ADR 0019) powers both the Android app and the desktop Companion, presented through a native C++20 / Qt6 Quick (Material) window (`apps/desktop/qt/`).

Core Primitive features supported in the desktop UI include variable per-time doses, custom dose overrides, trip supply checks (`Supply check`), `Cycle` and `Phased` schedules, multi-profile switching and management (`ProfilesDialog.qml`), per-reminder `TimezonePolicy` (`Follow local clock` / `Fixed timezone`), profile-scoped `SpacingRule` management (`SpacingRulesDialog.qml`) with split batch controls and non-clinical spacing wait indicators, Anchored `Plan` management (`PlansDialog.qml`) with human-approved Plan Proposals separate from external notices (ADRs 0021–0024), E2EE synced reusable templates (`Save as template` / `From template` via `TemplateUpserted` / `TemplateDeleted` in `AddView.qml` and `RemindersView.qml`), and Appointments (`Task` reminders tagged `"appointment"` per ADR 0001, with an Appointments filter in `RemindersView.qml` and an Appointment preset in `AddView.qml`).

## Architecture

- `crates/taskrx-desktop-service`: Passwordless Relay email-code sign-in (`POST /v1/auth/start` + `POST /v1/auth/verify`), session token & `TRXK-...` Master Recovery Key persistence in the Secret Service keyring (`gnome-keyring` on Omarchy), offline-first encrypted local SQLite WAL `EventStore` in `$XDG_DATA_HOME/taskrx`, background HTTP + SSE sync over the E2EE Relay, screen projections, and domain event builders.
- `crates/taskrx-desktop-ffi`: C-ABI bridge (`libtaskrx_desktop_ffi.so`, `include/taskrx_desktop_ffi.h`) exposing snapshot JSON, action dispatch JSON, clock tick, live startup, and the 14 headless scenes.
- `qt/`: C++20 and Qt Quick QML (`Main.qml` + modular views) compiled with CMake. Follows `~/.local/state/omarchy/current/theme/colors.toml` (light and dark palettes with WCAG contrast-safe `accentForeground`) via `QFileSystemWatcher`, and Hyprland `decoration:rounding` via `hyprctl` + Hyprland's `configreloaded` socket event. One copy runs at a time via the `taskrx-desktop` abstract Unix socket so local window instances coordinate cleanly.

## Building & Testing

```bash
# Build the Rust FFI shared library
cd apps/desktop
cargo build --release --locked -p taskrx-desktop-ffi

# Build and test the Qt6 desktop app offscreen
cd apps/desktop/qt
cmake -B build -DCMAKE_BUILD_TYPE=Release
cmake --build build -j
QT_QPA_PLATFORM=offscreen ctest --test-dir build --output-on-failure

# Lint QML files
/usr/lib/qt6/bin/qmllint --unqualified disable apps/desktop/qt/src/*.qml
```

You can also run the Rust gate from `apps/desktop/`:

```bash
cargo test && cargo clippy --all-targets -- -D warnings
```

## Installing it

```bash
apps/desktop/bin/install    # makepkg -fsi in pkgbuild/: installs /usr/bin/taskrx-desktop, libtaskrx_desktop_ffi.so, .desktop, and icon
```

## Running it

```bash
taskrx-desktop                                      # live window
taskrx-desktop --snap day.png --scene day           # headless offscreen screenshot with made-up data
taskrx-desktop --list-scenes                        # list available headless scenes
```

The 14 scenes (`day`, `all`, `tasks`, `catch-up`, `backlog`, `backlog-again`, `backlog-time`, `backlog-as-needed`, `today-taken`, `notices`, `add`, `reminders`, `signed-out`, `offline`) draw `crates/taskrx-desktop-ffi/scenes/day.json`, which is made up with no network, keyring, or sign-in. `OMARCHY_LOOK_SCREENSHOT` is also supported for `omarchy agent look app`. `TASKRX_RELAY_URL` (falling back to `TASKRX_DEPLOYMENT_URL`) points the window at another Relay URL, and `TASKRX_DATA_DIR` overrides `$XDG_DATA_HOME/taskrx`.

## Keyboard Shortcuts

| Shortcut   | Action                                                                        |
| ---------- | ----------------------------------------------------------------------------- |
| `1` – `6`  | Switch screen (`Today`, `Catch up`, `Backlog`, `Notices`, `Reminders`, `Add`) |
| `Ctrl+R`   | Refresh Omarchy theme                                                         |
| `?` / `F1` | Show or hide shortcuts overlay                                                |
| `Escape`   | Close overlay or inline editor                                                |
| `Ctrl+W`   | Close window                                                                  |
| `Ctrl+Q`   | Quit                                                                          |

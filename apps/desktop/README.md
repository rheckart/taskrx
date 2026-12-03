# TaskRx desktop Companion

The desktop shows and answers; the phone delivers (ADR 0016). A single unified Rust domain core (`packages/core`, ADR 0019) powers both the Android app and the desktop Companion, presented through a native C++20 / Qt6 Quick (Material) window (`apps/desktop/qt/`).

## Architecture

- `crates/taskrx-desktop-service`: Clerk OAuth PKCE loopback sign-in, refresh token persistence in the Secret Service keyring (`gnome-keyring` on Omarchy), Convex real-time subscriptions on a dedicated Tokio runtime, screen projections, and write payloads. Documents stay in memory; the keyring entry is the only thing written to disk (ADR 0016).
- `crates/taskrx-desktop-ffi`: C-ABI bridge (`libtaskrx_desktop_ffi.so`, `include/taskrx_desktop_ffi.h`) exposing snapshot JSON, action dispatch JSON, clock tick, live startup, and the 14 headless scenes.
- `qt/`: C++20 and Qt Quick QML (`Main.qml` + modular views) compiled with CMake. Follows `~/.local/state/omarchy/current/theme/colors.toml` (light and dark palettes with WCAG contrast-safe `accentForeground`) via `QFileSystemWatcher`, and Hyprland `decoration:rounding` via `hyprctl` + Hyprland's `configreloaded` socket event. One copy runs at a time via the `taskrx-desktop` abstract Unix socket so two instances cannot race on Clerk refresh token rotation.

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

The 14 scenes (`day`, `all`, `tasks`, `catch-up`, `backlog`, `backlog-again`, `backlog-time`, `backlog-as-needed`, `today-taken`, `notices`, `add`, `reminders`, `signed-out`, `offline`) draw `crates/taskrx-desktop-ffi/scenes/day.json`, which is made up with no network, keyring, or sign-in. `OMARCHY_LOOK_SCREENSHOT` is also supported for `omarchy agent look app`. `TASKRX_DEPLOYMENT_URL` points the window at another Convex deployment.

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `1` – `6` | Switch screen (`Today`, `Catch up`, `Backlog`, `Notices`, `Reminders`, `Add`) |
| `Ctrl+R` | Refresh Omarchy theme |
| `?` / `F1` | Show or hide shortcuts overlay |
| `Escape` | Close overlay or inline editor |
| `Ctrl+W` | Close window |
| `Ctrl+Q` | Quit |

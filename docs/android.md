# Android Support Roadmap

Android is not implemented in the current `v4.3.462-testing.3` build. The application is a desktop iced/winit
application; the Android-related crates in `Cargo.lock` are transitive dependencies, not an Android application
integration.

A first Android port should reuse the Matrix core, SQLite store, and Desktop API server. The work is primarily
platform integration and mobile packaging, not a rewrite of the Desktop API compatibility layer.

## 1. Platform and data directories

`crates/beeper-core/src/platform.rs` implements only macOS, Windows, and Linux in `OsKind`; `OsKind::current()`
panics for Rust's `android` OS value. `crates/beeper-core/src/config.rs` likewise accepts only `darwin`, `win32`,
and `linux` in `os_base_config_dir()`.

Add an Android platform variant and obtain an app-specific data directory from the Android application context
through JNI. Do not depend on desktop `HOME`, XDG, or profile paths. Keep the existing guard that refuses to write
to an original `BeeperTexts` directory.

## 2. Secure storage

`crates/beeper-core/src/keyring.rs` has backends only for Linux Secret Service, macOS Keychain, and Windows DPAPI.
Add an Android Keystore-backed backend, or explicitly select and document a secure-file fallback. Preserve the
`BEEPER_SECRET_PASSPHRASE` test/development override and the existing plaintext fallback behavior. Define what
happens when Android Keystore is unavailable and when encryption is opted in.

## 3. Application and mobile UI

`src/main.rs` calls the desktop `beeper_ui::run_native_gui()` path. `beeper-ui` uses iced/winit desktop windows,
tray, portals, deep links, and Linux-specific integrations.

Add an `android-activity`/NDK entry point and a mobile window/activity lifecycle, or create a separate mobile UI
shell. Handle activity creation, suspension, resume, and destruction explicitly. Do not assume that a desktop
window or tray icon exists on Android.

## 4. Desktop facilities and device capabilities

Wayland/X11, D-Bus portal, single-instance socket, tray, desktop files, and deep-link code need Android
substitutions or feature gating. Audio, clipboard, media, notifications, and the external `ffmpeg` process also
need Android implementations or explicit unsupported-capability handling.

Add Android runtime permissions and touch/keyboard input handling. Microphone and notification permissions must be
requested at the appropriate time, with a clear denied-permission state rather than a silent failure.

## 5. Packaging, updates, and verification

The release workflow has no Android artifact. Add an APK or AAB build, Android signing, permissions, and an update
strategy. The desktop minisign updater is not sufficient by itself.

Add an Android target build to CI. Test on an emulator or device for startup, private storage, permissions, touch
navigation, audio, lifecycle changes, and the Desktop API. Existing desktop GUI tests are not a substitute.

## Suggested delivery order

1. Android platform/storage and a headless API smoke test.
2. Secure storage and lifecycle tests.
3. Mobile UI and device-capability adapters.
4. APK/AAB packaging and emulator/device verification.

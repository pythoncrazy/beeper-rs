# Rusty-Beeper

`Rusty-Beeper` is an independent, unofficial open-source Rust desktop application, HTTP/1.1 REST server, RFC 6455 WebSocket server, and client SDK that implements the public Beeper Desktop API protocol.

## Testing Variant Releases

This fork publishes tagged testing variants from `EmissaryMD/Rusty-Beeper`. These are pre-release builds, not official Beeper Desktop. See `CHANGELOG-TESTING.md` for the differences from the original app and upstream `beeper-rs`.

## Isolated Data Directory Safety

`Rusty-Beeper` never modifies or locks the original Beeper Desktop directory (`BeeperTexts` or `BeeperTexts-<profile>`):

- `Rusty-Beeper` stores all database and media files in an isolated directory (`~/.config/beeper-rs` on Linux, `~/Library/Application Support/beeper-rs` on macOS, or `%APPDATA%\beeper-rs` on Windows).
- `Rusty-Beeper` keeps its data in its own database file, `beeper-rs/beeper-rs.db`. The file uses SQLite `STRICT` tables and a schema version (`PRAGMA user_version`). `Rusty-Beeper` stops with a clear message if the file has a different schema version. `Rusty-Beeper` needs SQLite 3.37 or later.
- `Rusty-Beeper` does not copy Beeper Desktop data by default. A new `beeper-rs` directory starts empty and signed out.
- On first start, if Beeper Desktop data is available, the setup window asks "Copy from Beeper Desktop" or "Start Fresh". To copy, `Rusty-Beeper` reads a temporary snapshot of `index.db` and `account.db` (with their WAL files). It reads the chats, the participants, the messages, the room keys, the key backup key, and the cross-signing keys. Then you sign in, and `Rusty-Beeper` gets its own device. Beeper Desktop keeps its device and its files. After the sign-in, `Rusty-Beeper` saves the copied data and signs its new device with the copied cross-signing key, so no other verification is necessary. If the import fails, the window shows the error and nothing changes.
- Earlier builds used a `BeeperRs` directory. On start, `Rusty-Beeper` moves `beeper-rs.db` and `media/` from `BeeperRs` to `beeper-rs` and deletes `BeeperRs`, which also removes the old copy of the Beeper Desktop database.

## Security and Packaging

`Rusty-Beeper` keeps its data in an isolated folder and never writes to the Beeper Desktop folder. The access
token is stored in plaintext by default. You can opt in to sealing it with a passphrase. The Desktop API
listens on loopback only. See [`SECURITY.md`](SECURITY.md) for how to report a problem, and
[`docs/security.md`](docs/security.md) for the hardened deployment guide: a hardened systemd user unit,
SELinux and AppArmor confinement, the XDG desktop portal, and consistent backups. The packaging assets are in
[`packaging/`](packaging/).

## Sign-In

- When no Beeper session is available, `Rusty-Beeper` opens the Beeper sign-in window: "Continue with Email", the email screen, the six-digit code screen, "Resend", and "Pick a Username" for new accounts.
- `Rusty-Beeper` sends the sign-in requests to the Beeper cloud API (`https://api.beeper.com`) and then signs in to the Matrix homeserver (`https://matrix.beeper.com`) with the returned JWT. Set `BEEPER_API_URL` and `BEEPER_MATRIX_URL` to use different servers.
- The Desktop API routes `POST /v1/app/setup/start`, `/email`, `/response`, and `/register` use the same cloud flow and return the same response shapes as Beeper Desktop.
- "Continue with Google" is not available. Use email.
- After sign-in, the "Connect Chat Accounts" window shows the networks and your cloud chat accounts. `Rusty-Beeper` reads the cloud accounts from the Beeper `whoami` response (`user.bridges`) at sign-in and at each start. Settings > Accounts > Add an account connects a new account of a network, like Desktop.
- `Rusty-Beeper` syncs your chats from the Matrix homeserver, with end-to-end encryption, and keeps them in its own database.
- Use `--demo` to start with the bundled demo account and demo chats.
- `CentralConfig` and `BeeperStore` enforce an assertion that aborts if the configured working directory points to `BeeperTexts`.

## Cross-Platform and Rust-Native Architecture

- **Cargo workspace**: `crates/beeper-core` contains the Beeper cloud sign-in client, data models, configuration, SQLite store, search index, and platform helpers. `crates/beeper-api` contains the Beeper Desktop API server and client. `crates/beeper-ui` contains the iced interface, fonts, icons, and network logos. The root `beeper-rs` crate contains the binary and the end-to-end tests.
- **Native Iced 0.14 GUI**: Uses `iced` (`0.14.0`) with `wgpu` (`27.0.1`) GPU acceleration and `tiny-skia` software fallback, adapted from the `navify` architecture (`https://github.com/pythoncrazy/navify`).
- **Bundled typography, icons, and network logos**: Embeds `Inter` (`Regular`, `Medium`, `SemiBold`, `Bold`), an icon font with `Material Symbols` and a `Lucide` subset, and CC0 `Simple Icons` network logos directly in the binary.
- **Beeper Desktop 4.3 layout**: Renders the `68px` account rail, the compact Inbox sidebar (`190px` default, drag-resizable) with pinned chats, the rounded conversation card with a floating chat header, date dividers, link previews, quoted replies, voice notes, files, polls, and reactions, the Beeper composer, the Chat Info panel, and a separate Settings window with the Beeper preference groups.
- **Native cross-platform support**: Runs natively on Linux (Wayland and X11), macOS (AppKit / Metal), and Windows (Win32 / DirectX 12 / Vulkan) with OS-specific directory resolution, `file://` URL handling, autostart manifests, and protocol handlers.
- **Fast compilation and linking**: `.cargo/config.toml` sets `sccache` as the `rustc` wrapper on all platforms, `mold` as the linker on Linux, and `rust-lld` as the linker on Windows MSVC targets. CI uses the same tools and keeps the `sccache` cache in the GitHub Actions cache.
- **Rust-native protocols and primitives**: Implements HTTP/1.1, RFC 6455 WebSockets, SHA-256, SHA-1, Base64, URL percent-encoding, RFC 3339 timestamps, CLI argument parsing, and 32x32 RGBA system tray icon rendering directly in Rust.
- **SQLite WAL and inverted search index**: Persists state in `beeper-rs/beeper-rs.db` using SQLite Write-Ahead Logging (WAL) and indexes chats, messages, and settings in an in-memory inverted index.
- **System colour scheme**: Settings > Appearance > Theme has the Light, Dark, and System choices. System is the default and follows the light or dark mode of the device live (the XDG desktop portal on Linux, the native setting on macOS and Windows).
- **Window frame**: The windows use the native title bar and border. Like Desktop's Electron, Rusty-Beeper runs on Wayland whenever there is a Wayland compositor, and draws its own title bar where the compositor draws none (for example GNOME). On a compositor without the cursor-shape protocol (GNOME before 48), it takes the cursor theme and size from the desktop settings. Like Chromium, `--ozone-platform=x11` keeps it on X11 (XWayland on a Wayland desktop, with the frame of the window manager), and the app ignores other Chromium and Electron switches.

## Build and Install

Install the build tools first: `.cargo/config.toml` uses `sccache` on all platforms and the `mold` linker on Linux, so the build fails without them. On Ubuntu or Debian:

```bash
sudo apt-get install -y mold pkg-config libasound2-dev libxkbcommon-dev libwayland-dev ffmpeg
cargo install --locked sccache
```

On Fedora:

```bash
sudo dnf install -y gcc mold pkgconf-pkg-config alsa-lib-devel libxkbcommon-devel wayland-devel ffmpeg
cargo install --locked sccache
```

Then build the release binary, which takes some minutes because of the fat LTO, and install it on your `PATH`:

```bash
cargo build --release
install -Dm755 target/release/beeper-rs ~/.local/bin/beeper-rs
```

`cargo install --path . --locked` does both and puts the binary in `~/.cargo/bin`. Run `beeper-rs` to sign in, `beeper-rs --demo` for the demo account, or `beeper-rs serve` for the headless API server. For spellcheck, install the Hunspell dictionary of your locale, for example `hunspell-en-us`.

## Local Testing Guide

### Build Tools

Install `sccache` on all platforms and `mold` on Linux before you build. For example, on Ubuntu:

```bash
sudo apt-get install -y mold pkg-config libxkbcommon-dev libwayland-dev
cargo install --locked sccache
```

The app and the tests use `ffmpeg` and `ffprobe` to decode audio and video, and to record voice notes. Install them on all platforms.

Spellcheck uses the Hunspell dictionary of your locale (for example `hunspell-en-us`) from `/usr/share/hunspell`, `/usr/share/myspell` or `~/.local/share/hunspell`. Without a dictionary, spellcheck is off.

### 1. Run the Automated End-to-End Test Suite

Run the following command to execute the end-to-end test suite (including `iced_test::Simulator`, `iced_test::Emulator`, headless Wayland via `weston --backend=headless`, and headless X11 via `Xvfb :99`):

```bash
cargo test --test e2e -- --nocapture
```

### 2. Run the Native Desktop GUI and Local Server

Run the following command on your host machine to launch the desktop GUI. The GUI starts the local API server on `127.0.0.1:23373`, or on the next free port up to 23423, only when **Settings > Enable Desktop API** is on (default: off). Restart `beeper-rs` after you change this setting:

```bash
cargo run --release
```

### 3. Run the Headless API Server and Query Endpoints

Start the headless server in one terminal:

```bash
cargo run -- serve --demo --host 127.0.0.1 --port 23374
```

The server prints a random demo access token on stderr. Use that token for the authenticated requests. Demo data is kept in the separate `beeper-rs-demo` data folder.

In a second terminal, query the server with the CLI or `curl`:

```bash
cargo run -- info --host 127.0.0.1 --port 23374
curl -s http://127.0.0.1:23374/v1/info | jq
curl -s -H "Authorization: Bearer $BEEPER_ACCESS_TOKEN" http://127.0.0.1:23374/v1/accounts | jq
curl -s -H "Authorization: Bearer $BEEPER_ACCESS_TOKEN" http://127.0.0.1:23374/v1/chats | jq
```

### 4. Use the Command-Line Client

The binary has the client commands of the Beeper CLI (`beeper`). The commands, flags, text output, `--json` envelope, and exit codes are the same. Use them with Beeper Desktop or with a `beeper-rs` server:

```bash
export BEEPER_ACCESS_TOKEN=<the demo access token printed by the server>
cargo run -- status --base-url http://127.0.0.1:23374
cargo run -- chats list --limit 5 --base-url http://127.0.0.1:23374
cargo run -- chats --help
```

The client topics are `accounts`, `api`, `auth`, `bridges`, `chats`, `config`, `contacts`, `media`, `messages`, `send`, and `targets`, and the commands `doctor`, `docs`, `export`, `presence`, `rpc`, `status`, `version`, and `watch`. The commands that install, update, or sign in (`install`, `update`, `setup`, `auth email`, `verify`, `accounts add`, and the managed `targets` commands) and the oclif plugin commands are not in `beeper-rs`.

The CLI keeps `config.json` and `targets/` in the `cli` folder of the beeper-rs data folder. It does not use `~/.beeper` of the Beeper CLI. Set `BEEPER_CLI_CONFIG_DIR` to use a different folder.

## Development Workflow

1. Create a feature branch from `main` for each change.
2. Write commit messages that follow the Conventional Commits specification.
3. Keep each commit message to one concise sentence in ASD-STE100 Simplified Technical English.
4. Do not include automated tool attribution trailers in commit messages.
5. Open a pull request against `main` and verify that all checks pass.

## Keeping Up With Beeper Desktop

The Desktop API is the compatibility boundary between `Rusty-Beeper` and the official Beeper Desktop app.

1. Check the latest stable version: `python3 scripts/desktop_upstream.py check`.
2. Start the new Beeper Desktop build with isolated test data and enable Settings > Enable Desktop API.
3. Capture and compare its API: `scripts/sync-desktop-spec.sh`.
4. Update `crates/beeper-api/assets/openapi.json`, `crates/beeper-api/src/server/routes.rs`, and the affected tests.
5. Set the new version in `Cargo.toml` and `crates/beeper-core/src/config.rs`, then run `cargo test --locked --workspace`.

`scripts/sync-desktop-spec.sh` reads `GET /v1/info` and `GET /v1/spec` from the running server and writes `upstream-spec/openapi.json`, `info.json`, and `metadata.json`. It reports added, removed, and changed operations and schemas. It exits with status 1 when the spec differs from the bundled file.

Use `--base-url` for another port. Use `--reference-url http://127.0.0.1:23374` to compare with a running `beeper-rs serve --demo --port 23374` server instead of the bundled file. The `diff` subcommand compares a saved OpenAPI file without a running server.

The `Upstream drift` workflow runs every Monday. It checks the official update feed and opens or updates an issue with the `upstream-drift` label when a newer Beeper Desktop version is available.

## License

This project is licensed under the MIT License.
See `LICENSE` and `NOTICE` for details.

## AI Notice

This software project was built using **Gemini 4 Argon**.

## Third-Party API Key Notice

The GIF picker uses the KLIPY API key of Beeper Desktop. The repository stores this key masked, not in plain text, but anyone can get it from the code. The key is the property of its owner, who can revoke it at any time. See section 5 of `NOTICE`.

## Legal Disclaimer and Non-Affiliation Notice

`Rusty-Beeper` is an independent open-source software project.
This project is **not** affiliated with, endorsed by, sponsored by, approved by, or associated with **Beeper Inc.**, **Automattic Inc.**, **Texts.com**, or any of their subsidiaries or affiliates.

"Beeper", "Texts", "Automattic", "iMessage", "WhatsApp", "Signal", "Telegram", "Slack", "Discord", "Instagram", "Messenger", "LinkedIn", "Google Messages", "Google Voice", "Matrix", "Bluesky", and all other third-party product names, trademarks, service marks, and trade names referenced in this repository are the property of their respective owners.
All references to third-party names, protocols, APIs, and trademarks in this repository are strictly for interoperability and identification purposes (nominative fair use) and do not imply any endorsement, sponsorship, or official status.

This software is provided "AS IS", without warranty of any kind, express or implied, including but not limited to the warranties of merchantability, fitness for a particular purpose, and non-infringement.
In no event shall the authors or copyright holders be liable for any claim, damages, account suspension, data loss, or other liability, whether in an action of contract, tort, or otherwise, arising from, out of, or in connection with the software or the use or other dealings in the software.

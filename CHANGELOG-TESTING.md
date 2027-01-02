# Rusty-Beeper Testing Variant — Changelog

- **Release:** `v4.3.462-testing.6`
- **Release date:** 2027-01-02
- **Status:** Pre-release testing variant — not for daily production use
- **Base:** unofficial `beeper-rs` 4.3.462 (upstream commit `7e86677`), plus the fork's testing changes
- **Fork:** https://github.com/EmissaryMD/Rusty-Beeper

> **Testing variant notice:** This is an independent, unofficial pre-release build. It is not Beeper Desktop, is not affiliated with or endorsed by Beeper Inc. or Automattic Inc. Release archives carry `SHA256SUMS` and are signed with a test minisign key when the repository signing secret is configured. The app checks this fork's GitHub releases for newer testing releases and installs one only after its minisign signature and `SHA256SUMS` line verify against the embedded test key. Keep the official Beeper Desktop app installed as a fallback, and test with `--demo` or copied data before using a real account.

## What this release is

This testing variant is built from the `EmissaryMD/Rusty-Beeper` fork. It combines the security-hardening work, upstream Beeper Desktop tracking tools, call-audio implementation, packaging and update support, and test improvements from the fork's `main` branch into downloadable Linux, native Fedora 45, and Windows binaries.

It is a cumulative release candidate, not a declaration of full Beeper Desktop feature parity. The compatibility boundary is the public Desktop API (`/v1/info`, `/v1/spec`, OpenAPI 4.3.462), not the official app's Electron internals.

## What's new since `testing.4`

- **Add-account gating fix:** a fresh free account is now offered **Connect** on every network instead of the BeeperPlus upgrade screen. `DEFAULT_SUMMARY` carries the free plan's real limits (one account per network, ten total), so the upgrade screen appears only when the account has genuinely exceeded a limit. Regression test `a_fresh_free_account_connects_like_desktop` added; all 298 core and 8 networks UI tests pass.
- **Platform status fix:** a cloud bridge's status is read under either the `bridge-{bridge}` or the plain `{bridge}` account-data key, so WhatsApp and other networks no longer show an unknown status.
- **E2EE recovery after a bridge re-login:** when the bridge reports `wa-logged-out` and incoming messages stay "Waiting for decryption", the recovery-key path restores trust: sign out, sign back in with the 48-character recovery key, and the new device re-establishes the cross-signing chain and receives Megolm room keys. Verified live against a real WhatsApp account: a test message arrived decrypted with zero key withholdings.
- **Duplicate rooms after re-provisioning:** old rooms remain as "You are no longer in the chat" while new messages land in fresh rooms; the chat list offers a merge prompt ("N chats on …") to collapse the duplicates.
- **Bridge invites are accepted automatically:** an invite from the user's own network bridge bot (e.g. `@whatsappbot:beeper.local`) is joined as a normal chat, like Desktop. Previously such an invite stayed a not-joined room and sending failed with "is not a joined Matrix room".

## Differences from the original Beeper Desktop app

- **Implementation:** Native Rust desktop app (`Rusty-Beeper`, iced + wgpu) instead of the official Electron/TypeScript Beeper Desktop app.
- **Installation and updates:** Standalone Linux, native Fedora 45, and Windows archives built from source in this fork. The release workflow publishes archives rather than installers. The app self-updates from this fork's GitHub releases after verifying the minisign signature and `SHA256SUMS` against the embedded test key.
- **Data storage:** Uses its own isolated data folders (`beeper-rs` and `beeper-rs-demo`). It does not write to the original Beeper Desktop `BeeperTexts` folder. Importing copied data from Beeper Desktop is optional.
- **Sign-in:** Email sign-in only. "Continue with Google" is not available.
- **Version tracking:** This build tracks the Desktop API contract and is reconciled with the official Beeper Desktop 4.3.462 Desktop API specification (captured live and stored in `upstream-spec/`).
- **Feature parity:** Implements the public Beeper Desktop API and a large part of the UI, but remains experimental and unofficial. Feature coverage and edge-case behavior can differ from the official app.
- **Remote access:** The Desktop API binds to loopback. Remote Access metadata requires `--allow-remote-api` and is intended for a TLS-terminating reverse proxy or tunnel. The server does not terminate TLS itself.
- **Branding:** Independent community project. Beeper and other product names remain trademarks of their respective owners.

## Security hardening and secrets at rest

- Data and media directories are created and checked at mode `0700`; SQLite database, WAL/SHM sidecars, uploaded media, demo marker, and CLI JSON files use mode `0600` on Unix. SQLite uses `PRAGMA secure_delete=ON`; the store truncates the WAL on close; orphan media files are removed after loading the assets table.
- Demo access tokens are random per demo store (`bp_tok_demo_…`) instead of a fixed shared secret. A `demo` marker file keeps demo profiles isolated after token rotation, and `--demo` uses `beeper-rs-demo` by default.
- `BEEPER_ACCESS_TOKEN` in the environment prints a visibility warning.
- The new `secret_store` module seals the access token with AES-256-GCM. A fresh salt and nonce are generated for every seal, the key is derived with PBKDF2-HMAC-SHA256 (210,000 rounds), and the derived key is zeroized after use. Wrong passphrases, altered ciphertext, and malformed envelopes are rejected.
- Store integration seals and opens the token and migrates an existing plaintext token when encryption is enabled. Encryption remains **opt-in and off by default** through `BEEPER_ENCRYPT_SECRETS=1` (also accepts `true` or `yes`).
- The OS keyring is the production passphrase source: Secret Service on Linux, the login keychain on macOS, and a DPAPI-protected `keyring.json` in the data directory on Windows. A fresh random 256-bit passphrase is generated and stored on first use; `BEEPER_SECRET_PASSPHRASE` remains the test/development override.
- If no passphrase source is available, the token remains plaintext as before. The About tab reports the at-rest state, including when no passphrase is available.
- The BrowserAuth login uses a verified absolute path from `BEEPER_BROWSER`, accepts only HTTPS login URLs, creates a `0700` ephemeral profile, never disables the browser sandbox, and sweeps stale profiles.
- The Beeper Desktop import screen explicitly explains that copying is one-way and leaves Beeper Desktop unchanged. The About/settings UI exposes the at-rest status.
- The KLIPY API key is compiled only with the default `klipy` feature. A `--no-default-features` build contains no third-party KLIPY key and reports GIF search as unavailable.

## Desktop API and upstream tracking

- Desktop API CORS reflects only loopback `http:`/`https:` origins. Unknown `Host` headers return `403`, duplicate security-sensitive headers are rejected, and responses include `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, and `Cache-Control: no-store` unless a route sets its own cache policy.
- Remote Access metadata requires `--allow-remote-api`; the listener stays loopback-bound for a TLS reverse proxy or tunnel.
- `scripts/desktop_upstream.py check` compares the checkout version with Beeper's official stable update feed. The `diff` command compares saved snapshots or two running servers.
- `scripts/sync-desktop-spec.sh` reads `/v1/info` and `/v1/spec` from a running Desktop API server, saves a snapshot in `upstream-spec/`, and reports added, removed, and changed operations, schemas, and other OpenAPI fields.
- `.github/workflows/upstream-drift.yml` checks for newer Beeper Desktop releases weekly and opens or updates an issue when a newer version is found.
- The bundled OpenAPI document and workspace/`APP_VERSION` are synced to Beeper Desktop 4.3.462. The specification retains 68 paths and API version 5.0.0 while refining descriptions, nullability, and schema properties.

## Calls and call UI

- Added a call signalling model and state machine using to-device events, plus a webrtc-rs peer-connection wrapper and signalling transport.
- The call session connects SDP/ICE, pumps peer events, and owns the audio pipeline. Loopback tests exercise ICE, DTLS, SRTP, and audio exchange without a media server.
- Added an Opus audio codec (default feature), microphone capture, speaker playback, and a background audio loop driven by the UI.
- Added in-call mute and end controls. Mute sends silence while keeping the RTP stream flowing, and each new call starts unmuted.

The media path currently uses **webrtc-rs**. A future Element `matrix-rust-rtc` interoperability path remains a separate design and licensing decision.

## Releases, packaging, and self-update

- The release workflow builds Linux, native Fedora 45, and Windows archives, creates `SHA256SUMS`, signs archives with the test minisign key when `MINISIGN_SECRET_KEY` is configured, verifies the signatures, and publishes a GitHub pre-release. If the secret is absent, the workflow warns and publishes `SHA256SUMS` only.
- Added RPM, DEB, and Flatpak packaging assets in `packaging/`, plus a hardened systemd user unit, security/deployment documentation, and `SECURITY.md`. These packaging assets are source files; this release's downloaded assets are the standalone archives listed below.
- The app checks the fork's GitHub releases for newer `v<version>-testing.<n>` releases and offers **Install and restart** or **Skip this version**. A silent check runs at boot when the previous check is older than a day; the demo never checks the network.
- The updater verifies the release minisign signature against the test public key embedded in the binary, checks the `SHA256SUMS` line, extracts the platform binary, and replaces the running executable. Linux uses an atomic rename; Windows moves the old executable aside before renaming the new one.
- The CLI mirrors self-update with `beeper-rs update` and `beeper-rs update --apply`; `--api` selects another releases endpoint for tests. The Help menu includes **Check for Updates**.
- The binary's folder must be writable by the user for self-update. System-installed RPM/DEB packages should be updated through the package manager instead.

## Tests, supply chain, and build fixes

- Added cargo-fuzz targets for the HTTP/WebSocket/query readers, Beeper Desktop import, and sealed-secret envelope. Short smoke runs completed without a crash.
- Added security regression tests for forged `Host`/`Origin` values, setup and OAuth routes, demo-token scoping, file modes, and plaintext/sealed token storage.
- Added cargo-deny policy checks and CycloneDX SBOM generation to CI, and indexed the vendored-crate patches in `vendor/PATCHES.md`.
- Updated `zip` and `zbus` to resolve RustSec advisories, including `RUSTSEC-2026-0752`.
- Fixed current-toolchain Clippy warnings, oclif help-width regressions, and a year-dependent date test.
- Fixed the testing release workflows: the Ubuntu packaging jobs install `mold`, the Fedora job installs CMake and a C++ compiler for Opus, and the Windows updater handles the fallible entry-name API of `zip` 9.
- Fixed Beeper Desktop imports for current `mx_threads` tables declared `WITHOUT ROWID`. Thread ordering now uses the table's `(roomID, rootEventID)` primary key instead of `rowid`, with a regression test covering imported thread read marks and follows.

## Verification

- The bundled OpenAPI document matches the captured live 4.3.462 Desktop API snapshot; the upstream-tracking Python tests pass.
- Fork CI run [531349494444](https://github.com/EmissaryMD/Rusty-Beeper/actions/runs/531349494444) passed `check-and-test`, `supply-chain`, and `sbom` at importer-fix commit `6e84089`. The test job ran formatting, Clippy with warnings denied, Python checks, and the full workspace suite with Weston/Xvfb. Markdown-only follow-up commits are excluded by the workflow's `paths-ignore` rule.
- Local formatting and Clippy pass in both the default and `--no-default-features` configurations. cargo-deny passes advisories, bans, licenses, and sources.
- The macOS and Windows keyring modules were cross-checked against their real dependency versions in isolated scratch crates. A full local cross-workspace build is not available because `ring` requires the Apple/MSVC C toolchains; the `other-os` CI job is manually dispatched.
- The minimal local container lacks Weston/Xvfb for the GUI end-to-end suite, and its real `~/.config/BeeperTexts` changes two sign-in tests. Those environment-dependent tests pass in fork CI.
- The `testing.4` locked release build completed locally. An isolated demo server passed `--version`/`--help` and Desktop API smoke checks: `/v1/info` returned JSON with `no-store`, `/v1/spec` returned OpenAPI 3.1.0 with 68 paths and its documented route-specific cache policy, and the data directory, database, WAL, and media directory retained modes `0700`/`0600`.
- The `testing.5` locked release build completed locally (binary SHA-256 `d1c2adc8fc848ab1415b4ddb021e51fcff364cf56a003a44769cfa795ade6d12`). Live verification against a real WhatsApp account: after a recovery-key sign-in, incoming messages decrypt, the bridge sends room keys to the new device, and a fresh free account is offered Connect instead of the upgrade screen.

## Open items and known limitations

- **Not whole-database encryption:** SQLCipher/whole-database encryption is not included. The database, messages, media, and other state remain plaintext SQLite storage with hardened permissions. Only the access token is sealed, and only when the opt-in is enabled. Fail-closed startup when no keyring/passphrase is available is still pending.
- **Remaining security-plan work:** Additional BrowserAuth/CDP hardening, broader import-consent coverage, neutral/trademark-free default assets, and reproducible-build verification remain.
- **Calls are not yet full parity:** Current calls are audio-only 1:1 calls with the fork's signalling. Incoming calls are auto-accepted rather than presented with an accept/reject prompt; video, screen share, MatrixRTC/Element Call interoperability, and a real two-instance test against a live homeserver remain open.
- **Platform packaging:** Windows MSI/winget and macOS `.app`/`.dmg`, Hardened Runtime, and notarization are not included. RPM, DEB, and Flatpak definitions exist but are not published as assets by this archive release. Android support is not implemented yet.
- **Release trust:** Releases use a test minisign key rather than a production signing identity; Sigstore/attestations and reproducible-binary verification remain future work. A release without `.minisig` files cannot be installed by the minisign-only updater.
- **TLS and remote access:** There is no built-in TLS termination. Non-loopback use requires an external TLS reverse proxy or tunnel.

## Downloads

Each release archive contains the binary, this changelog, `LICENSE`, and `NOTICE`.

- Linux (generic, Ubuntu-built): `beeper-rs-4.3.462-testing.6-linux-x86_64.tar.gz`
- Fedora 45 (native): `beeper-rs-4.3.462-testing.6-fedora-x86_64.tar.gz`
- Windows: `beeper-rs-4.3.462-testing.6-windows-x86_64.zip`
- Checksums: `SHA256SUMS`; the workflow also publishes `<artifact>.minisig` when the signing secret is configured.

Verify a downloaded archive with its checksum and, when present, its signature:

```bash
sha256sum -c SHA256SUMS
minisign -V -p packaging/beeper-rs-testing.pub -m <artifact> -x <artifact>.minisig
```

Run `./beeper-rs --demo` or `beeper-rs.exe --demo` for an offline test account. Use `--data-dir` to choose an isolated data folder.

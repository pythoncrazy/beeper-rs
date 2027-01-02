# Local Testing and Android Plan

**Date:** 2027-01-01  
**Baseline:** `v4.3.462-testing.3` at commit `d25e7ca`  
**Scope:** the unofficial `Rusty-Beeper` testing variant. The compatibility boundary is the public Beeper Desktop API (`/v1/info`, `/v1/spec`, OpenAPI 4.3.462), not Electron internals.

## Safety rules

- Keep the Electron AppImage and the original `~/.config/BeeperTexts` data untouched.
- Use `--demo`, a copied database, or an explicit `--data-dir`; never use the original Beeper data directory as a write target.
- The Desktop API listens on loopback by default. Remote Access still requires a TLS reverse proxy or tunnel.
- Treat the data directory as sensitive: database, media, tokens, and cross-signing keys are not wholly encrypted yet.

## Execution plan

1. **Security record and review**
   - Reconcile the security documentation with the implemented OS-keyring backends.
   - Keep the existing opt-in `BEEPER_ENCRYPT_SECRETS` behavior and the environment passphrase override.
   - Track remaining work explicitly: fail-closed signed-in startup, SQLCipher/whole-database encryption, broader BrowserAuth/import hardening, and production signing/attestations.
2. **Android assessment**
   - Identify the current desktop-only platform, storage, keyring, UI, audio, and packaging boundaries.
   - Define an Android port as platform integration and mobile packaging, reusing the Matrix core, SQLite store, and Desktop API where possible.
3. **Local application build**
   - Build the locked release binary from the clean checkout with the local ALSA shim and no unavailable `sccache` wrapper.
   - Verify `--version`, an isolated headless demo server, `/v1/info`, `/v1/spec`, and security headers.
   - Package the resulting binary and documentation in a local, checksummed artifact.
4. **Verification and handoff**
   - Run focused tests that do not require the unavailable Weston/Xvfb display stack.
   - Record successful checks, environmental limitations, artifact paths, and the remaining open items.

## Android implementation phases

The detailed source assessment and delivery order are in [`android.md`](android.md).

1. Add Android platform detection and app-specific data directories through the Android application context/JNI.
2. Add an Android Keystore-backed keyring backend, or an explicitly documented secure-file fallback; preserve the existing plaintext fallback semantics.
3. Add an `android-activity`/NDK entry point and mobile window/activity lifecycle, or a separate mobile UI shell.
4. Replace or feature-gate Wayland/X11, D-Bus portal, tray, deep-link, single-instance socket, clipboard, media, notification, and external `ffmpeg` integrations.
5. Add Android audio, runtime permissions, touch navigation, lifecycle handling, and APK/AAB packaging with Android signing and an update strategy.
6. Build for Android in CI and test startup, storage, permissions, audio, lifecycle changes, touch input, and the Desktop API on an emulator or device.

The Android crate names already present transitively in `Cargo.lock` do not constitute Android application support.

## Release trust

`v4.3.462-testing.3` is a GitHub pre-release with Linux, Fedora, and Windows archives plus `SHA256SUMS`. Its release does not contain `.minisig` files because `MINISIGN_SECRET_KEY` is not configured. The minisign-only updater cannot install that unsigned release. Configure the secret and publish another testing release when signed artifacts are required; local builds should be verified with their own SHA-256 checksum.

## Execution record — 2027-01-01

- Corrected `SECURITY.md`, `docs/security.md`, and `packaging/README.md` to describe the implemented Linux, macOS, and Windows keyring backends and the checksum-only release fallback.
- The first local release build reached the final workspace crates but hit the command time limit. A resumed build session ended with harness `Shell.NotFoundError`; no Rust compiler error was observed. The existing `target/release/beeper-rs` executable from the `d25e7ca` source was retained. The working tree's subsequent changes were documentation-only.
- Verified `beeper-rs/4.3.462 linux-x64` with `--version` and checked `--help`.
- Ran an isolated headless demo server with an explicit `/tmp/opencode/beeper-rs-local-demo` data directory, `--demo`, and loopback port `23473`. `/v1/info` returned a valid JSON object; `/v1/spec` returned an OpenAPI 3.1.0 document. Responses included `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, and `Cache-Control: no-store`.
- The demo database was `0600` and its data directory was `0700`. The Electron `~/.config/BeeperTexts` directory was not used as a write target.
- Packaged the verified executable, launcher, icon, and documentation as `beeper-rs-local-4.3.462-testing.3.tar.gz` in `/home/emissarymd/Desktop/AI projekts/Majas/`. The archive and all packaged file checksums verify. The executable SHA-256 is `356a9cd76335b1f46e5541736d52f7bd660fbfd3d0ba3a40e243f03c8dee8669`.
- Installed the local executable at `/home/emissarymd/.local/bin/beeper-rs-local` and its desktop launcher at `/home/emissarymd/.local/share/applications/beeper-rs-local.desktop`.
- GUI e2e remains unrun locally because Weston/Xvfb are unavailable; the existing sign-in fuzz tests remain environment-dependent when the real `~/.config/BeeperTexts` exists. Android support remains a planned phase, not an implemented feature.

## Local data-transfer verification — 2027-01-01

- The first GUI import from a current Beeper Desktop 4.3.462 profile failed because its `mx_threads` table is `WITHOUT ROWID` and the importer ordered it by `rowid`. Commit `6e84089` orders by the table's primary key and adds a regression test.
- The transfer was completed into an isolated `~/.config/beeper-rs` profile. The original `~/.config/BeeperTexts` directory was read only as a snapshot and was not used as a write target. The imported profile was signed in, synced, and verified in the GUI.
- The local installed binary and packaged artifact were built before `6e84089`; they run the transferred profile normally, but a fresh GUI import with the old binary still needs the importer fix. Rebuild the local release binary when heavy builds are appropriate.

## Phase 1 execution record — testing.4 (2027-01-01)

- Fork CI run `531349494444` passed `check-and-test`, `supply-chain`, and `sbom` at importer-fix commit `6e84089`. The test job included formatting, Clippy with warnings denied, Python checks, and the full workspace suite with Weston/Xvfb. The later Markdown-only commits are excluded by the CI workflow's `paths-ignore` rule.
- Local formatting, Python compilation and all 11 upstream-tracking unit tests passed. All six `beeper-core` import tests passed, including the new `WITHOUT ROWID` regression test.
- Commit `d22f47f` (`docs(release): prepare testing.4 importer fix`) updated `CHANGELOG-TESTING.md` for the next release and was pushed to `EmissaryMD/Rusty-Beeper` `main`.
- The first locked release-build command reached the final workspace crates but hit the 600-second harness limit (`SIGTERM`), with no compiler error. A resumed `cargo build --release --locked` completed successfully in 8 minutes 28 seconds using the established ALSA shim, empty Rust wrappers, two Cargo jobs, and `BEEPER_RS_RELEASE_TAG=v4.3.462-testing.4`.
- The new executable passed `--version` and `--help`. Its SHA-256 is `e1109fc3f12f8d2fd70cff156d24c7c577ca756f4f86ecee0ca823684029237e`.
- A fresh isolated demo server on loopback port `23475` passed Desktop API smoke checks after the updater-endpoint rename. `/v1/info` returned a JSON object with `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, and `Cache-Control: no-store`; `/v1/spec` returned OpenAPI 3.1.0 with 68 paths and its documented route-specific `Cache-Control: public, max-age=3600` policy. The data directory and media directory were mode `0700`; the database, WAL, SHM, and demo marker were mode `0600`.
- Packaged the rebuilt executable and current documentation as `/home/emissarymd/Desktop/AI projekts/Majas/beeper-rs-local-4.3.462-testing.4.tar.gz`. The archive and every packaged file checksum verify. The adjacent `.sha256` file records the archive digest; the executable SHA-256 is `e1109fc3f12f8d2fd70cff156d24c7c577ca756f4f86ecee0ca823684029237e`.
- Replaced `/home/emissarymd/.local/bin/beeper-rs-local` with the rebuilt executable. A final post-rename GUI launch with `WAYLAND_DISPLAY` removed exposed the X11 window `Beeper | Note to self`; the original Electron `~/.config/BeeperTexts` directory remained untouched.
- Created and pushed tag `v4.3.462-testing.4` at commit `f79e103`. Release run `53139086890` and packaging run `53139087081` were in progress when this record was written.
- Recovered the existing test minisign secret from the local execution record and configured it as the GitHub `MINISIGN_SECRET_KEY` repository secret. A local minisign 0.12 sign/verify check verified the resulting signature against `packaging/beeper-rs-testing.pub`.
- The first release run, `53139086890`, completed successfully in 42m16s but published only the three archives and `SHA256SUMS`; its `sign` job logged `MINISIGN_SECRET_KEY is not set` and uploaded no `.minisig` files. A re-run with the secret configured is being verified separately.
- The three published archives were downloaded and checked against both the GitHub asset digests and the release's `SHA256SUMS`: Fedora `a82beb65bcaaf2280435426fe258b3a93dbadc7c590bce20f201283c1363cd7a`, Linux `3ce435d566becf678b88c16f237ab426807cd38c074a872c387a4dff5fbfce99`, and Windows `7a7edb73d789094dfbb9f810c7981619541a48422f1074eaf18c7c15b8742c0c`. The Windows ZIP integrity check and normalized documentation comparisons passed; Linux and Fedora executables report `beeper-rs/4.3.462 linux-x64`.
- Packaging run `53139087081` completed successfully in 21m2s. Its DEB artifact (`18402471444`) and RPM artifact (`18402806500`) were downloaded through authenticated browser signed URLs. The ZIP digests match the run page: DEB `974e6ca9bee706a9ca4b22f542e7337d5347ae1389e9fc3666dff2fd1c858992`, RPM `c33fe084493eb90443e99b6a7a68e9a3f436b37a9306ea260b526115db969690`. Both ZIP integrity checks passed, and the packages contain the expected executable, launcher, icon, and documentation. The extracted DEB and RPM binaries report `beeper-rs/4.3.462 linux-x64`; their SHA-256 values are `fcb0a59f03177f8a7da3ef4bb8905c0bc8c68ce7b105a4f1bd6f85e66cb5bfc2` and `9ed018bc252fedfbd02567c8bb61b34142ce23104271852db70b06a8f0b44243`, respectively.
- Freshly downloaded repaired `testing.4` assets match their GitHub digests and the release's `SHA256SUMS`. All three archives are byte-identical to the verified CI artifacts, and minisign verification passes for Fedora, Linux, and Windows against `packaging/beeper-rs-testing.pub`. The repaired archive SHA-256 values are Fedora `da6ed03c4c4ebe4f510075e9d7bbeaf1f6a53d631f7f3b1ede74fc97ab8c182c`, Linux `d603d68d1b616709368e92a6a90f02e4137110e6505d36a8b5086e79fbabb592`, and Windows `d67d9975a5be8f8c2d00e69d6836ea2195b5394ba5759c8d324a2bfb9c28b275`.
- The fork's renamed repository is `EmissaryMD/Rusty-Beeper`. Commit `840b71a` updated the updater's releases endpoint, testing documentation, and packaging references and was pushed to `main` over SSH. The existing tag remains at `f79e103` with annotated tag object `9a8efb6`; neither the tag nor the release was rebuilt or moved.
- Rebuilt the locked release after commit `840b71a` using the same two-job ALSA-shim command. The rebuild completed in 12m13s; the resulting executable contains the renamed releases endpoint and passed the version, help, and isolated API checks above.

## WhatsApp login diagnosis and platform-status fix — 2027-01-01

- The user logged out of WhatsApp; clicking WhatsApp in Settings → Accounts opened the Add Account window, which stayed on "Loading...".
- Live `whoami` showed only the `signal` and `hungryserv` bridges, so the WhatsApp account was genuinely gone and had to be re-added; the live `login/flows` for whatsapp returned `M_NOT_FOUND` before the bridge was started.
- The app's `flows()` logic is correct and tested: `Provision::get` returns `Ok(None)` on `M_NOT_FOUND`, then `start_bridge()` is called and the flows are polled up to 15 times at 2-second intervals (the SDK's `ForceStartCloudBridge`), covered by `the_flows_of_a_stopped_bridge_start_it`.
- Started the WhatsApp bridge manually (POST `/bridge/whatsapp/start` → 204); `login/flows` then returned the `qr` and `phone` flows within about two seconds, so the Add Account window proceeds straight to pairing.
- Fixed a platform-status key mismatch: the app read each entry under Desktop's `bridge-` and the bridge, but the live API keys it by the bridge alone. Commit `e35a0d7` reads either key, so the status banner and the `disabled`/`confirm` gating work against the live API. All 12 `add_account` tests pass.
- Rebuilt the locked release binary with the fix using the established two-job ALSA-shim command; the build completed in 8m22s. The executable reports `beeper-rs/4.3.462 linux-x64` and its SHA-256 is `d1512009d34c3b457a121128678f823e5bd500e60229429d55db1ab4fe26c56b`.
- An isolated headless demo server on loopback port `23482` passed the Desktop API smoke checks: `/v1/info` returned JSON with `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, and `Cache-Control: no-store`; `/v1/spec` returned OpenAPI 3.1.0 with 68 paths and its documented `Cache-Control: public, max-age=3600`. The data directory and media directory were mode `0700`; the database was mode `0600`.
- The `testing.4` tag at `f79e103` and its release were not moved; this fix rides the next testing release.

## Add-account gating fix — 2027-01-01

- The user reported that clicking "Add Account" did nothing. Live reads of the account's Matrix account data gave the ground truth: `com.beeper.bridge_account_summary` returns `M_NOT_FOUND` (Rusty-Beeper never writes it, so it is always absent), and `com.beeper.feature_flags` carries `max-accounts: 5` and `max-accounts-per-bridge: 1`, with `bridge:whatsapp` and `bridge:whatsapp:multi-account` on.
- Root cause: `DEFAULT_SUMMARY` had an empty `max.bridges`, so `plan_capped` read a missing per-network limit as `0` for a non-subscribed account and capped every network. A fresh free account was therefore offered the BeeperPlus upgrade on every network instead of Connect, and clicking a network opened the upgrade screen rather than the Add Account window.
- Fix (`fa0dd21`): `DEFAULT_SUMMARY` now carries the free plan's real limits — one account on each network, ten in total — so a fresh free account is offered Connect. `Flags::default()` keeps `summary: Null`, so the default applies only until the account data carries its own.
- All 298 `beeper-core` tests pass. The 8 `networks` UI tests pass, including the new `a_fresh_free_account_connects_like_desktop` regression test. The full `beeper-ui` suite is 699 passed / 7 failed, the same pre-existing environment-dependent window/ALSA fuzz tests that fail at the base commit.

## E2EE recovery after re-login — 2027-01-02

- After the WhatsApp `wa-logged-out` re-login, incoming messages still showed "Waiting for message": the bridge withheld Megolm room keys with `m.unverified` ("The sender has disabled encrypting to unverified devices"). The old device (`SDKZGYCFZO`) was logged out at sign-out; the recovery-key sign-in created device `EVQCKXKOUQ`.
- Sign-in with the 48-char recovery key restored secret storage and the cross-signing chain (master `TZYZ2yx…` signed by `AVNLYJGJSS`, self-signing `9zW1D5…`, user-signing `aMfm2wr…`), verified live via `/keys/query`. The bridge accepted the new device: a live test message arrived decrypted (inbound group sessions 18 -> 146, zero withholdings).
- Old rooms remain as "You are no longer in the chat" after re-provisioning; new messages land in fresh rooms. History of pre-relogin messages is not re-shared to the new rooms.

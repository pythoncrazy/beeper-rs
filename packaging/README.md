# Packaging

This folder holds the packaging assets of the `Rusty-Beeper` testing variant. The hardened deployment guide is
[`docs/security.md`](../docs/security.md). The security policy is [`SECURITY.md`](../SECURITY.md).

Release archives carry `SHA256SUMS` and, when the repository signing secret is configured, `.minisig` signatures.
Check the checksum and signature of a release before you install it; see [Release signing](#release-signing).

## systemd

`systemd/beeper-rs.service` is a hardened **user** unit for the headless Desktop API server. It does not need
root.

```bash
mkdir -p ~/.config/systemd/user
cp packaging/systemd/beeper-rs.service ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now beeper-rs.service
systemctl --user status beeper-rs.service
```

Check the sandbox with `systemd-analyze security beeper-rs.service`. The unit runs the binary from
`~/.local/bin/beeper-rs`. Change the `ExecStart` path if you installed it elsewhere, and add `--data-dir` if
the data folder is not the default.

The unit binds the API to loopback and keeps the data folder and the single-instance socket as the only
writable paths. It drops capabilities, blocks new privileges, and makes the filesystem read-only. See
[`docs/security.md`](../docs/security.md) for the meaning of each directive and for the order in which to
relax them if the service does not start.

## Packaging formats

`build.sh` builds the Linux packages from the working tree into `dist/`:

```bash
packaging/build.sh          # rpm + deb
packaging/build.sh rpm      # rpm only
packaging/build.sh deb      # deb only
```

| Format | Asset | Install |
|---|---|---|
| RPM | `rpm/beeper-rs.spec` | `sudo rpm -Uvh dist/beeper-rs-<version>*.rpm` (Fedora/RHEL) |
| DEB | `deb/DEBIAN/` | `sudo dpkg -i dist/beeper-rs_<version>_amd64.deb` (Debian/Ubuntu) |
| Flatpak | `flatpak/io.github.emissarymd.beeper_rs.yml` | `flatpak-builder --repo=.repo flatpak/io.github.emissarymd.beeper_rs.yml build && flatpak --user install .repo io.github.emissarymd.beeper_rs` |

The RPM and DEB install the binary to `/usr/bin/beeper-rs`, the shared desktop entry
(`beeper-rs.desktop`) to `/usr/share/applications`, and Beeper's trademarked logo (kept for
interoperability, see `NOTICE`) under the project's own name in the hicolor icon directory.
All three keep the app's data in its own folder and are never granted write access to the
Beeper Desktop folder. The Flatpak sandbox confines the app to its own XDG folders.

The build script builds the binary once and reuses it for the RPM (through the spec's
`--with prebuilt` path) and the DEB, so a local run does not invoke cargo inside rpmbuild.
For a fully reproducible RPM, run the spec in its default source mode (cargo inside rpmbuild),
which is what a distribution build uses.

**Not included yet:** Windows MSI/winget and macOS `.app`/`.dmg`. Both need accounts I do not
have — macOS Hardened Runtime and notarization require an Apple Developer account, and a winget
submission requires a Microsoft Partner Center account — so they are documented rather than
guessed. The release workflow keeps producing signed `tar.gz`/`zip` archives with `SHA256SUMS`
until then. See [Release signing](#release-signing).

## Release signing

Every release artifact carries a minisign signature (`<artifact>.minisig`) beside its `SHA256SUMS` line. The
testing variant is signed with a **test** key: a signature proves the artifact came from this repository's release
workflow and was not modified — not that the software is safe. The test public key is
[`beeper-rs-testing.pub`](beeper-rs-testing.pub); verify a release with:

```bash
minisign -V -p packaging/beeper-rs-testing.pub -m beeper-rs-<version>-<platform>.tar.gz
```

The workflow signs with the minisign secret key in the `MINISIGN_SECRET_KEY` repository secret, and skips signing
(with a warning) when it is not set, so a release always carries `SHA256SUMS`. To sign your own releases, generate
a key pair — `minisign -G -p beeper-rs.pub -s beeper-rs.key -W` (the `-W` flag stores the key without a
passphrase so CI can use it) — add the secret key to the `MINISIGN_SECRET_KEY` secret, then commit the public key
and point the workflow's verification step at it.

## Auto-update

The app self-updates from this fork's GitHub releases. It checks the releases endpoint for a newer testing
release (`v<version>-testing.<n>` tags, drafts excluded), verifies the release's minisign signature against the
test public key embedded in the binary (`beeper-rs-testing.pub`, the same key the workflow signs with), checks the
`SHA256SUMS` line, and replaces the running executable — atomically on Linux, and by moving the old one aside on
Windows, where a running executable cannot be renamed over. The binary's folder must be writable by the user for
the self-update to work; a system install (RPM/DEB) updates through its package manager instead. The check runs
silently at boot (at most once a day)
and from the Help menu's "Check for Updates"; a release the user skipped is not offered again. The demo never
reaches the network, so it does not check. The CLI mirrors it: `beeper-rs update` checks, `beeper-rs update
--apply` installs. The updater lives in `crates/beeper-core/src/update.rs`; the build records its release tag
(`BEEPER_RS_RELEASE_TAG`, else `git describe`) so it knows its own version.

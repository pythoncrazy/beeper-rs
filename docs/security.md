# Hardened Packaging and Deployment

This guide shows how to run `beeper-rs` safely on Linux. It covers the data folder, secrets at rest, the
Desktop API server, a hardened systemd user unit, SELinux and AppArmor confinement, the XDG desktop portal,
and backups. The security policy and how to report a problem are in [`SECURITY.md`](../SECURITY.md).

Release archives carry `SHA256SUMS` and, when the repository signing secret is configured, `.minisig` signatures.
Check the checksum and signature of a release before you install it; the test public key is
[`packaging/beeper-rs-testing.pub`](../packaging/beeper-rs-testing.pub). The app's self-updater verifies the same
signature and `SHA256SUMS` line against the embedded test key before it installs a release, so an update that does
not verify is never installed. A release without `.minisig` files cannot be installed by the minisign-only
updater.

## The Data Folder

`Rusty-Beeper` keeps all of its data in one isolated folder. It never writes to the Beeper Desktop folder.

| Platform | Default folder |
|---|---|
| Linux | `~/.config/beeper-rs` |
| macOS | `~/Library/Application Support/beeper-rs` |
| Windows | `%APPDATA%\beeper-rs` |

The folder holds:

- `beeper-rs.db`, `beeper-rs.db-wal`, and `beeper-rs.db-shm` — the SQLite database in WAL mode. It holds the
  account state, including the access token.
- `media/` — downloaded chat attachments.
- `cli/` — the CLI config and the managed targets. This is not the `~/.beeper` of the Beeper CLI.

Set `BEEPER_RS_DATA_DIR` to use another folder. A profile appends a suffix, as in `beeper-rs-<profile>`. The
program refuses to write to a `BeeperTexts` folder.

**Treat the data folder as sensitive.** By default the access token is stored in plaintext. Keep the folder on
an encrypted disk, and do not copy it to a place you do not control.

## Secrets at Rest (Opt-In)

Encryption of the access token is **off by default**. To turn it on, set two environment variables:

```bash
export BEEPER_ENCRYPT_SECRETS=1          # accepts 1, true, or yes
export BEEPER_SECRET_PASSPHRASE='<long passphrase>'
```

The program derives a key from the passphrase with PBKDF2-HMAC-SHA256 and seals the token with AES-256-GCM.
It uses a fresh salt and nonce for every seal. On open it migrates a pre-existing plaintext token. The About
tab shows the at-rest state.

Do not put the passphrase on a command line. It is visible to other processes through `ps` and the process
environment. Put it in a file with `600` permissions and load it from there:

```bash
install -m 600 /dev/null ~/.config/beeper-rs/secrets.env
printf 'BEEPER_SECRET_PASSPHRASE=%s\n' '<long passphrase>' > ~/.config/beeper-rs/secrets.env
```

The OS keyring (Secret Service on Linux, the login keychain on macOS, and DPAPI on Windows) is the production
passphrase source. A fresh random passphrase is generated and stored on first use; `BEEPER_SECRET_PASSPHRASE`
remains the test/development override. If no passphrase source is available, the token remains plaintext as
before. The systemd unit loads an environment-file override with `EnvironmentFile`.

## The Desktop API Server

- The API listens on loopback (`127.0.0.1`) by default, on the first free port from 23373 to 23423.
- `/v1/info` and `/v1/spec` are public configuration/metadata endpoints; protected API routes require a bearer
  access token.
- The program has no TLS termination. Run it behind a reverse proxy that provides TLS.
- **Remote Access** is off by default. With `--allow-remote-api` it changes proxy metadata only; the API still
  binds loopback. Do not expose the API directly to a network. Use a reverse proxy or a tunnel.

To run the headless server by hand:

```bash
beeper-rs serve --host 127.0.0.1 --port 23373
```

## Hardened systemd User Unit

The unit in [`packaging/systemd/beeper-rs.service`](../packaging/systemd/beeper-rs.service) runs the headless
API server as a hardened **user** service. It does not need root.

Install it:

```bash
mkdir -p ~/.config/systemd/user
cp packaging/systemd/beeper-rs.service ~/.config/systemd/user/
systemctl --user daemon-reload
systemctl --user enable --now beeper-rs.service
```

Check the sandbox:

```bash
systemd-analyze security beeper-rs.service
```

The unit uses these directives. Each one limits what the service can do:

| Directive | Effect |
|---|---|
| `NoNewPrivileges=true` | The service cannot gain new privileges through `setuid` or file capabilities. |
| `CapabilityBoundingSet=` | Drops every Linux capability. |
| `RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX` | Only IPv4, IPv6, and local sockets. Blocks raw and packet sockets. |
| `RestrictNamespaces=true` | The service cannot create new namespaces. |
| `LockPersonality=true` | Locks the execution domain. |
| `RestrictRealtime=true` | Blocks the realtime scheduling. |
| `RestrictSUIDSGID=true` | Ignores the `setuid` and `setgid` bits. |
| `ProtectSystem=strict` | Mounts the whole filesystem read-only, except the API filesystems and the writable paths below. |
| `ProtectHome=read-only` | Makes `/home`, `/root`, and `/media` read-only. |
| `ProtectKernelTunables`, `ProtectKernelModules`, `ProtectControlGroups`, `ProtectClock`, `ProtectHostname`, `ProtectKernelLogs` | Blocks writes to kernel interfaces, module loading, cgroup changes, clock changes, hostname changes, and kernel log access. |
| `ProtectProc=invisible`, `ProcSubset=pid` | Hides other processes from the service. |
| `PrivateTmp=true`, `PrivateDevices=true` | Gives the service a private `/tmp` and a private set of device nodes. |
| `MemoryDenyWriteExecute=true` | Blocks memory that is both writable and executable. |
| `ReadWritePaths=%h/.config/beeper-rs %t` | The only writable paths: the data folder and the single-instance socket in `XDG_RUNTIME_DIR`. |

The `%t` in `ReadWritePaths` is the single-instance socket folder (`XDG_RUNTIME_DIR`). The program creates
this socket before it opens the database. If you run with `ALLOW_MULTIPLE_INSTANCES=true`, the program skips
the socket and you can drop `%t`.

If the data folder is not the default, add it to `ReadWritePaths` and change `--data-dir`.

**If the service does not start**, remove these directives in this order and test again after each one:
`MemoryDenyWriteExecute`, `ProtectSystem`, `ProtectHome`, then the `ReadWritePaths`. The two optional
`SystemCallFilter` lines are commented out. Uncomment them only after you test that the service still starts.

## SELinux and AppArmor

The program is a normal user process. It does not need a special SELinux type or an AppArmor profile to run.
Confinement is optional and adds a second layer.

### AppArmor

An AppArmor profile can limit the files and the network access of the program. Here is a starting profile for
the headless server. It allows the data folder, the runtime socket, the standard libraries, and the network.
Adjust the paths to your system.

```apparmor
#include <tunables/global>

profile beeper-rs /usr/local/bin/beeper-rs flags=(enforce) {
  #include <abstractions/base>

  # The data folder and the single-instance socket.
  /home/*/.config/beeper-rs/** rwk,
  /run/user/[0-9]*/beeper-rs-* rw,

  # Read the system resources the program needs.
  /usr/share/hunspell/** r,
  /usr/lib/**/*.so* mr,
  /etc/ld.so.cache r,
  /proc/*/status r,

  # The network: Matrix and the Beeper cloud over TCP, and the local API.
  network inet stream,
  network inet6 stream,
  network unix stream,
}
```

Load it with `apparmor_parser -r beeper-rs.apparmor` and check the log with `dmesg | apparmor_check`.

### SELinux

On an SELinux system, run the program in an unconfined domain, or write a custom policy module. A minimal
policy is beyond the scope of this guide. To check the current domain, run `ps -eZ | grep beeper-rs`. If the
program runs as `unconfined_t`, it is not confined. To confine it, ask the SELinux community for a policy, or
run it inside a container with its own policy.

## The XDG Desktop Portal

On Linux, the program uses the XDG desktop portal for the system colour scheme. It asks the portal whether the
desktop is in light or dark mode, and it follows the change live. The portal is the standard way to reach the
desktop settings on a sandboxed or a remote session.

The program does not need the portal for anything else. It draws its own windows, reads the GTK theme for the
title bar, and opens links with `xdg-open`.

If you package the program as a Flatpak, the portal gives the sandbox access to the notification, the file
picker, and the colour scheme. A Flatpak manifest is not included. If you build one, give the app access to
its own data folder and to the network, and keep the portal interfaces it needs.

## Backups

The database uses WAL mode. A plain file copy while the program runs can capture a torn state. Back up the
data folder in one of these ways:

1. **Stop the service, then copy the folder.** This is the simplest consistent backup.

   ```bash
   systemctl --user stop beeper-rs.service
   cp -a ~/.config/beeper-rs /path/to/backup/beeper-rs
   systemctl --user start beeper-rs.service
   ```

2. **Use a live consistent snapshot with SQLite.** This works while the program runs.

   ```bash
   sqlite3 ~/.config/beeper-rs/beeper-rs.db "VACUUM INTO '/path/to/backup/beeper-rs.db'"
   ```

   `VACUUM INTO` writes a consistent copy and folds the WAL into it. Copy `media/` and `cli/` separately.

Keep the backup as sensitive as the data folder. The access token is plaintext by default, so encrypt the
backup. Do not send it to a place you do not control.

If your backup tool copies the home folder, **exclude the data folder** from the generic copy and back it up
with one of the two methods above. A generic copy can miss the WAL files or capture a torn state.

## Checklist

- [ ] The release `SHA256SUMS` match the downloaded files.
- [ ] The release `.minisig` signatures verify: `minisign -V -p packaging/beeper-rs-testing.pub -m <file>`.
- [ ] The data folder is on an encrypted disk.
- [ ] `BEEPER_ENCRYPT_SECRETS=1` and a `600`-permission passphrase file are set, if you want the token sealed.
- [ ] The API binds loopback only. Use a reverse proxy for TLS and remote access.
- [ ] The systemd user unit is installed and `systemd-analyze security` shows a low exposure.
- [ ] AppArmor or SELinux confinement is enabled, if your distribution supports it.
- [ ] The data folder is excluded from generic home-folder backups and backed up consistently.

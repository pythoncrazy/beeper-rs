# Security Policy

`Rusty-Beeper` is an unofficial native Rust replacement for Beeper Desktop. This page explains how to report a
security problem, what the program stores, and how to run it safely. The hardened packaging guide is
[`docs/security.md`](docs/security.md).

## Report a Vulnerability

Do not open a public issue for a security problem.

1. Open the **Security** tab of the repository and choose **Report a vulnerability** to start a private
   security advisory. This is the preferred channel.
2. If the advisory channel is not available, contact the maintainers privately and include a reproduction.

Please include:

- the version (`beeper-rs --version`) and the operating system,
- the steps that reproduce the problem,
- the result you expected and the result you saw,
- any log lines, without your access token or your passphrase.

The maintainers confirm the report, fix it, and publish a testing release with a changelog that describes the
fix. Please give the maintainers time to fix a problem before you make it public.

## Supported Versions

Only the latest testing release receives security fixes. The releases are pre-release builds, not official
Beeper Desktop. See [`CHANGELOG-TESTING.md`](CHANGELOG-TESTING.md) for the differences from the original app.

## What the Program Stores

`Rusty-Beeper` keeps its data in one isolated directory. It never writes to the Beeper Desktop directory.

| Item | Where | Notes |
|---|---|---|
| Database | `~/.config/beeper-rs/beeper-rs.db` (Linux), `~/Library/Application Support/beeper-rs` (macOS), `%APPDATA%\beeper-rs` (Windows) | SQLite, WAL mode, `STRICT` tables. Holds the account state, including the access token. |
| Media | `beeper-rs/media/` | Downloaded chat attachments. |
| CLI state | `beeper-rs/cli/` | The CLI config and managed targets. Not the `~/.beeper` of the Beeper CLI. |
| Single-instance socket | `$XDG_RUNTIME_DIR/beeper-rs-<hash>` (Linux) | A local socket that raises the window of the first instance. |

The access token is stored in the database. By default it is **plaintext**. The program seals it with a
passphrase only when you opt in. See the encryption section below and [`docs/security.md`](docs/security.md).

## Secrets at Rest (Opt-In)

Secrets-at-rest encryption is **off by default**, so the stored token stays plaintext and the data file is
byte-identical to earlier builds. To turn it on:

```bash
export BEEPER_ENCRYPT_SECRETS=1
export BEEPER_SECRET_PASSPHRASE='<a long passphrase>'
```

- `BEEPER_ENCRYPT_SECRETS` accepts `1`, `true`, or `yes`.
- `BEEPER_SECRET_PASSPHRASE` is the passphrase. The program derives a key from it with PBKDF2-HMAC-SHA256 and
  seals the token with AES-256-GCM. A fresh salt and nonce are used for every seal.
- On open, the program migrates a pre-existing plaintext token to the sealed form.
- The About tab shows the at-rest state: *encrypted*, *encryption is on but no passphrase is set*, or *not
  encrypted*.

The production passphrase source is the OS keyring: Secret Service on Linux, the login keychain on macOS, and a
DPAPI-protected `keyring.json` in the data directory on Windows. A fresh random passphrase is generated and
stored on first use. `BEEPER_SECRET_PASSPHRASE` remains the test/development override. Do not put the passphrase
on a command line; it is visible to other processes. Put it in a `600`-permission file and load it from there, as
[`docs/security.md`](docs/security.md) shows.

## The Desktop API Server

- The Desktop API listens on loopback (`127.0.0.1`) by default, on the first free port from 23373 to 23423.
- `/v1/info` and `/v1/spec` are public configuration/metadata endpoints; protected API routes require a bearer
  access token.
- **Remote Access** is off by default. When you turn it on with `--allow-remote-api`, it changes proxy metadata
  only; the API still binds loopback. Terminate TLS with a reverse proxy or a tunnel. Do not expose the API
  directly to a network.
- The API has no TLS termination of its own. Run it behind a reverse proxy that provides TLS.

## Known Limits

These are not fixed yet. Treat them as known limits when you assess the risk:

- The OS keyring passphrase source is implemented for Linux, macOS, and Windows. If no passphrase source is
  available, the opt-in token remains plaintext; fail-closed signed-in startup is still pending.
- No SQLCipher. The database file itself is not encrypted; only the access token is sealed at rest.
- No TLS termination in the program. Use a reverse proxy.
- Release archives carry `SHA256SUMS`; `.minisig` signatures are published when the repository signing secret is
  configured. Verify both before installing a signed release.
- Google sign-in is not available. Use email.

## Disclosure

Please follow coordinated disclosure. Give the maintainers a reasonable time to release a fix before you make
the details public. The maintainers will credit you in the changelog if you want it.

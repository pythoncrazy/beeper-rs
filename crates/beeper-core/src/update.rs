//! The self-update of the testing variant: the client checks the fork's GitHub releases for a newer testing
//! release, verifies its minisign signature against the test public key embedded in the binary, and replaces its
//! own executable. Desktop updates itself with Electron's `autoUpdater` over Beeper's feed; this fork has no feed,
//! so the updater reads the fork's own releases — the same artifacts the release workflow signs (see
//! `packaging/`). The demo never reaches the network: the check fails at the gate of `net` like every other
//! client, and the UI and the CLI refuse to check in the demo at all.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The test public key the release workflow signs with, embedded at compile time. The updater verifies every
/// release against it; a release signed with any other key does not install.
pub const PUBKEY: &str = include_str!("../../../packaging/beeper-rs-testing.pub");

/// The releases endpoint of the fork, which [`check_and_install`] reads.
pub const RELEASES_URL: &str = "https://api.github.com/repos/EmissaryMD/Rusty-Beeper/releases?per_page=30";

/// How long a silent check waits between two silent checks at boot.
pub const CHECK_EVERY_SECS: i64 = 24 * 60 * 60;

/// Why a check or an install did not work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateError {
    /// The releases endpoint or an asset did not answer, or answered something else than expected.
    Network(String),
    /// The minisign signature of the asset is not valid for the embedded test key.
    Signature,
    /// The asset does not match its line in SHA256SUMS.
    Checksum,
    /// The newest release carries no asset for this platform.
    NoAsset(String),
    /// The release archive does not hold the binary the updater expects.
    Archive(String),
    /// The file system refused the write, the rename, or the state file.
    Io(String),
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Network(e) => write!(f, "{e}"),
            Self::Signature => f.write_str("the minisign signature of the release is not valid for the Rusty-Beeper test key"),
            Self::Checksum => f.write_str("the release does not match its SHA256SUMS line"),
            Self::NoAsset(e) => f.write_str(e),
            Self::Archive(e) => write!(f, "the release archive: {e}"),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for UpdateError {}

/// The version of a testing release: the base `major.minor.patch` of the app, then the testing sequence of the
/// release. The derived order compares two releases: a larger base wins, and within a base the sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32, pub u32);

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}-testing.{}", self.0, self.1, self.2, self.3)
    }
}

/// The version of a release tag like `v4.3.462-testing.2`, or `None` for anything else: the updater only offers
/// the testing channel, and only its well-formed tags.
pub fn parse_tag(tag: &str) -> Option<Version> {
    let rest = tag.strip_prefix('v')?;
    let (base, seq) = rest.split_once("-testing.")?;
    let seq: u32 = seq.parse().ok()?;
    let mut parts = base.split('.');
    let (Some(a), Some(b), Some(c), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else { return None };
    Some(Version(a.parse().ok()?, b.parse().ok()?, c.parse().ok()?, seq))
}

/// The version this build runs: the release tag it was built from, or the Cargo version with sequence 0, which is
/// ahead of every testing release of the same base.
pub fn current_version() -> Version {
    option_env!("BEEPER_RS_TAG").and_then(parse_tag).unwrap_or_else(|| {
        let mut parts = crate::config::APP_VERSION.split('.');
        let num = |p: Option<&str>| p.and_then(|v| v.parse().ok()).unwrap_or(0);
        Version(num(parts.next()), num(parts.next()), num(parts.next()), 0)
    })
}

/// The current time in RFC 3339, the shape of `last_checked` in the state file.
pub fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// One release of the GitHub endpoint, in the fields the updater reads.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Release {
    pub tag_name: String,
    #[serde(default)]
    pub draft: bool,
    pub assets: Vec<Asset>,
}

/// One asset of a release.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
}

/// The releases of the endpoint. A body that is not a release list, or a status that is not a success, is the
/// error of the check.
pub async fn fetch_releases(api: &str) -> Result<Vec<Release>, UpdateError> {
    let resp = crate::cloud::http_client()
        .get(api)
        .header("User-Agent", format!("rusty-beeper/{}", crate::config::APP_VERSION))
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| UpdateError::Network(format!("{api}: {e}")))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| UpdateError::Network(format!("{api}: {e}")))?;
    if !status.is_success() {
        return Err(UpdateError::Network(format!("{api} answered {status}")));
    }
    serde_json::from_str(&text).map_err(|e| UpdateError::Network(format!("{api} gave no release list: {e}")))
}

/// The newest testing release newer than `current`, if the endpoint lists one. Draft releases do not count.
pub fn newest_newer(releases: &[Release], current: Version) -> Option<&Release> {
    releases
        .iter()
        .filter(|r| !r.draft)
        .filter_map(|r| parse_tag(&r.tag_name).map(|v| (v, r)))
        .filter(|(v, _)| *v > current)
        .max_by_key(|(v, _)| *v)
        .map(|(_, r)| r)
}

/// The asset of `release` that this platform installs. The release workflow builds `linux-x86_64` and
/// `windows-x86_64`; any other platform has nothing to install.
pub fn platform_asset(release: &Release) -> Result<&Asset, UpdateError> {
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    if (os != "linux" && os != "windows") || arch != "x86_64" {
        return Err(UpdateError::NoAsset(format!("no testing release is built for {os}-{arch}")));
    }
    let tail = format!("-{os}-{arch}");
    let ext = if os == "windows" { ".zip" } else { ".tar.gz" };
    let tail = format!("{tail}{ext}");
    release
        .assets
        .iter()
        .find(|a| a.name.starts_with("beeper-rs-") && a.name.ends_with(&tail))
        .ok_or_else(|| UpdateError::NoAsset(format!("release {} carries no {tail} asset", release.tag_name)))
}

/// What a newer release is, without downloading it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateCheck {
    /// The tag of the release, like `v4.3.462-testing.3`.
    pub tag: String,
    /// The version the tag parses to.
    pub version: Version,
    /// The name of the asset of this platform.
    pub asset: String,
    /// Where the asset downloads from.
    pub url: String,
}

impl UpdateCheck {
    fn of(release: &Release) -> Result<Self, UpdateError> {
        let asset = platform_asset(release)?;
        Ok(Self {
            version: parse_tag(&release.tag_name).expect("newest_newer parsed the tag"),
            tag: release.tag_name.clone(),
            asset: asset.name.clone(),
            url: asset.browser_download_url.clone(),
        })
    }
}

/// One GET of the updater: the bytes of `url`, or the status and the body of the refusal.
async fn download(url: &str) -> Result<Vec<u8>, UpdateError> {
    let resp = crate::cloud::http_client()
        .get(url)
        .header("User-Agent", format!("rusty-beeper/{}", crate::config::APP_VERSION))
        .send()
        .await
        .map_err(|e| UpdateError::Network(format!("{url}: {e}")))?;
    let status = resp.status();
    let bytes = resp.bytes().await.map_err(|e| UpdateError::Network(format!("{url}: {e}")))?;
    if !status.is_success() {
        return Err(UpdateError::Network(format!("{url} answered {status}")));
    }
    Ok(bytes.to_vec())
}

/// The parsed minisign signature file: the key id, the signature of the file, the signature of the trusted
/// comment, and the comment itself without its prefix.
struct SigFile {
    keynum: [u8; 8],
    sig: [u8; 64],
    global_sig: [u8; 64],
    trusted_comment: String,
}

fn b64(line: Option<&str>) -> Result<Vec<u8>, UpdateError> {
    STANDARD.decode(line.ok_or(UpdateError::Signature)?).map_err(|_| UpdateError::Signature)
}

/// The public key file: its comment line, then the base64 of the 42-byte blob `Ed` + key id + key.
fn parse_pubkey(text: &str) -> Result<([u8; 8], Vec<u8>), UpdateError> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let comment = lines.next().ok_or(UpdateError::Signature)?;
    if !comment.starts_with("untrusted comment:") {
        return Err(UpdateError::Signature);
    }
    let blob = b64(lines.next())?;
    if blob.len() != 42 || blob[0] != b'E' || blob[1] != b'd' {
        return Err(UpdateError::Signature);
    }
    let mut keynum = [0u8; 8];
    keynum.copy_from_slice(&blob[2..10]);
    Ok((keynum, blob[10..].to_vec()))
}

/// The signature file: its comment line, the base64 of the 74-byte blob `ED` + key id + signature, the trusted
/// comment, and the base64 of the 64-byte signature of the comment. Only the prehashed format: minisign rejects
/// the legacy `Ed` format by default, and so does the updater.
fn parse_sig(text: &str) -> Result<SigFile, UpdateError> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let comment = lines.next().ok_or(UpdateError::Signature)?;
    if !comment.starts_with("untrusted comment:") {
        return Err(UpdateError::Signature);
    }
    let blob = b64(lines.next())?;
    if blob.len() != 74 || blob[0] != b'E' || blob[1] != b'D' {
        return Err(UpdateError::Signature);
    }
    let mut keynum = [0u8; 8];
    let mut sig = [0u8; 64];
    keynum.copy_from_slice(&blob[2..10]);
    sig.copy_from_slice(&blob[10..]);
    let comment = lines.next().ok_or(UpdateError::Signature)?;
    let trusted = comment.strip_prefix("trusted comment: ").ok_or(UpdateError::Signature)?;
    if trusted.contains('\r') {
        return Err(UpdateError::Signature);
    }
    let global = b64(lines.next())?;
    if global.len() != 64 {
        return Err(UpdateError::Signature);
    }
    let mut global_sig = [0u8; 64];
    global_sig.copy_from_slice(&global);
    Ok(SigFile { keynum, sig, global_sig, trusted_comment: trusted.to_string() })
}

/// Verify the minisign signature of `data` against `pubkey_text`, the way minisign itself verifies it: the
/// Ed25519 signature covers the BLAKE2b-512 of the file — minisign prehashes with `crypto_generichash` — and a
/// second Ed25519 signature covers the first signature followed by the trusted comment. The key ids must match.
pub fn verify_minisign(data: &[u8], sig_text: &str, pubkey_text: &str) -> Result<(), UpdateError> {
    let (keynum, pk) = parse_pubkey(pubkey_text)?;
    let sig = parse_sig(sig_text)?;
    if sig.keynum != keynum {
        return Err(UpdateError::Signature);
    }
    let pubkey = ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &pk);
    let hash = blake2b_512(data);
    pubkey.verify(&hash, &sig.sig).map_err(|_| UpdateError::Signature)?;
    let mut signed = Vec::with_capacity(64 + sig.trusted_comment.len());
    signed.extend_from_slice(&sig.sig);
    signed.extend_from_slice(sig.trusted_comment.as_bytes());
    pubkey.verify(&signed, &sig.global_sig).map_err(|_| UpdateError::Signature)
}

/// The BLAKE2b-512 of `data`, unkeyed: what minisign signs in its prehashed `ED` format.
fn blake2b_512(data: &[u8]) -> Vec<u8> {
    use digest::Digest;
    let mut hasher = <blake2::Blake2b512 as Digest>::new();
    hasher.update(data);
    hasher.finalize().to_vec()
}

/// Check the asset against its line in SHA256SUMS, the shape the release workflow writes: `<hex>  <name>`.
pub fn verify_checksum(data: &[u8], sums: &str, name: &str) -> Result<(), UpdateError> {
    let hash = ring::digest::digest(&ring::digest::SHA256, data);
    let want: String = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    for line in sums.lines() {
        let mut fields = line.split_whitespace();
        let (Some(hash), Some(file), None) = (fields.next(), fields.next(), fields.next()) else { continue };
        if hash == want && file == name {
            return Ok(());
        }
    }
    Err(UpdateError::Checksum)
}

/// The SHA256SUMS beside an asset: the same folder, the fixed name.
fn sums_url(asset_url: &str) -> String {
    match asset_url.rfind('/') {
        Some(i) => format!("{}/SHA256SUMS", &asset_url[..i]),
        None => "SHA256SUMS".into(),
    }
}

/// What a check found, and what an install did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateOutcome {
    /// This build is the newest testing release.
    UpToDate(Version),
    /// A newer release exists; nothing was installed, because a check does not install.
    Available(UpdateCheck),
    /// The new binary is in place; the app must relaunch to run it.
    Applied(UpdateCheck),
}

/// Check the fork's releases for a newer testing release, and, when `apply`, install it over the running binary.
/// `api` overrides the releases endpoint, for the tests. A release installs only when its minisign signature
/// verifies against [`PUBKEY`] and its SHA256SUMS line matches.
pub async fn check_and_install(apply: bool, api: Option<&str>) -> Result<UpdateOutcome, UpdateError> {
    let releases = fetch_releases(api.unwrap_or(RELEASES_URL)).await?;
    let current = current_version();
    let Some(release) = newest_newer(&releases, current) else {
        return Ok(UpdateOutcome::UpToDate(current));
    };
    let check = UpdateCheck::of(release)?;
    if !apply {
        return Ok(UpdateOutcome::Available(check));
    }
    let bytes = download(&check.url).await?;
    let sig = download(&format!("{}.minisig", check.url)).await?;
    verify_minisign(&bytes, &String::from_utf8_lossy(&sig), PUBKEY)?;
    let sums = download(&sums_url(&check.url)).await?;
    verify_checksum(&bytes, &String::from_utf8_lossy(&sums), &check.asset)?;
    install(&extract_binary(&bytes)?)?;
    Ok(UpdateOutcome::Applied(check))
}

/// Replace the running binary with `bytes`. The write goes to a temporary file beside the binary, so the rename
/// stays within one file system and the running process keeps its old inode: on Linux the rename is atomic and
/// the process runs on until it exits. Windows will not rename over a running executable, so the old one moves
/// aside first, the new one takes its place, and the leftover is removed best effort.
pub fn install(bytes: &[u8]) -> Result<(), UpdateError> {
    let exe = std::env::current_exe().map_err(|e| UpdateError::Io(e.to_string()))?;
    replace(&exe, bytes)
}

fn replace(exe: &Path, bytes: &[u8]) -> Result<(), UpdateError> {
    let tmp = beside(exe, "tmp");
    std::fs::write(&tmp, bytes).map_err(|e| UpdateError::Io(e.to_string()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).map_err(|e| UpdateError::Io(e.to_string()))?;
        std::fs::rename(&tmp, exe).map_err(|e| UpdateError::Io(e.to_string()))?;
    }
    #[cfg(windows)]
    {
        let old = beside(exe, "old");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(exe, &old).map_err(|e| UpdateError::Io(e.to_string()))?;
        if let Err(e) = std::fs::rename(&tmp, exe) {
            let _ = std::fs::rename(&old, exe);
            return Err(UpdateError::Io(e.to_string()));
        }
        let _ = std::fs::remove_file(&old);
    }
    Ok(())
}

/// A file beside `exe` with a distinguishing suffix, on the same file system so the rename stays atomic.
fn beside(exe: &Path, what: &str) -> PathBuf {
    let name = exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "beeper-rs".into());
    exe.with_file_name(format!("{name}.{what}.{}", std::process::id()))
}

/// The update state of a data folder: when the last silent check ran, and the release the user skipped.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpdateState {
    pub last_checked: Option<String>,
    pub dismissed: Option<String>,
}

/// The state file of a data folder.
pub fn state_path(data_dir: &Path) -> PathBuf {
    data_dir.join("update-state.json")
}

/// The state of the data folder, or the default when the file is missing or unreadable.
pub fn load_state(data_dir: &Path) -> UpdateState {
    std::fs::read(state_path(data_dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Write the state of the data folder. A state that does not write does not break the check.
pub fn save_state(data_dir: &Path, state: &UpdateState) -> Result<(), UpdateError> {
    let body = serde_json::to_vec_pretty(state).map_err(|e| UpdateError::Io(e.to_string()))?;
    std::fs::write(state_path(data_dir), body).map_err(|e| UpdateError::Io(e.to_string()))
}

/// Whether a silent check is due: none ran in this data folder, or the last one is older than
/// [`CHECK_EVERY_SECS`].
pub fn check_due(state: &UpdateState) -> bool {
    match state.last_checked.as_deref().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()) {
        None => true,
        Some(last) => last.with_timezone(&chrono::Utc) + chrono::TimeDelta::seconds(CHECK_EVERY_SECS) < chrono::Utc::now(),
    }
}

/// The binary inside the release archive: the file named like the platform's executable, directly under the
/// archive's top folder. The docs of the archive do not install.
fn extract_binary(archive: &[u8]) -> Result<Vec<u8>, UpdateError> {
    let name = if cfg!(windows) { "beeper-rs.exe" } else { "beeper-rs" };
    #[cfg(windows)]
    {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive)).map_err(|e| UpdateError::Archive(e.to_string()))?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| UpdateError::Archive(e.to_string()))?;
            let entry_name = entry.name().map_err(|e| UpdateError::Archive(e.to_string()))?;
            if entry.is_file() && Path::new(entry_name.as_ref()).file_name().is_some_and(|n| n == name) {
                let mut bytes = Vec::new();
                std::io::Read::read_to_end(&mut entry, &mut bytes).map_err(|e| UpdateError::Archive(e.to_string()))?;
                return Ok(bytes);
            }
        }
        Err(UpdateError::Archive(format!("the archive holds no {name}")))
    }
    #[cfg(not(windows))]
    {
        use std::io::Read as _;
        let gz = flate2::read::GzDecoder::new(archive);
        let mut tar = tar::Archive::new(gz);
        for entry in tar.entries().map_err(|e| UpdateError::Archive(e.to_string()))? {
            let mut entry = entry.map_err(|e| UpdateError::Archive(e.to_string()))?;
            let path = entry.path().map_err(|e| UpdateError::Archive(e.to_string()))?;
            if entry.header().entry_type().is_file() && path.file_name().is_some_and(|n| n == name) {
                let mut bytes = Vec::new();
                entry.read_to_end(&mut bytes).map_err(|e| UpdateError::Archive(e.to_string()))?;
                return Ok(bytes);
            }
        }
        Err(UpdateError::Archive(format!("the archive holds no {name}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fixture: a real minisign 0.12 signature over `FIXTURE_DATA`, made with the test key whose public key
    /// the binary embeds. The updater accepts it, and rejects everything around it.
    const FIXTURE_DATA: &[u8] = b"beeper-rs update fixture payload\n";
    const FIXTURE_SIG: &str = "untrusted comment: signature from minisign secret key
RUQ6U5aFmQAnnhfvYX4SehXGCruhHokY9Jy2DkReFh7ZUyz7zSvEoCBpBYOK2Fcqt3Re5DpZ7X8RB4YAD39FJfDwBWBebHPM/AA=
trusted comment: timestamp:1798739441	file:payload.bin	hashed
2NT+GHqOyI9UnORFWUGdLcmwxtMwwB3/pbEA9r3wGFaUDI0s4er+u53l8ouPDajwIuFXREJ5kv5WlKfxXq3NDQ==
";

    #[test]
    fn tags_parse_strictly() {
        assert_eq!(parse_tag("v4.3.462-testing.2"), Some(Version(4, 3, 462, 2)));
        assert_eq!(parse_tag("v1.0.0-testing.0"), Some(Version(1, 0, 0, 0)));
        assert_eq!(parse_tag("4.3.462-testing.1"), None, "a tag without the v prefix is not a release tag");
        assert_eq!(parse_tag("v4.3.462"), None, "a release without a testing sequence is not the testing channel");
        assert_eq!(parse_tag("v4.3.462-testing.x"), None);
        assert_eq!(parse_tag("v4.3-testing.1"), None, "a base needs major, minor and patch");
        assert_eq!(parse_tag("v4.3.462.1-testing.1"), None);
    }

    #[test]
    fn the_newest_newer_wins() {
        let release = |tag: &str, draft: bool| Release {
            tag_name: tag.into(),
            draft,
            assets: vec![Asset {
                name: format!("beeper-rs-{tag}-linux-x86_64.tar.gz"),
                browser_download_url: format!("https://example.test/{tag}"),
            }],
        };
        let same_base = [release("v4.3.462-testing.1", false), release("v4.3.462-testing.3", false), release("v4.3.462-testing.2", false)];
        assert_eq!(
            newest_newer(&same_base, Version(4, 3, 462, 0)).map(|r| r.tag_name.as_str()),
            Some("v4.3.462-testing.3"),
            "the highest sequence of the base wins"
        );
        let releases = [
            release("v4.3.462-testing.3", false),
            release("v4.3.463-testing.1", false),
            release("v4.3.464-testing.1", true),
            release("v4.2.0-testing.9", false),
        ];
        assert_eq!(
            newest_newer(&releases, Version(4, 3, 462, 3)).map(|r| r.tag_name.as_str()),
            Some("v4.3.463-testing.1"),
            "the newer base wins over any sequence of the old one"
        );
        assert_eq!(newest_newer(&releases, Version(4, 3, 463, 1)), None, "the highest release is up to date");
        let only_drafts = [release("v9.0.0-testing.1", true)];
        assert_eq!(newest_newer(&only_drafts, Version(1, 0, 0, 0)), None, "a draft release does not install");
    }

    #[test]
    fn the_fixture_signature_verifies() {
        verify_minisign(FIXTURE_DATA, FIXTURE_SIG, PUBKEY).expect("the real minisign signature verifies");
    }

    #[test]
    fn a_tampered_file_does_not() {
        let mut data = FIXTURE_DATA.to_vec();
        data[0] ^= 1;
        assert_eq!(verify_minisign(&data, FIXTURE_SIG, PUBKEY), Err(UpdateError::Signature));
    }

    #[test]
    fn a_tampered_signature_does_not() {
        let lines: Vec<&str> = FIXTURE_SIG.lines().collect();
        let mut blob = STANDARD.decode(lines[1]).expect("the fixture signature decodes");
        blob[20] ^= 1;
        let encoded = STANDARD.encode(&blob);
        let mut text = String::new();
        for (i, line) in lines.iter().enumerate() {
            if i == 1 {
                text.push_str(&encoded);
            } else {
                text.push_str(line);
            }
            text.push('\n');
        }
        assert_eq!(verify_minisign(FIXTURE_DATA, &text, PUBKEY), Err(UpdateError::Signature));
    }

    #[test]
    fn another_key_does_not() {
        use ring::signature::KeyPair as _;
        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).expect("generate a test key");
        let pair = ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("parse the test key");
        let pk = pair.public_key().as_ref().to_vec();
        let mut blob = vec![b'E', b'd'];
        blob.extend_from_slice(&[0; 8]);
        blob.extend_from_slice(&pk);
        let pubkey = format!("untrusted comment: minisign public key test\n{}\n", STANDARD.encode(blob));
        assert_eq!(verify_minisign(FIXTURE_DATA, FIXTURE_SIG, &pubkey), Err(UpdateError::Signature));
    }

    #[test]
    fn the_legacy_format_does_not() {
        let mut blob = STANDARD.decode(FIXTURE_SIG.lines().nth(1).expect("the sig line")).expect("decodes");
        blob[1] = b'd';
        let encoded = STANDARD.encode(&blob);
        let mut text = String::new();
        for (i, line) in FIXTURE_SIG.lines().enumerate() {
            if i == 1 {
                text.push_str(&encoded);
            } else {
                text.push_str(line);
            }
            text.push('\n');
        }
        assert_eq!(verify_minisign(FIXTURE_DATA, &text, PUBKEY), Err(UpdateError::Signature), "the legacy Ed format does not verify");
    }

    #[test]
    fn checksums_match_their_line() {
        let hash = ring::digest::digest(&ring::digest::SHA256, FIXTURE_DATA);
        let hash: String = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        let sums = format!("deadbeef  other.bin\n{hash}  payload.bin\n");
        verify_checksum(FIXTURE_DATA, &sums, "payload.bin").expect("the line matches");
        assert_eq!(verify_checksum(FIXTURE_DATA, &sums, "other.bin"), Err(UpdateError::Checksum), "the name must match too");
        assert_eq!(verify_checksum(b"tampered", &sums, "payload.bin"), Err(UpdateError::Checksum));
    }

    #[cfg(unix)]
    #[test]
    fn the_archive_gives_its_binary() {
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        {
            let mut ar = tar::Builder::new(&mut gz);
            let mut header = tar::Header::new_gnu();
            header.set_mode(0o644);
            header.set_size(4);
            ar.append_data(&mut header, "beeper-rs-4.3.462-testing.1-linux-x86_64/CHANGELOG-TESTING.md", &b"docs"[..])
                .expect("append the docs");
            let mut header = tar::Header::new_gnu();
            header.set_mode(0o755);
            header.set_size(14);
            ar.append_data(&mut header, "beeper-rs-4.3.462-testing.1-linux-x86_64/beeper-rs", &b"the new binary"[..])
                .expect("append the binary");
            ar.finish().expect("finish the archive");
        }
        let archive = gz.finish().expect("finish the gzip");
        assert_eq!(extract_binary(&archive).expect("the binary is inside"), b"the new binary");
        let mut empty = tar::Builder::new(Vec::new());
        empty.finish().expect("finish the empty archive");
        let archive = empty.into_inner().expect("the bytes");
        assert!(matches!(extract_binary(&archive), Err(UpdateError::Archive(_))));
    }

    #[cfg(windows)]
    #[test]
    fn the_zip_gives_its_binary() {
        let mut w = zip::ZipWriter::new(Vec::new());
        let opts = zip::write::SimpleFileOptions::default();
        w.start_file("beeper-rs-4.3.462-testing.1-windows-x86_64/NOTICE", opts).expect("start the notice");
        w.write_all(b"docs").expect("write the notice");
        w.start_file("beeper-rs-4.3.462-testing.1-windows-x86_64/beeper-rs.exe", opts).expect("start the binary");
        w.write_all(b"the new binary").expect("write the binary");
        let archive = w.finish().expect("finish the zip");
        assert_eq!(extract_binary(&archive).expect("the binary is inside"), b"the new binary");
    }

    #[test]
    fn the_install_replaces_the_file() {
        let dir = std::env::temp_dir().join(format!("beeper-rs-update-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("the temp dir");
        let exe = dir.join("beeper-rs");
        std::fs::write(&exe, b"the old binary").expect("the old file");
        replace(&exe, b"the new binary").expect("the replace");
        assert_eq!(std::fs::read(&exe).expect("read the new file"), b"the new binary");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&exe).expect("metadata").permissions().mode();
            assert_eq!(mode & 0o777, 0o755, "the new binary is executable");
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_state_round_trips() {
        let dir = std::env::temp_dir().join(format!("beeper-rs-state-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("the temp dir");
        assert_eq!(load_state(&dir), UpdateState::default(), "a missing file gives the default");
        let state = UpdateState { last_checked: Some(now_rfc3339()), dismissed: Some("v4.3.462-testing.2".into()) };
        save_state(&dir, &state).expect("write the state");
        assert_eq!(load_state(&dir), state);
        assert!(!check_due(&state), "a check from moments ago is not due");
        assert!(check_due(&UpdateState::default()), "a state with no check is due");
        std::fs::remove_dir_all(&dir).ok();
    }
}

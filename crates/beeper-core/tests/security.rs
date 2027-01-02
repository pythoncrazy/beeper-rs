//! The at-rest security regressions: the database file never shows the plaintext access token when encryption is
//! on, and the profile files are private on disk. The HTTP-level regressions (forged Host and Origin, the demo
//! token) live in `crates/beeper-api/tests/security.rs`.
//!
//! The `testing` helpers of the crate are feature-gated, so this file carries its own isolated temp folder and
//! the env-var lock.

use beeper_core::config::CentralConfig;
use beeper_core::store::BeeperStore;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

const TOKEN: &str = "bp_tok_regression_secret_12345";

/// A fresh isolated folder for one test, under the system temp dir.
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("beeper-rs-security-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create the test folder");
    dir
}

/// Serializes the tests that set `BEEPER_SECRET_PASSPHRASE`, the same lock the crate's own tests share.
fn secret_env_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

/// The bytes of the database and its sidecars, as `strings` would see them.
fn database_bytes(db: &std::path::Path) -> Vec<u8> {
    let mut bytes = std::fs::read(db).expect("read the database file");
    for suffix in ["-wal", "-shm"] {
        if let Ok(extra) = std::fs::read(db.with_extension(format!("db{suffix}"))) {
            bytes.extend(extra);
        }
    }
    bytes
}

fn contains(bytes: &[u8], needle: &str) -> bool {
    bytes.windows(needle.len()).any(|w| w == needle.as_bytes())
}

/// With the at-rest encryption opt-in, the stored token is sealed: the database file holds the sealed form and
/// never the plaintext, and reopening the store opens the token in memory.
#[test]
fn the_database_never_shows_the_plaintext_token_when_encryption_is_on() {
    let _guard = secret_env_lock().lock().unwrap();
    std::env::set_var("BEEPER_SECRET_PASSPHRASE", "regression-passphrase");
    let mut config = CentralConfig::new(temp_dir("db-strings-on"), "127.0.0.1".into(), 23395, None);
    config.encrypt_secrets = true;
    {
        let mut st = BeeperStore::from_config(config.clone());
        st.beeper_state.access_token = TOKEN.into();
        st.persist_state_to_sqlite();
    }
    let bytes = database_bytes(&config.db_path);
    assert!(!contains(&bytes, TOKEN), "the plaintext token is in the database file");
    assert!(contains(&bytes, beeper_core::secret_store::SEALED_PREFIX), "the stored token is sealed");
    let st = BeeperStore::from_config(config);
    assert_eq!(st.beeper_state.access_token, TOKEN, "the token is opened in memory");
    drop(st);
    std::env::remove_var("BEEPER_SECRET_PASSPHRASE");
}

/// With the opt-in off — the default — the token stays plaintext in the database, exactly what the original app
/// writes; this test pins that documented default so a future change cannot flip it silently.
#[test]
fn the_database_keeps_the_plaintext_token_when_encryption_is_off() {
    let _guard = secret_env_lock().lock().unwrap();
    std::env::remove_var("BEEPER_SECRET_PASSPHRASE");
    let mut config = CentralConfig::new(temp_dir("db-strings-off"), "127.0.0.1".into(), 23396, None);
    config.encrypt_secrets = false;
    {
        let mut st = BeeperStore::from_config(config.clone());
        st.beeper_state.access_token = TOKEN.into();
        st.persist_state_to_sqlite();
    }
    let bytes = database_bytes(&config.db_path);
    assert!(contains(&bytes, TOKEN), "the plaintext token is in the database file with encryption off");
}

/// The data folder, the database, the media folder, and the WAL are private on disk: the modes a profile is
/// created with, asserted end to end rather than in the unit tests of the store.
#[test]
#[cfg(unix)]
fn the_profile_files_are_private_on_disk() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("private-profile");
    let mut config = CentralConfig::new(dir.clone(), "127.0.0.1".into(), 23390, None);
    config.demo = true;
    let st = BeeperStore::from_config(config.clone());
    st.persist_state_to_sqlite();
    let mode = |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&config.data_dir), 0o700, "the data folder");
    assert_eq!(mode(&config.assets_dir), 0o700, "the media folder");
    assert_eq!(mode(&config.db_path), 0o600, "the database");
    let wal = config.db_path.with_extension("db-wal");
    if wal.exists() {
        assert_eq!(mode(&wal), 0o600, "the WAL");
    }
    drop(st);
    let _ = std::fs::remove_dir_all(dir);
}

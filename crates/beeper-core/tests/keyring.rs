//! The OS keyring integration: the real backend round-trips a passphrase when the machine has one — the Secret
//! Service of a D-Bus session on Linux — and reports itself unavailable when it does not, so the callers keep the
//! token plaintext. The test adapts to the machine, so it passes both headless and on a desktop with a keyring.
//!
//! The round-trip uses a test-only service and account, so it never touches the production entry; the
//! `SecretStore::open` source chain is covered deterministically by the `MemoryKeyring` unit tests.

use beeper_core::keyring::{Keyring, KeyringError, OsKeyring};
use beeper_core::secret_store::{AtRestStatus, PASSPHRASE_ENV};
use std::sync::{Mutex, OnceLock};

/// A service name of the tests, so the round-trip never touches the production entry.
const TEST_SERVICE: &str = "beeper-rs-keyring-test";
const TEST_ACCOUNT: &str = "round-trip";

/// Serializes the tests that read the environment, the same lock the crate's own tests share.
fn env_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

/// The OS keyring round-trips a passphrase through the real backend when one is reachable, and removes the entry
/// again; when it is not reachable it reports unavailable, which is what the callers rely on to keep the token
/// plaintext.
#[test]
fn the_os_keyring_round_trips_through_the_real_backend_when_reachable() {
    let keyring = OsKeyring::new(std::env::temp_dir());
    match keyring.read(TEST_SERVICE, TEST_ACCOUNT) {
        Ok(_) => {
            keyring.write(TEST_SERVICE, TEST_ACCOUNT, "os-keyring-passphrase").expect("the keyring accepts the write");
            assert_eq!(
                keyring.read(TEST_SERVICE, TEST_ACCOUNT).unwrap(),
                Some("os-keyring-passphrase".to_string()),
                "the written entry reads back"
            );
            keyring.delete(TEST_SERVICE, TEST_ACCOUNT).expect("the keyring accepts the delete");
            assert_eq!(keyring.read(TEST_SERVICE, TEST_ACCOUNT).unwrap(), None, "the deleted entry reads as none");
        }
        Err(KeyringError::Unavailable(_)) => {
            // No keyring on this machine — headless CI, a container — so the callers keep the token plaintext.
        }
        Err(other) => panic!("unexpected keyring error: {other}"),
    }
}

/// The at-rest status against the real keyring: when the keyring is unreachable and the env var is unset, no
/// passphrase is available, which is the graceful degradation the callers rely on.
#[test]
fn the_at_rest_status_matches_the_real_keyring() {
    let _guard = env_lock().lock().unwrap();
    std::env::remove_var(PASSPHRASE_ENV);
    let config = beeper_core::config::CentralConfig::new(std::env::temp_dir(), "127.0.0.1".into(), 23392, None);
    let keyring = OsKeyring::new(config.data_dir.clone());
    let reachable = keyring.read(beeper_core::keyring::SERVICE, beeper_core::keyring::ACCOUNT).is_ok();
    let status = AtRestStatus::of(&config);
    assert_eq!(status.encrypted, config.encrypt_secrets);
    if !reachable {
        assert!(!status.passphrase_available, "no keyring means no passphrase");
    }
}

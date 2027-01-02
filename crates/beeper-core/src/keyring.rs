//! The OS keyring: the production source of the at-rest passphrase.
//!
//! The passphrase comes from the `BEEPER_SECRET_PASSPHRASE` environment variable in tests and development, and
//! from the OS keyring in production: the Secret Service of a D-Bus session on Linux, the login keychain on
//! macOS, and a DPAPI-protected file in the data dir on Windows, whose blob only the user's account can open. A
//! fresh random passphrase is generated and stored on first use, so the opt-in needs no user-chosen passphrase
//! and the token stays sealed under it across runs.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

/// The keyring service of the beeper-rs entry.
pub const SERVICE: &str = "beeper-rs";

/// The keyring account of the at-rest passphrase entry.
pub const ACCOUNT: &str = "access-token-passphrase";

/// Why the OS keyring could not serve a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyringError {
    /// The keyring is unreachable — no D-Bus session on Linux, no keychain access on macOS, no DPAPI on Windows —
    /// or the stored entry cannot be read or written.
    Unavailable(String),
    /// The entry does not exist.
    NoEntry,
}

impl std::fmt::Display for KeyringError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(e) => write!(f, "the OS keyring is unavailable: {e}"),
            Self::NoEntry => write!(f, "the keyring has no entry"),
        }
    }
}

impl std::error::Error for KeyringError {}

/// A keyring that holds the at-rest passphrase: the OS keyring ([`OsKeyring`]) in production, and an in-memory
/// double ([`MemoryKeyring`]) for the tests.
pub trait Keyring {
    /// The entry, or `None` when there is none.
    fn read(&self, service: &str, account: &str) -> Result<Option<String>, KeyringError>;
    /// Store the entry, replacing any existing one.
    fn write(&self, service: &str, account: &str, secret: &str) -> Result<(), KeyringError>;
    /// Remove the entry.
    fn delete(&self, service: &str, account: &str) -> Result<(), KeyringError>;
}

/// The OS keyring: the Secret Service of a D-Bus session on Linux, the login keychain on macOS, and a
/// DPAPI-protected file in the data dir on Windows.
pub struct OsKeyring {
    /// The data dir of the profile. Only Windows keeps its passphrase there — the DPAPI blob ties it to the
    /// user's account — so the other platforms do not need it.
    #[cfg(target_os = "windows")]
    data_dir: PathBuf,
}

impl OsKeyring {
    /// A keyring for the profile in `data_dir`. Windows keeps its DPAPI-protected passphrase file there; the other
    /// platforms use their system keyring and do not need the path.
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        #[cfg(not(target_os = "windows"))]
        let _ = data_dir;
        Self {
            #[cfg(target_os = "windows")]
            data_dir: data_dir.into(),
        }
    }
}

#[cfg(target_os = "linux")]
mod os {
    use super::{Keyring, KeyringError, OsKeyring};
    use secret_service::{blocking::SecretService, EncryptionType};
    use std::collections::HashMap;

    fn attributes<'a>(service: &'a str, account: &'a str) -> HashMap<&'static str, &'a str> {
        HashMap::from([("service", service), ("username", account)])
    }

    fn unavailable(e: impl std::fmt::Display) -> KeyringError {
        KeyringError::Unavailable(e.to_string())
    }

    fn connect() -> Result<SecretService<'static>, KeyringError> {
        SecretService::connect(EncryptionType::Dh).map_err(unavailable)
    }

    impl Keyring for OsKeyring {
        fn read(&self, service: &str, account: &str) -> Result<Option<String>, KeyringError> {
            let ss = connect()?;
            let found = ss.search_items(attributes(service, account)).map_err(unavailable)?;
            let Some(item) = found.unlocked.first().or(found.locked.first()) else { return Ok(None) };
            if item.is_locked().map_err(unavailable)? {
                item.unlock().map_err(unavailable)?;
            }
            Ok(Some(String::from_utf8(item.get_secret().map_err(unavailable)?).map_err(unavailable)?))
        }

        fn write(&self, service: &str, account: &str, secret: &str) -> Result<(), KeyringError> {
            let ss = connect()?;
            let collection = ss.get_default_collection().map_err(unavailable)?;
            collection
                .create_item("Beeper Desktop API passphrase", attributes(service, account), secret.as_bytes(), true, "text/plain")
                .map_err(unavailable)?;
            Ok(())
        }

        fn delete(&self, service: &str, account: &str) -> Result<(), KeyringError> {
            let ss = connect()?;
            let found = ss.search_items(attributes(service, account)).map_err(unavailable)?;
            let Some(item) = found.unlocked.first().or(found.locked.first()) else { return Err(KeyringError::NoEntry) };
            item.delete().map_err(unavailable)?;
            Ok(())
        }
    }
}

#[cfg(target_os = "macos")]
mod os {
    use super::{Keyring, KeyringError, OsKeyring};
    use security_framework::{base, passwords};

    /// The `errSecItemNotFound` OSStatus of the Security framework.
    const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;

    fn unavailable(e: base::Error) -> KeyringError {
        KeyringError::Unavailable(e.to_string())
    }

    impl Keyring for OsKeyring {
        fn read(&self, service: &str, account: &str) -> Result<Option<String>, KeyringError> {
            let options = passwords::PasswordOptions::new_generic_password(service, account);
            match passwords::generic_password(options) {
                Ok(bytes) => Ok(Some(String::from_utf8(bytes).map_err(|e| KeyringError::Unavailable(e.to_string()))?)),
                Err(e) if e.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(None),
                Err(e) => Err(unavailable(e)),
            }
        }

        fn write(&self, service: &str, account: &str, secret: &str) -> Result<(), KeyringError> {
            passwords::set_generic_password(service, account, secret.as_bytes()).map_err(unavailable)
        }

        fn delete(&self, service: &str, account: &str) -> Result<(), KeyringError> {
            match passwords::delete_generic_password(service, account) {
                Ok(()) => Ok(()),
                Err(e) if e.code() == ERR_SEC_ITEM_NOT_FOUND => Err(KeyringError::NoEntry),
                Err(e) => Err(unavailable(e)),
            }
        }
    }
}

#[cfg(target_os = "windows")]
mod os {
    use super::{Keyring, KeyringError, OsKeyring};
    use base64::Engine as _;
    use std::path::PathBuf;
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};

    /// One stored entry: the DPAPI blob of its secret, in base64, inside a JSON array in the file.
    #[derive(serde::Serialize, serde::Deserialize)]
    struct Entry {
        service: String,
        account: String,
        blob: String,
    }

    /// Protect `data` with the user's DPAPI key. The blob only this user on this machine can open.
    fn protect(data: &[u8]) -> Result<Vec<u8>, KeyringError> {
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: the input points at the borrowed data for the call; DPAPI allocates the output, which is copied
        // and freed here.
        unsafe { CryptProtectData(&input, windows::core::PCWSTR::null(), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output) }
            .map_err(|e| KeyringError::Unavailable(e.to_string()))?;
        Ok(take(output))
    }

    /// Recover data protected by [`protect`].
    fn unprotect(blob: &[u8]) -> Result<Vec<u8>, KeyringError> {
        let input = CRYPT_INTEGER_BLOB { cbData: blob.len() as u32, pbData: blob.as_ptr() as *mut u8 };
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: as in [`protect`].
        unsafe { CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output) }
            .map_err(|e| KeyringError::Unavailable(e.to_string()))?;
        Ok(take(output))
    }

    /// Copy a DPAPI output blob and free it.
    fn take(output: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        if output.pbData.is_null() {
            return Vec::new();
        }
        // SAFETY: on success DPAPI sets the output to a LocalAlloc'd buffer of `cbData` bytes; it is copied once
        // and freed exactly once.
        unsafe {
            let data = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
            LocalFree(Some(HLOCAL(output.pbData.cast())));
            data
        }
    }

    impl OsKeyring {
        fn file(&self) -> PathBuf {
            self.data_dir.join("keyring.json")
        }

        fn load(&self) -> Result<Vec<Entry>, KeyringError> {
            match std::fs::read(self.file()) {
                Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| KeyringError::Unavailable(e.to_string())),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
                Err(e) => Err(KeyringError::Unavailable(e.to_string())),
            }
        }

        fn save(&self, entries: &[Entry]) -> Result<(), KeyringError> {
            let bytes = serde_json::to_vec(entries).map_err(|e| KeyringError::Unavailable(e.to_string()))?;
            std::fs::write(self.file(), bytes).map_err(|e| KeyringError::Unavailable(e.to_string()))
        }
    }

    impl Keyring for OsKeyring {
        fn read(&self, service: &str, account: &str) -> Result<Option<String>, KeyringError> {
            let entries = self.load()?;
            let entry = entries.iter().find(|e| e.service == service && e.account == account).ok_or(KeyringError::NoEntry)?;
            let blob =
                base64::engine::general_purpose::STANDARD.decode(&entry.blob).map_err(|e| KeyringError::Unavailable(e.to_string()))?;
            let text = String::from_utf8(unprotect(&blob)?).map_err(|e| KeyringError::Unavailable(e.to_string()))?;
            Ok(Some(text))
        }

        fn write(&self, service: &str, account: &str, secret: &str) -> Result<(), KeyringError> {
            let mut entries = self.load()?;
            let blob = base64::engine::general_purpose::STANDARD.encode(protect(secret.as_bytes())?);
            match entries.iter_mut().find(|e| e.service == service && e.account == account) {
                Some(entry) => entry.blob = blob,
                None => entries.push(Entry { service: service.into(), account: account.into(), blob }),
            }
            self.save(&entries)
        }

        fn delete(&self, service: &str, account: &str) -> Result<(), KeyringError> {
            let mut entries = self.load()?;
            let before = entries.len();
            entries.retain(|e| !(e.service == service && e.account == account));
            if entries.len() == before {
                return Err(KeyringError::NoEntry);
            }
            self.save(&entries)
        }
    }
}

/// A random 256-bit passphrase, in hex.
pub fn random_passphrase() -> String {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut bytes = [0u8; 32];
    SystemRandom::new().fill(&mut bytes).expect("the system random source is available");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// An in-memory double of the OS keyring for the tests.
#[derive(Default)]
pub struct MemoryKeyring {
    entries: Mutex<HashMap<(String, String), String>>,
}

impl Keyring for MemoryKeyring {
    fn read(&self, service: &str, account: &str) -> Result<Option<String>, KeyringError> {
        Ok(self.entries.lock().unwrap().get(&(service.to_string(), account.to_string())).cloned())
    }

    fn write(&self, service: &str, account: &str, secret: &str) -> Result<(), KeyringError> {
        self.entries.lock().unwrap().insert((service.to_string(), account.to_string()), secret.to_string());
        Ok(())
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), KeyringError> {
        self.entries.lock().unwrap().remove(&(service.to_string(), account.to_string()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_memory_keyring_round_trips_and_deletes() {
        let k = MemoryKeyring::default();
        assert_eq!(k.read("s", "a").unwrap(), None, "an absent entry reads as none");
        k.write("s", "a", "secret").unwrap();
        assert_eq!(k.read("s", "a").unwrap(), Some("secret".to_string()));
        k.write("s", "a", "other").unwrap();
        assert_eq!(k.read("s", "a").unwrap(), Some("other".to_string()), "a write replaces the entry");
        k.delete("s", "a").unwrap();
        assert_eq!(k.read("s", "a").unwrap(), None);
        k.delete("s", "a").unwrap();
    }

    #[test]
    fn entries_of_other_services_and_accounts_are_separate() {
        let k = MemoryKeyring::default();
        k.write("s", "a", "one").unwrap();
        k.write("s", "b", "two").unwrap();
        k.write("t", "a", "three").unwrap();
        assert_eq!(k.read("s", "a").unwrap(), Some("one".to_string()));
        assert_eq!(k.read("s", "b").unwrap(), Some("two".to_string()));
        assert_eq!(k.read("t", "a").unwrap(), Some("three".to_string()));
        assert_eq!(k.read("t", "b").unwrap(), None);
    }

    #[test]
    fn the_random_passphrase_is_hex_and_not_repeated() {
        let a = random_passphrase();
        let b = random_passphrase();
        assert_eq!(a.len(), 64, "32 bytes in hex");
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()), "the passphrase is hex");
        assert_ne!(a, b, "every passphrase is fresh");
    }
}

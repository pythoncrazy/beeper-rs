//! Permissions for the isolated data folder. The same helpers are used when a folder is created and when an
//! existing profile is opened, so a file cannot keep a broader mode from an earlier run.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

/// Private directory and file modes. Windows uses the ACL of the user's profile; its explicit DACL hardening
/// arrives with the secret store in PR-2.
#[cfg(unix)]
pub const DIR_MODE: u32 = 0o700;
#[cfg(unix)]
pub const FILE_MODE: u32 = 0o600;

pub fn create_dir(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)?;
    protect_dir(path)
}

pub fn protect_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    fs::set_permissions(path, fs::Permissions::from_mode(DIR_MODE))?;
    let _ = path;
    Ok(())
}

pub fn protect_file(path: &Path) -> io::Result<()> {
    if path.is_file() {
        #[cfg(unix)]
        fs::set_permissions(path, fs::Permissions::from_mode(FILE_MODE))?;
    }
    Ok(())
}

pub fn protect_files_in_dir(path: &Path) -> io::Result<()> {
    let entries = fs::read_dir(path)?;
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_file() {
            protect_file(&path)?;
        }
    }
    Ok(())
}

pub fn write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.create(true).write(true).truncate(true);
    #[cfg(unix)]
    options.mode(FILE_MODE);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.flush()?;
    drop(file);
    protect_file(path)
}

/// Makes SQLite sidecars private as well as the database. Missing sidecars are normal for a closed database.
pub fn protect_sqlite_files(db: &Path) -> io::Result<()> {
    protect_file(db)?;
    for suffix in ["-wal", "-shm"] {
        protect_file(&db.with_extension(format!("db{suffix}")))?;
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn private_files_and_directories_have_strict_modes() {
        let dir = crate::testing::temp_dir("security-modes");
        let nested = dir.join("nested");
        create_dir(&nested).unwrap();
        let file = nested.join("secret");
        write_file(&file, b"token").unwrap();
        protect_files_in_dir(&nested).unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&nested), DIR_MODE);
        assert_eq!(mode(&file), FILE_MODE);
    }

    #[test]
    fn existing_files_are_restricted_on_open() {
        let dir = crate::testing::temp_dir("security-existing");
        let file = dir.join("beeper-rs.db");
        fs::write(&file, b"old").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        protect_sqlite_files(&file).unwrap();
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, FILE_MODE);
    }
}

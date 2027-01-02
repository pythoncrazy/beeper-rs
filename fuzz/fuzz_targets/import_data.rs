//! Fuzz the Beeper Desktop data import: the fuzz bytes become the `index.db` of a throwaway import directory.
//!
//! The import copies the snapshot files it finds and then reads the SQLite database, so the fuzzer exercises both
//! the file handling and the row readers (the JSON parsing of the key/value rows and the leveldb scan).

#![no_main]
use libfuzzer_sys::fuzz_target;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fuzz_target!(|data: &[u8]| {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("beeper-rs-fuzz-import-{}-{n}", std::process::id()));
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    if std::fs::write(dir.join("index.db"), data).is_ok() {
        let _ = beeper_core::import::read_beeper_data(&dir);
    }
    let _ = std::fs::remove_dir_all(&dir);
});

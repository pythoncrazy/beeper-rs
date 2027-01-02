//! `BEEPER_CORE_SOURCE`: a hash of the sources of this crate and of the versions of its dependencies. What a run keeps
//! of the rooms for the next start (see `matrix::start_pass`) holds only for the build that made it.
use std::path::{Path, PathBuf};

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).expect("read the source folder") {
        let path = e.expect("a source entry").path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn main() {
    let lock = Path::new("../../Cargo.lock");
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed={}", lock.display());
    // The release tag this build comes from, which the updater compares against: the release workflow sets
    // BEEPER_RS_RELEASE_TAG from GITHUB_REF_NAME, and a local build falls back to the newest tag of the checkout.
    println!("cargo:rerun-if-env-changed=BEEPER_RS_RELEASE_TAG");
    let tag = std::env::var("BEEPER_RS_RELEASE_TAG")
        .ok()
        .filter(|t| !t.trim().is_empty())
        .or_else(|| {
            std::process::Command::new("git")
                .args(["describe", "--tags", "--abbrev=0"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .filter(|t| !t.is_empty())
        })
        .unwrap_or_default();
    println!("cargo:rustc-env=BEEPER_RS_TAG={tag}");
    let mut paths = vec![PathBuf::from("Cargo.toml")];
    files(Path::new("src"), &mut paths);
    paths.extend(lock.exists().then(|| lock.to_path_buf()));
    paths.sort();
    // FNV-1a over the path and the bytes of each file.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for p in &paths {
        let bytes = std::fs::read(p).expect("read a source file");
        for b in p.to_string_lossy().bytes().chain(bytes) {
            hash = (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    println!("cargo:rustc-env=BEEPER_CORE_SOURCE={hash:016x}");
}

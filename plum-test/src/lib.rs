//! Plum's test harness library: loading carts, running, hashing and dumping the picture, for the
//! headless runner, the `plum-test` CLI and the integration tests.

use std::path::{Path, PathBuf};

/// A directory from env var `var`, relative paths taken from the workspace root. `None` when
/// unset (tests skip), unless `PLUM_TESTS_REQUIRED=1`, which makes a missing test directory a
/// failure (CI sets it). `PLUM_ROMS` (commercial carts) is never required.
fn env_dir(var: &str, required: bool) -> Option<PathBuf> {
    match std::env::var_os(var) {
        Some(d) => {
            let p = PathBuf::from(d);
            Some(if p.is_relative() { Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(p) } else { p })
        }
        None => {
            if required && std::env::var("PLUM_TESTS_REQUIRED").as_deref() == Ok("1") {
                panic!("{var} is unset and PLUM_TESTS_REQUIRED=1");
            }
            None
        }
    }
}

/// The test directory (`PLUM_TESTS_DIR`, filled by `scripts/fetch-tests.ps1`).
pub fn tests_dir() -> Option<PathBuf> {
    env_dir("PLUM_TESTS_DIR", true)
}

/// The commercial cart directory (`PLUM_ROMS`). Read only: never write files beside the carts.
pub fn roms_dir() -> Option<PathBuf> {
    env_dir("PLUM_ROMS", false)
}

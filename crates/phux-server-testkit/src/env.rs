//! Process environment changes for integration tests.
//!
//! Nextest gives each test its own process, but plain `cargo test` runs a
//! binary's tests as threads of one process that share one environment.
//! Every integration test that changes it goes through [`EnvGuard`], which
//! holds one process-wide lock until the old values are back.

use std::ffi::{OsStr, OsString};
use std::sync::{Mutex, MutexGuard, PoisonError};

static LOCK: Mutex<()> = Mutex::new(());

/// Variables set for one test, restored when it drops.
#[must_use = "the variables are restored and the lock released on drop"]
pub struct EnvGuard {
    saved: Vec<(&'static str, Option<OsString>)>,
    _lock: MutexGuard<'static, ()>,
}

impl EnvGuard {
    /// Take the lock without changing anything, so the test runs alone
    /// among the tests that change the environment or hold this lock.
    pub fn lock() -> Self {
        Self {
            saved: Vec::new(),
            _lock: LOCK.lock().unwrap_or_else(PoisonError::into_inner),
        }
    }

    /// Also set `key` to `value` until this guard drops.
    pub fn set(mut self, key: &'static str, value: impl AsRef<OsStr>) -> Self {
        self.saved.push((key, std::env::var_os(key)));
        // SAFETY: this guard holds `LOCK`, so no other test changes the
        // environment now. std serializes its own environment access, and the
        // server reads these variables only through `std::env`.
        unsafe { std::env::set_var(key, value) };
        self
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, prev) in self.saved.drain(..).rev() {
            // SAFETY: as in `set`; the lock is released only after this loop.
            unsafe {
                match prev {
                    Some(value) => std::env::set_var(key, value),
                    None => std::env::remove_var(key),
                }
            }
        }
    }
}

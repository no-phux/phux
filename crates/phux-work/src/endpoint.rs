//! Where the keeper of a store is reached.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rustix::event::Timespec;

/// File name under `work/`.
pub const DB_FILE: &str = "work-v1.sqlite";

/// `<state_dir>/work/work-v1.sqlite`.
#[must_use]
pub fn store_path(state_dir: &Path) -> PathBuf {
    state_dir.join("work").join(DB_FILE)
}

/// Where a host's store and its keeper's socket live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    /// The SQLite file.
    pub store: PathBuf,
    /// The keeper's Unix socket.
    pub socket: PathBuf,
}

impl Endpoint {
    /// The store under `state_dir` and a socket under `runtime_dir` named
    /// for that store, so two state directories never share a keeper.
    #[must_use]
    pub fn new(state_dir: &Path, runtime_dir: &Path) -> Self {
        let store = store_path(state_dir);
        let socket = runtime_dir.join(format!(
            "work-{:016x}.sock",
            fnv1a(store.as_os_str().as_encoded_bytes())
        ));
        Self { store, socket }
    }
}

/// The names of the machines that joined this host as their hub and may still
/// use its store, or why they could not be read. Asked for each message to
/// another machine.
pub type Joined<'a> = &'a dyn Fn() -> Result<Vec<String>, String>;

pub(crate) fn timespec(duration: Duration) -> Timespec {
    Timespec {
        tv_sec: i64::try_from(duration.as_secs()).unwrap_or(i64::MAX),
        tv_nsec: i64::from(duration.subsec_nanos()),
    }
}

/// FNV-1a, 64-bit. Stable across builds, unlike the std hasher, so every
/// build names the same socket for the same store.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

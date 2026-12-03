//! Test counters for open stores and full-file reads.

use std::path::Path;

pub(super) fn full_reads() -> u64 {
    FULL_READS.load(std::sync::atomic::Ordering::Relaxed)
}

pub(super) fn note_full_read() {
    FULL_READS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

static FULL_READS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(super) fn live_for(database: &Path) -> usize {
    live_counts()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&database.to_string_lossy().into_owned())
        .copied()
        .unwrap_or(0)
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "the live count is updated while the map lock is held"
)]
pub(super) fn note_live(database: &Path, delta: isize) {
    let key = database.to_string_lossy().into_owned();
    let mut counts = live_counts()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let count = counts.entry(key).or_insert(0);
    if delta.is_negative() {
        *count = count.saturating_sub(delta.unsigned_abs());
    } else {
        *count += usize::try_from(delta).unwrap_or(0);
    }
}

fn live_counts() -> &'static std::sync::Mutex<std::collections::HashMap<String, usize>> {
    static LIVE: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, usize>>> =
        std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    &LIVE
}

pub(super) static BLOCK_OPEN: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

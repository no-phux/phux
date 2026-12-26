//! Whether the end of a program is its own.
//!
//! When a person logs out, the system asks everything of theirs to end at once,
//! and some programs are gone before this server hears of it. They ended with
//! the server, and are there again with the next one. So an end by such a
//! signal, which nobody asked for through phux, is told a little later: a
//! server that is ending tells no more ends.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use phux_core::ExitOutcome;
use tokio_util::sync::CancellationToken;

/// How much later. The system asks everyone within a moment.
const LATER: Duration = Duration::from_secs(1);

/// The signals of a system that wants a program to end, SIGHUP and SIGTERM.
const ASKS: [i32; 2] = [1, 15];

/// Somebody asked the program to end through phux.
#[derive(Debug, Default)]
pub(super) struct Asked(AtomicBool);

impl Asked {
    pub(super) fn now(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Wait if the system may be ending this server too, but not past `ends`.
    pub(super) async fn or_the_system(
        &self,
        outcome: Option<ExitOutcome>,
        ends: &CancellationToken,
    ) {
        if self.0.load(Ordering::Relaxed) || !outcome.is_some_and(is_by_the_system) {
            return;
        }
        drop(tokio::time::timeout(LATER, ends.cancelled()).await);
    }
}

/// By one of the signals, or as a program that took it says so.
fn is_by_the_system(outcome: ExitOutcome) -> bool {
    let by = outcome.signal.or_else(|| Some(outcome.status? - 128));
    by.is_some_and(|by| ASKS.contains(&by))
}

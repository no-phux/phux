//! Whether the end of a program is its own.
//!
//! When a person logs out, the system asks everything of theirs to end at once,
//! and some programs are gone before this server hears of it. They ended with
//! the server, and are there again with the next one. So an end by such a
//! signal, which nobody asked for through phux, is told a little later: a
//! server that is ending tells no more ends.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use phux_core::ExitOutcome;
use tokio_util::sync::CancellationToken;

use super::lock;

/// How much later. The system asks everyone within a moment.
const LATER: Duration = Duration::from_secs(1);

/// How long an end counts as asked for. A program may take no notice of who asked
/// and go on, and what ends it days later is something else.
const COUNTS_FOR: Duration = Duration::from_secs(10);

/// The signals of a system that wants a program to end, SIGHUP and SIGTERM.
const ASKS: [i32; 2] = [1, 15];

/// When somebody last asked the program to end through phux.
#[derive(Debug, Default)]
pub(super) struct Asked(Mutex<Option<Instant>>);

impl Asked {
    pub(super) fn now(&self) {
        *lock(&self.0) = Some(Instant::now());
    }

    fn just_now(&self) -> bool {
        let asked = *lock(&self.0);
        asked.is_some_and(|at| at.elapsed() < COUNTS_FOR)
    }

    /// Wait if the system may be ending this server too, but not past `ends`.
    pub(super) async fn or_the_system(
        &self,
        outcome: Option<ExitOutcome>,
        ends: &CancellationToken,
    ) {
        if self.just_now() || !outcome.is_some_and(is_by_the_system) {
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

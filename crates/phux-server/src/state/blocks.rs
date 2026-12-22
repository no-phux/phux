//! The 2.0 block model beside the 1.x records.
//!
//! Nothing reads the model. Each stored change is repeated in it and the two
//! are compared, to find where 1.x, its reader or the model is wrong before
//! anything depends on it.
//!
//! A release does this only while the `block-model` lab is on. It looks at
//! what changed, logs a difference and reads the model again. A debug build
//! always does it and looks at everything: a test fails at once, and a server
//! someone uses logs the difference and goes on without the model.

use std::io::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};

use phux_core::{Op, Org, Stamp, Transition};

use super::session_table::SessionTable;
use crate::legacy1::{Compare, Followed, Kept, Step};

/// Set by `dev/test-env-runner.sh` for every test process, and inherited by
/// the servers tests start. It names a file that collects the differences: what
/// such a server prints is seldom in the test's own output. It has no `PHUX_`
/// name because tests drop those.
const FAIL: &str = "BLOCK_MODEL_DIFFERENCES";

/// What its log lines are from.
const TARGET: &str = "phux::block_model";

/// How many resources a debug build still follows. Comparing every record
/// after every request, as core's own debug checks do too, takes longer the
/// more there are: at 5,000, tests of large stores would only measure that.
const MOST: usize = if cfg!(debug_assertions) {
    2000
} else {
    usize::MAX
};

/// After how many changes the log says that nothing has differed.
const SAY_EVERY: u64 = 1000;

/// Whether the `block-model` lab is on.
static LAB: AtomicBool = AtomicBool::new(false);

/// Apply the person's choice, at a start and at each config reload. The model
/// is read, or dropped, at the next change.
pub fn configure_block_model(config: &phux_config::Config) {
    let on = config.labs.enabled(phux_config::labs::BLOCK_MODEL);
    if LAB.swap(on, Ordering::Relaxed) != on {
        tracing::info!(on, "block model lab changed");
    }
}

/// Whether changes are followed at all.
pub(super) fn follows() -> bool {
    cfg!(debug_assertions) || LAB.load(Ordering::Relaxed)
}

/// The model beside the records.
pub(super) enum Beside {
    /// Nobody asked for it, or there are too many records to compare.
    Off,
    /// It is followed, and has been for this many changes.
    On(Box<Kept>, u64),
    /// It is not to be trusted, until the next start.
    Ended,
}

impl std::fmt::Debug for Beside {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Off => "Off",
            Self::On(..) => "On",
            Self::Ended => "Ended",
        })
    }
}

impl Beside {
    /// Read the records just installed as a model, if changes are followed.
    pub(super) fn start(org: &Org) -> Self {
        let resources = org.resources().count();
        if !follows() || resources > MOST {
            return Self::Off;
        }
        let Ok(kept) = catch_unwind(AssertUnwindSafe(|| Kept::start(org))) else {
            differs("reading the stored records failed");
            return Self::Ended;
        };
        if let Err(lost) = kept.model() {
            differs(&format!("the stored records make no model: {lost}"));
            return Self::Ended;
        }
        if !cfg!(debug_assertions) {
            tracing::info!(target: TARGET, resources, "the block model follows 1.x");
        }
        Self::On(Box::new(kept), 0)
    }
}

impl SessionTable {
    /// Repeat in the model what was just stored and mirrored. `op` is there
    /// when changes were followed as it was prepared.
    pub(super) fn follow(&mut self, op: Option<&Op>, transition: &Transition, now: Stamp) {
        if !follows() {
            self.blocks = Beside::Off;
            return;
        }
        let org = self.registry.org();
        let (kept, changes) = match &mut self.blocks {
            Beside::On(kept, changes) => (kept, changes),
            // It was turned on since. These records have this change.
            Beside::Off => {
                self.blocks = Beside::start(org);
                return;
            }
            Beside::Ended => return,
        };
        let Some(op) = op else {
            return;
        };
        let step = Step {
            op,
            transition,
            org,
            now,
        };
        let compare = if cfg!(debug_assertions) {
            Compare::All
        } else {
            Compare::Touched
        };
        let followed = catch_unwind(AssertUnwindSafe(|| kept.follow(&step, compare)));
        let (what, goes_on) = match followed {
            Ok(Followed::InStep | Followed::OutOfStep) => {
                *changes += 1;
                if !cfg!(debug_assertions) && changes.is_multiple_of(SAY_EVERY) {
                    tracing::info!(target: TARGET, changes, "the block model is in step");
                }
                return;
            }
            // In a debug build, reading again would hide what comes of it.
            Ok(Followed::ReadAgain(off)) => (off.describe(op), !cfg!(debug_assertions)),
            Ok(Followed::GaveUp(off)) => (off.describe(op), false),
            Err(_) => (
                format!("after {}: core failed", crate::legacy1::word(op)),
                false,
            ),
        };
        if !goes_on {
            self.blocks = Beside::Ended;
        }
        differs(&what);
    }
}

/// Report a difference: which request, which records by key, and which of
/// their fields. Never a name, a path or a command.
fn differs(what: &str) {
    tracing::error!(target: TARGET, "the block model differs from 1.x: {what}");
    if let Some(file) = std::env::var_os(FAIL).filter(|_| cfg!(debug_assertions)) {
        // Not a panic: a task would swallow it, and the test would only hang.
        let line = format!("the block model differs from 1.x: {what}\n");
        let file = std::fs::File::options()
            .create(true)
            .append(true)
            .open(file);
        let _ = file.and_then(|mut file| file.write_all(line.as_bytes()));
        let _ = std::io::stderr().write_all(line.as_bytes());
        std::process::abort();
    }
}

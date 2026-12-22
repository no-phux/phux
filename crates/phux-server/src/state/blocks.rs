//! The 2.0 block model beside the 1.x records, in debug builds only.
//!
//! Nothing reads the model. Each stored change is repeated in it and the two
//! are compared, to find where 1.x, its reader or the model is wrong before
//! anything depends on it. A test fails at once; a debug server someone uses
//! logs the difference and goes on without the model.

use std::io::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};

use phux_core::{Op, Org, Stamp, Transition};

use super::session_table::SessionTable;
use crate::legacy1::{Compare, Followed, Kept, Step};

/// Set by `dev/test-env-runner.sh` for every test process, and inherited by
/// the servers tests start. It names a file that collects the differences: what
/// such a server prints is seldom in the test's own output. It has no `PHUX_`
/// name because tests drop those.
const FAIL: &str = "BLOCK_MODEL_DIFFERENCES";

/// How many resources are still followed. Comparing every record after every
/// request, as core's own debug checks do too, takes longer the more there
/// are: at 5,000, tests of large stores would only measure that.
const MOST: usize = 2000;

/// The model, until it differs.
pub(super) struct Beside(Option<Kept>);

impl std::fmt::Debug for Beside {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let model = self.0.as_ref().is_some_and(|kept| kept.model().is_ok());
        write!(f, "Beside(in step: {model})")
    }
}

impl Beside {
    /// Read the records just installed as a model.
    pub(super) fn start(org: &Org) -> Self {
        if org.resources().count() > MOST {
            return Self(None);
        }
        let Ok(kept) = catch_unwind(AssertUnwindSafe(|| Kept::start(org))) else {
            differs("reading the stored records failed");
            return Self(None);
        };
        if let Err(lost) = kept.model() {
            differs(&format!("the stored records make no model: {lost}"));
            return Self(None);
        }
        Self(Some(kept))
    }
}

impl SessionTable {
    /// Repeat in the model what was just stored and mirrored.
    pub(super) fn follow(&mut self, op: &Op, transition: &Transition, now: Stamp) {
        let step = Step {
            op,
            transition,
            org: self.registry.org(),
            now,
        };
        let Some(kept) = &mut self.blocks.0 else {
            return;
        };
        let followed = catch_unwind(AssertUnwindSafe(|| kept.follow(&step, Compare::All)));
        let what = match followed {
            Ok(Followed::InStep | Followed::OutOfStep) => return,
            Ok(Followed::ReadAgain(off) | Followed::GaveUp(off)) => off.describe(op),
            Err(_) => format!("after {}: core failed", crate::legacy1::word(op)),
        };
        // Reading again would hide what comes of it. A debug server someone
        // uses goes on without the model until it is started again.
        self.blocks.0 = None;
        differs(&what);
    }
}

/// Report a difference: which request, which records by key, and which of
/// their fields. Never a name, a path or a command.
fn differs(what: &str) {
    tracing::error!(target: "phux::block_model", "the block model differs from 1.x: {what}");
    if let Some(file) = std::env::var_os(FAIL) {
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

//! The 2.0 block model beside the 1.x records.
//!
//! Nothing reads the model. Each stored change is repeated in it and the two
//! are compared, to find where 1.x, its reader or the model is wrong before
//! anything depends on it.
//!
//! A release does this only while the `block-model` lab is on. It looks at
//! what changed, logs a difference and reads the model again. A debug build
//! always does it, and looks at everything while there is little: a test fails
//! at once, and a server someone uses logs the difference and goes on without
//! the model.

use std::io::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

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

/// Whether to compare every record or only those a request touched. The first
/// takes longer the more there are, so a debug build does it always while
/// there are few, as core's own checks do, and then now and then.
fn compared(org: &Org) -> Compare {
    let records = org.resources().count();
    if cfg!(debug_assertions) && (records <= 64 || records.is_multiple_of(64)) {
        Compare::All
    } else {
        Compare::Touched
    }
}

/// After how many changes the log says that nothing has differed.
const SAY_EVERY: u64 = 1000;

/// Whether the `block-model` lab is on.
static LAB: AtomicBool = AtomicBool::new(false);

/// How often it was turned on. A model that ended before the last time is
/// started again, whatever happened in between.
static TURNED_ON: AtomicU64 = AtomicU64::new(0);

/// Apply the person's choice, at a start and at each config reload. The model
/// is read, or dropped, at the next change.
pub fn configure_block_model(config: &phux_config::Config) {
    let on = config.labs.enabled(phux_config::labs::BLOCK_MODEL);
    if LAB.swap(on, Ordering::Relaxed) != on {
        TURNED_ON.fetch_add(u64::from(on), Ordering::Relaxed);
        tracing::info!(on, "block model lab changed");
    }
}

/// Whether changes are followed at all.
pub(super) fn follows() -> bool {
    cfg!(debug_assertions) || LAB.load(Ordering::Relaxed)
}

/// The model beside the records.
pub(super) enum Beside {
    /// Nobody asked for it.
    Off,
    /// It is followed.
    On(Box<Following>),
    /// It is not to be trusted, until the next start or until it is turned on
    /// more often than this.
    Ended(u64),
}

/// A model that is followed, and how that went since it was started.
pub(super) struct Following {
    kept: Kept,
    changes: u64,
    differed: u64,
}

impl std::fmt::Debug for Beside {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Off => "Off",
            Self::On(..) => "On",
            Self::Ended(_) => "Ended",
        })
    }
}

impl Beside {
    fn ended() -> Self {
        Self::Ended(TURNED_ON.load(Ordering::Relaxed))
    }

    /// Read the records just installed as a model, if changes are followed.
    pub(super) fn start(org: &Org) -> Self {
        if !follows() {
            return Self::Off;
        }
        let Ok(kept) = catch_unwind(AssertUnwindSafe(|| Kept::start(org))) else {
            differs("reading the stored records failed");
            return Self::ended();
        };
        if let Err(lost) = kept.model() {
            differs(&format!("the stored records make no model: {lost}"));
            return Self::ended();
        }
        if !cfg!(debug_assertions) {
            let resources = org.resources().count();
            tracing::info!(target: TARGET, resources, "the block model follows 1.x");
        }
        Self::On(Box::new(Following {
            kept,
            changes: 0,
            differed: 0,
        }))
    }
}

#[cfg(test)]
impl super::ServerState {
    /// Whether nothing has differed so far.
    pub(crate) const fn block_model_is_followed(&self) -> bool {
        !matches!(self.sessions.blocks, Beside::Ended(_))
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
        let following = match &mut self.blocks {
            Beside::On(following) => following,
            Beside::Ended(turned_on) if *turned_on == TURNED_ON.load(Ordering::Relaxed) => return,
            // It was turned on since. These records have this change.
            Beside::Off | Beside::Ended(_) => {
                self.blocks = Beside::start(org);
                return;
            }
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
        let compare = compared(org);
        let followed = catch_unwind(AssertUnwindSafe(|| following.kept.follow(&step, compare)));
        let (what, goes_on) = match followed {
            Ok(Followed::InStep | Followed::OutOfStep) => {
                following.changes += 1;
                let Following {
                    changes, differed, ..
                } = **following;
                if !cfg!(debug_assertions) && changes.is_multiple_of(SAY_EVERY) {
                    tracing::info!(target: TARGET, changes, differed, "the block model is in step");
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
        following.differed += 1;
        if goes_on {
            differs(&format!("{what}; it was read again"));
        } else {
            self.blocks = Beside::ended();
            differs(&format!("{what}; it is no longer followed"));
        }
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

#[cfg(test)]
mod tests {
    use phux_core::{Actor, Attrs, Op, SessionLifetime};

    use super::{Beside, configure_block_model};
    use crate::state::ServerState;

    fn lab(on: bool) {
        let mut config = phux_config::Config::default();
        let id = phux_config::labs::BLOCK_MODEL.to_owned();
        config.labs.flags.insert(id, on);
        configure_block_model(&config);
    }

    /// Change something, and say how the model is then.
    fn change(state: &mut ServerState, name: &str) -> Result<String, String> {
        let op = Op::SessionCreate {
            name: name.to_owned(),
            lifetime: SessionLifetime::Persistent,
            attrs: Attrs::default(),
            resource: None,
        };
        let made = state.commit(op, &Actor::owner());
        made.map_err(|refused| refused.to_string())?;
        Ok(format!("{:?}", state.sessions.blocks))
    }

    #[test]
    fn off_and_on_brings_an_ended_model_back_however_quiet_it_was() -> Result<(), String> {
        let mut state = ServerState::new();
        lab(true);
        state.sessions.blocks = Beside::ended();
        assert_eq!(change(&mut state, "one")?, "Ended");
        // Said again, it was on all along.
        lab(true);
        assert_eq!(change(&mut state, "two")?, "Ended");
        lab(false);
        lab(true);
        assert_eq!(change(&mut state, "three")?, "On");
        assert_eq!(change(&mut state, "four")?, "On");
        lab(false);
        Ok(())
    }
}

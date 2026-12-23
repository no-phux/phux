//! The creator `phux.terminal`: a program in a terminal, for each block.
//!
//! It is linked into the server and knows nothing of it. What it draws with
//! is today's engine, through [`TerminalEngineFactory`], so a terminal is the
//! same one in 1.x and here.
//!
//! Its one output, [`SCREEN`], is what the program wrote, as it wrote it. A
//! picture is the bytes that draw the screen and the history above it. Its
//! input, [`TYPED`], is bytes for the program. Keys and pointers as events,
//! which the engine would encode for the program's own modes, are not here
//! yet.

mod run;
mod start;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use phux_core::block::{BlockKey, CreatorName, EndsWith, Facts, FlavorName, Opaque, RunId};
use phux_protocol::kinds::Verb;
use phux_resource::creator::{
    BlockPort, CONTRACT, Call, CallFailed, Creator, CreatorPort, Declaration, Delivery, Flavor,
    Local, Need, OutputSpec, Refused, Resume, Review, SizeUnit, Start, StartFailed, Started,
};
use phux_terminal_api::TerminalEngineFactory;

use run::Run;

/// Its name. A converted 1.x terminal has it too.
pub const CREATOR: &str = "phux.terminal";
/// The flavor that starts the person's shell.
pub const SHELL: &str = "shell";
/// The flavor that starts one command.
pub const COMMAND: &str = "command";
/// How its options are written: a 1.x launch as JSON, as conversion writes
/// them. No bytes at all is the shell, where the server runs.
pub const OPTIONS: &str = "v1.launch/1";
/// Its output.
pub const SCREEN: &str = "screen";
/// What the output is written in: what a terminal reads.
pub const VT: &str = "terminal.vt/1";
/// What it takes: bytes for the program, as a terminal would send them.
pub const TYPED: &str = "terminal.bytes/1";

/// See the [module](self).
#[derive(Debug)]
pub(super) struct Terminals {
    engine: Arc<dyn TerminalEngineFactory>,
    runs: Runs,
}

/// Every run that is not over.
type Runs = Arc<Mutex<BTreeMap<(BlockKey, RunId), Arc<Run>>>>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A name this module wrote itself.
fn named<T: std::str::FromStr>(text: &str) -> T {
    let name = text.parse();
    name.unwrap_or_else(|_| unreachable!("{text} is a good name"))
}

fn ready<T: 'static>(value: T) -> Local<T> {
    Box::pin(std::future::ready(value))
}

fn no_such_method(call: &Call) -> CallFailed {
    let why = format!("no method {}", call.method);
    CallFailed::Refused { why }
}

impl Terminals {
    pub(super) fn new(engine: Arc<dyn TerminalEngineFactory>) -> Self {
        Self {
            engine,
            runs: Runs::default(),
        }
    }

    #[allow(clippy::unused_self, reason = "it is this one's name")]
    pub(super) fn name(&self) -> CreatorName {
        named(CREATOR)
    }

    /// End every program, because the server does. Waits until they are gone,
    /// at most so long.
    pub(super) async fn shut(&self, within: Duration) {
        let runs: Vec<_> = lock(&self.runs).values().cloned().collect();
        for run in &runs {
            run.let_go();
        }
        let gone = async {
            while !runs.iter().all(|run| run.is_over()) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        if tokio::time::timeout(within, gone).await.is_err() {
            tracing::warn!("some programs were still running when the server ended");
        }
    }

    fn flavor(name: &str, title: &str) -> Flavor {
        Flavor {
            name: named(name),
            other_names: Vec::new(),
            title: title.to_owned(),
            opens: true,
            open_need: Need::of(&[Verb::Create]),
            options_schema: None,
            options_format: named(OPTIONS),
            outputs: vec![OutputSpec {
                name: named(SCREEN),
                delivery: Delivery::Stream,
                formats: vec![named(VT)],
                watch: Need::of(&[Verb::Observe]),
            }],
            input: vec![named(TYPED)],
            methods: Vec::new(),
            events: Vec::new(),
            size: SizeUnit::Cells,
            // The same that conversion gives a 1.x terminal.
            facts: Facts {
                placeable: true,
                needs_binding: false,
                can_be_bound_to: true,
                can_run_again: true,
                controllable: true,
                ends_with: EndsWith::Server,
                holds_server: true,
                converses: false,
            },
        }
    }
}

impl Creator for Terminals {
    fn declare(&self) -> Declaration {
        Declaration {
            name: self.name(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            contract: CONTRACT,
            requires: BTreeSet::new(),
            takes_flavors: true,
            flavors: vec![
                Self::flavor(SHELL, "Terminal"),
                Self::flavor(COMMAND, "Command"),
            ],
            methods: Vec::new(),
        }
    }

    /// Everything it has was started by core.
    fn registered(&self, core: CreatorPort) {
        core.list_done();
    }

    fn start(&self, start: Start, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        let key = (start.block.block, start.run);
        let had = lock(&self.runs).get(&key).map(Run::started);
        ready(had.map_or_else(|| self.begin(key, &start, core), Ok))
    }

    fn review(&self, flavor: &FlavorName, saved: &Opaque) -> Result<Review, Refused> {
        start::review(flavor, saved)
    }

    /// No live upgrade carries a terminal yet.
    fn resume(&self, _: Resume, _: BlockPort) -> Local<Result<Started, StartFailed>> {
        ready(Err(StartFailed {
            stage: "resume".to_owned(),
            errno: None,
            why: "a terminal can't be taken over yet".to_owned(),
        }))
    }

    fn call(&self, call: Call) -> Local<Result<Opaque, CallFailed>> {
        ready(Err(no_such_method(&call)))
    }
}

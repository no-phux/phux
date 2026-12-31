//! The creator `phux.terminal`: a program in a terminal, for each block.
//!
//! It is linked into the server and knows nothing of it. What it draws with
//! is today's engine, through [`TerminalEngineFactory`], so a terminal is the
//! same one in 1.x and here.
//!
//! Its one output, [`SCREEN`], is what the program wrote, as it wrote it. A
//! picture is the bytes that draw the screen and the history above it. Its
//! input is bytes for the program ([`TYPED`]), or keys, pastes and the pointer
//! as events ([`EVENT`], or several at once as [`EVENTS`]), which the engine
//! encodes for the modes the program is in, or the colors of a viewer
//! ([`COLORS`]). All go in as they came, one after the other.

mod again;
mod asks;
mod branch;
mod carry;
mod clipboard;
mod copies;
mod doubt;
mod found;
mod kept;
mod last;
mod left;
mod own;
mod picture;
mod ports;
mod question;
mod reader;
mod report;
mod run;
mod says;
mod screen;
mod signals;
mod start;
mod text;
mod typing;
mod wants;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use phux_core::block::{BlockKey, CreatorName, EndsWith, Facts, FlavorName, Opaque, RunId};
use phux_protocol::caps::TerminalDefaultColors;
use phux_protocol::kinds::Verb;
use phux_resource::creator::{
    BlockPort, CONTRACT, Call, CallFailed, Creator, CreatorPort, Declaration, Delivery, EventSpec,
    Flavor, Local, Need, OutputSpec, Refused, Resume, Review, SizeUnit, Start, StartFailed,
    Started,
};
use phux_terminal_api::TerminalEngineFactory;

use super::host::Host;
use super::settings::Current;
pub(super) use carry::{How, can_go_on, child_of};
pub(super) use copies::Copies;
use kept::Kept;
use run::Run;
pub(super) use start::{as_made, has_run};

pub use phux_protocol::v2::terminal::{
    BELL, COLORS, COMMAND, COMMAND_FINISHED, COMMAND_STARTED, CREATOR, EVENT, EVENTS, FROZEN,
    NOTIFY, NOTIFY_BODY, OPTIONS, SCREEN, SHELL, TYPED, VT,
};

/// See the [module](self).
#[derive(Debug)]
pub(super) struct Terminals {
    engine: Arc<dyn TerminalEngineFactory>,
    settings: Current,
    /// Whether shells are started as login shells.
    login: bool,
    /// Where `phux` finds this server from inside.
    socket: PathBuf,
    /// The last lines that outlast the server, if the person wants that.
    kept: Option<Arc<Kept>>,
    runs: Runs,
    turns: carry::Turns,
    /// The file of the upgrade that made this process, which each [`Resume`]
    /// holds.
    before: Weak<File>,
    colors: LastColors,
}

/// The colors that any viewer said last. A program that just starts gets
/// them, for it may ask before its own first viewer is there.
type LastColors = Arc<Mutex<Option<TerminalDefaultColors>>>;

/// Every run that is not over.
type Runs = Arc<Mutex<BTreeMap<(BlockKey, RunId), Arc<Run>>>>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A name this server wrote itself.
pub(super) fn named<T: std::str::FromStr>(text: &str) -> T {
    let name = text.parse();
    name.unwrap_or_else(|_| unreachable!("{text} is a good name"))
}

fn ready<T: 'static>(value: T) -> Local<T> {
    Box::pin(std::future::ready(value))
}

/// What a program says there is told to whoever may look at it.
fn event(name: &str) -> EventSpec {
    EventSpec {
        name: named(name),
        need: Need::of(&[Verb::Observe]),
        schema: None,
    }
}

fn no_such_method(call: &Call) -> CallFailed {
    let why = format!("no method {}", call.method);
    CallFailed::Refused { why }
}

impl Terminals {
    pub(super) fn new(
        engine: Arc<dyn TerminalEngineFactory>,
        settings: Current,
        login: bool,
        socket: PathBuf,
        dir: &Path,
        before: Option<&Arc<File>>,
    ) -> Arc<Self> {
        let kept = Kept::open(dir, &settings.now().restore);
        Arc::new(Self {
            engine,
            settings,
            login,
            socket,
            kept,
            runs: Runs::default(),
            turns: carry::Turns::default(),
            before: before.map_or_default(Arc::downgrade),
            colors: LastColors::default(),
        })
    }

    pub(super) fn name() -> CreatorName {
        named(CREATOR)
    }

    /// Know from here on whose last lines may be kept.
    pub(super) fn keep_lines(&self, host: &Host) {
        if let Some(kept) = &self.kept {
            kept.clone().follow(host.clone());
        }
    }

    /// The process group that has the terminal of a block now, or `None` when
    /// nobody can say.
    pub(super) async fn leader(&self, block: BlockKey) -> Option<i32> {
        self.newest(block)?.leader().await
    }

    fn newest(&self, block: BlockKey) -> Option<Arc<Run>> {
        let runs = lock(&self.runs);
        let newest = runs.range((block, RunId(0))..=(block, RunId(u64::MAX)));
        let newest = newest.last().map(|(_, run)| run.clone());
        drop(runs);
        newest
    }

    /// End every program, because the server does. Waits until they are gone,
    /// at most so long.
    pub(super) async fn shut(&self, host: &Host, within: Duration) {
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
        if let Some(kept) = &self.kept {
            kept.finish(host).await;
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
            input: [TYPED, EVENT, EVENTS, COLORS].map(named).into(),
            input_need: Need::of(&[Verb::Input]),
            methods: [
                signals::methods(),
                asks::methods(),
                vec![
                    clipboard::method(),
                    ports::method(),
                    report::method(),
                    screen::method(),
                    text::method(),
                ],
            ]
            .concat(),
            events: [BELL, NOTIFY, COMMAND_STARTED, COMMAND_FINISHED]
                .map(event)
                .into(),
            size: SizeUnit::Cells,
            uses_ssh_keys: true,
            knows_reader: true,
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

/// What terminals say of themselves.
pub(super) fn declaration() -> Declaration {
    Declaration {
        name: Terminals::name(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
        contract: CONTRACT,
        requires: BTreeSet::new(),
        takes_flavors: true,
        flavors: vec![
            Terminals::flavor(SHELL, "Terminal"),
            Terminals::flavor(COMMAND, "Command"),
        ],
        methods: Vec::new(),
    }
}

impl Creator for Terminals {
    fn declare(&self) -> Declaration {
        declaration()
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

    fn review(
        &self,
        flavor: &FlavorName,
        options: &Opaque,
        kept: Option<&Opaque>,
    ) -> Result<Review, Refused> {
        self.look(flavor, options, kept)
    }

    fn resume(&self, resume: Resume, core: BlockPort) -> Local<Result<Started, StartFailed>> {
        let key = (resume.start.block.block, resume.start.run);
        ready(self.go_on(key, resume, core))
    }

    fn call(&self, call: Call) -> Local<Result<Opaque, CallFailed>> {
        ready(Err(no_such_method(&call)))
    }
}

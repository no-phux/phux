//! The 2.0 server, as thin as it can be and still be real: one process with
//! one store, one socket and one creator, the terminal.
//!
//! It has a directory of its own and
//! refuses every one where a 1.x phux keeps its state.
//!
//! # How the parts join, and who owns what
//!
//! - The [`Registry`] owns the records while the server runs, and the store
//!   through [`Keep`]. Nothing else changes either. A request goes in through
//!   [`Registry::apply_for`], and what a creator says through
//!   [`Registry::listen`].
//! - The registry says what became of it through [`Around`]. That side only
//!   queues, in the order it happened: records, live state and output are one
//!   line, so no client gets output of a run before it can know of the run.
//! - After every step the server empties that queue (`tell`). It keeps a copy
//!   of the records as they were told, [`Live`] beside them, and turns each
//!   commit into what each client is told with [`edge2`]. A client hears of
//!   nothing by another way.
//! - A connection owns its socket and nothing else. It reads a message, hands
//!   it to the server in one step, and writes what the server queued for it.
//! - A view belongs to the client that opened it. It starts from a picture
//!   its creator draws, and goes on with what the run puts out. One that falls
//!   behind gets a new picture and slows nobody.
//! - The terminal creator owns the PTYs and the engines behind them, today's
//!   [`TerminalEngineFactory`]. It knows of blocks only what the creator
//!   contract tells it, as any other creator does.
//!
//! All of it is on one thread. A step never waits: whatever does is a task
//! that comes back with a step of its own.
//!
//! # A restart
//!
//! The records are in the store and the programs are not. Before a creator
//! registers, `before` settles every run an earlier server process left
//! ([`Model::after_restart`]): a run whose program is gone ended unobserved,
//! and its block stays, to be run again. One whose program is still there is
//! lost, and is never called ended.
//!
//! # Who may connect
//!
//! The user who runs the server, on the kernel's word about the other end of
//! the socket: the owner, who sees everything. And whom they paired, where
//! [`Listen`] opens a listener. Those have a [`Viewer`] of their own that
//! everything told goes through, and what they may do is asked each time.
//!
//! [`Around`]: crate::creators::Around
//! [`Keep`]: crate::creators::Keep
//! [`Live`]: crate::edge2::Live
//! [`Model::after_restart`]: phux_core::block::Model::after_restart
//! [`Registry`]: crate::creators::Registry
//! [`Registry::apply_for`]: crate::creators::Registry::apply_for
//! [`Registry::listen`]: crate::creators::Registry::listen
//! [`Viewer`]: crate::edge2::Viewer
//! [`edge2`]: crate::edge2

mod absent;
mod again;
mod agents;
mod answers;
mod approvals;
mod asker;
mod asks;
mod audited;
mod awake;
mod before;
mod calls;
mod came;
mod changes;
mod client;
mod clipboard;
mod closing;
mod computers;
mod copies;
mod data;
mod declared;
mod door;
mod first;
#[cfg(test)]
mod fixture;
mod forwards;
pub(crate) mod handover;
mod hooks;
mod host;
mod interpreter;
mod keep;
mod keys;
mod lease;
mod linked;
mod links;
mod listeners;
mod machine;
mod makers;
#[cfg(any(test, feature = "testing"))]
pub mod measured;
mod old;
mod one_attach;
mod others;
mod place;
mod plugins;
mod put;
mod rest;
mod rights;
mod same;
mod search;
mod send;
mod settings;
mod shown;
mod sizes;
mod socket;
mod start;
mod tell;
mod terminal;
mod typing;
mod views;
mod watch;
mod way;
mod withdraw;
mod within;

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use phux_config::loader;
use phux_core::InstanceId;
use phux_core::block::CreatorName;
use phux_core::{FreshKeys as _, Stamp};
use phux_resource::creator::Creator;
use phux_terminal_api::TerminalEngineFactory;
use thiserror::Error;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::audit::{AuditReads, Recording, run_summary_flush_task};
use crate::creators::{Linked as Connected, Registry};
use crate::hub::SatelliteSource;
use crate::keep_awake;
use crate::org_store::v2::{self, Store};
use crate::plugin_startup::{PluginStartupConfig, config_from};
use crate::runtime::ServerEnv;
use crate::ssh_agent::{self, Brokers as _};
use crate::state::{OsKeys, now_stamp};
use crate::telemetry::run_log_rotation_task;
use crate::uplink::UplinkSource;
use agents::Agents;
use handover::{Before, Door, Upgrade};
use host::Host;
use keep::Stored;
use links::Links;
use listeners::{Guests, Outside};
use place::Address;
use plugins::Beside;
use rest::Rest;
use settings::Current;
use socket::Entry;
use terminal::Terminals;

pub use answers::JUDGES_WITHIN;
pub use came::{Came, is_begun, newer, restore_old, session_names};
pub use copies::{begin_anew, copies, restore};
pub use handover::Again;
pub use interpreter::{Interpreter, Speaks};
pub use listeners::Listen;
pub use makers::Programs;
pub use old::Old;
pub use place::{SOCKET, dir_of, dir_seen};
pub use settings::Settings;
pub use start::Start;
pub use terminal::{
    BELL, COMMAND, CREATOR, EVENT, NOTIFY, NOTIFY_BODY, OPTIONS, SCREEN, SHELL, TYPED, VT,
};

/// What a 2.0 server is started with.
#[derive(Debug)]
pub struct Config {
    /// Its own directory, for the store and the socket. Made when it is not
    /// there.
    pub dir: PathBuf,
    /// What the host is called.
    pub name: String,
    /// What draws terminals.
    pub engine: Arc<dyn TerminalEngineFactory>,
    /// What the person's config says.
    pub settings: Settings,
    /// More creators that are built into it, beside those of terminals and of
    /// agents' sessions.
    pub creators: Vec<Arc<dyn Creator>>,
    /// Those that this program is when it is started for them.
    pub programs: Programs,
    /// What speaks another protocol for it.
    pub interpreter: Option<Interpreter>,
    /// How long a creator gets to judge an answer before its sender hears
    /// that nobody knows.
    pub judges_within: Duration,
    /// Reads which computers are linked, each time one is asked for.
    pub linked: SatelliteSource,
    /// Reads which computers this one connects to for them to reach it.
    pub uplinks: Option<UplinkSource>,
    /// The program that reaches those behind ssh.
    pub ssh: OsString,
    /// What runs beside it: scripts of plugins, and commands on an event.
    pub plugins: Option<PluginStartupConfig>,
    /// Where others can come in.
    pub listen: Listen,
    /// Ends the server.
    pub stop: CancellationToken,
    /// How the program that takes its place is started. Without it, nothing
    /// does.
    pub again: Option<Again>,
    /// What it does that another does not.
    pub start: Start,
    /// How the audit log keeps what the owner only reads.
    pub audit_reads: AuditReads,
}

impl Config {
    /// A server in `dir` that does what the person's config says, alone.
    #[must_use]
    pub fn of(
        theirs: &phux_config::Config,
        dir: PathBuf,
        engine: Arc<dyn TerminalEngineFactory>,
    ) -> Self {
        let mut plugins = config_from(&loader::config_path(), &theirs.plugins, &dir);
        plugins.profile = phux_config::instance::state_dir();
        Self {
            dir,
            name: phux_config::instance::local_host_name(),
            engine,
            settings: Settings::of(theirs),
            creators: Vec::new(),
            programs: Programs::new(),
            interpreter: None,
            judges_within: JUDGES_WITHIN,
            linked: SatelliteSource::new(|| {
                let config = loader::load().map_err(|why| why.to_string())?;
                Ok(config.satellites)
            }),
            uplinks: None,
            ssh: ServerEnv::from_process().ssh_program(),
            plugins: Some(plugins),
            listen: Listen::default(),
            stop: CancellationToken::new(),
            again: None,
            start: Start::default(),
            audit_reads: theirs.audit.reads,
        }
    }
}

/// Why the server did not start, or stopped.
#[derive(Debug, Error)]
pub enum Error {
    /// The directory is not one it may use.
    #[error("{0}")]
    Place(String),
    /// The person's config is broken.
    #[error("the config {} can't be used: {why}", path.display())]
    Config {
        /// Where it is.
        path: PathBuf,
        /// What is wrong with it.
        why: phux_config::ConfigError,
    },
    /// The store can't be used.
    #[error(transparent)]
    Store(#[from] v2::Error),
    /// The records can't be used.
    #[error("the 2.0 records can't be used: {0}")]
    Records(String),
    /// Others can't be let in as the person's config says.
    #[error("{0}")]
    Listen(String),
    /// The system refused.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// How long programs get to end when the server does.
const LAST_WORDS: Duration = Duration::from_millis(1_500);
/// How long the ways in get to say goodbye.
const HANGS_UP_WITHIN: Duration = Duration::from_secs(5);

/// Serve until [`Config::stop`], on the current
/// [`LocalSet`](tokio::task::LocalSet).
///
/// # Errors
///
/// [`enum@Error`].
pub async fn serve(config: Config) -> Result<(), Error> {
    let (door, asks) = Door::new(config.again.as_ref());
    let host = host(&config, door)?;
    settings::at_hang_up(host.clone(), config.stop.clone())?;
    let goes_on = config.again.as_ref().is_some_and(Again::goes_on);
    let (policy, listening) = listeners::asked(config.listen, goes_on)?;
    // The store is locked, so nobody else writes in this directory.
    let audit = Recording::start_in(&config.dir, config.audit_reads);

    let settings = host.with(|server, _| server.settings.clone());
    let agents: Arc<dyn Creator> = Arc::new(Agents::new(settings.clone()));
    let others: Vec<_> = config.creators.into_iter().chain([agents]).collect();

    let mut before = Before::of(config.again.as_ref());
    let names = others.iter().map(|one| one.declare().name);
    let names: BTreeSet<_> = names.chain([Terminals::name()]).collect();
    let go_on = before.as_mut().map_or_default(|before| before.keys(&names));
    let left = before::settle(&host, &go_on).await;
    host.with(|server, _| {
        server.list_linked(linked::Linked::read(&config.dir));
        server.came = Came::read(&config.dir);
    });
    let start = config.start;
    let address = address(&config.dir, start.socket.as_deref(), before.is_some())?;
    makers::lives_at(&host, address.path(), config.programs);
    offer_agent(&host, address.path(), &config.stop);
    // Before anything runs that is to know of it.
    let interpreter = config.interpreter;
    let interpreter = interpreter.and_then(|one| one.listen(address.path()));
    let file = before.as_ref().map(Before::file);
    let own = address.path().to_owned();
    let terminals = Terminals::new(config.engine, settings, start.login, own, &config.dir, file);
    let (first, pump) = hold(&host, terminals.clone(), before.as_mut());
    let others = others.into_iter();
    let others = others.map(|creator| hold(&host, creator, before.as_mut()));
    let (mut creators, others): (Vec<_>, Vec<_>) = others.unzip();
    creators.push(first);
    host.with(|server, _| server.say_who_is_away());
    let wakes = tokio::task::spawn_local(host.clone().wake());
    tracing::info!(dir = %config.dir.display(), "the 2.0 server is up");

    let sums = tokio::task::spawn_local(run_summary_flush_task());
    keep_awake::spawn(host.clone(), &config.stop);
    tokio::task::spawn_local(absent::posts(host.clone(), config.stop.clone()));
    // What went on in this process did not end with the one before.
    let is_wanted = before.is_none() && start.again;
    // Whose lines are kept is known before anything runs.
    terminals.keep_lines(&host);
    let listener = Rc::new(match before {
        Some(before) => before.went_on(&host, &go_on).await,
        None => start::cold(&host, start.first, &address).await?,
    });
    // What a person starts from here on is theirs, even if it ends at once.
    // Clients come in meanwhile: with many blocks it takes a while.
    let begins = came::begin(host.clone(), again::over(&host), left, is_wanted);
    let stops = tokio::task::spawn_local(begins);
    // Before anyone can do what a hook waits for.
    let beside = config.plugins;
    let beside = beside.map(|run| Beside::start(&host, run, address.path().to_owned()));
    let (open, is_open) = tokio::sync::watch::channel(true);
    let entry = Entry {
        host: host.clone(),
        guests: Guests::new(policy.clone()),
        ways: way::Ways::new(config.linked, config.ssh),
        is_open,
    };
    let links = Links::start(&entry.ways, config.uplinks, address.path());
    host.with(|server, _| {
        server.records = policy.workload_registry();
        server.links = Some(links);
    });
    let watch = tokio::task::spawn_local(watch::watch(host.clone(), entry.guests.clone()));
    if let Some(within) = start.alone_for {
        tokio::task::spawn_local(start::alone(host.clone(), within, config.stop.clone()));
    }
    let hangs_up = CancellationToken::new();
    let outside = listening.map(|listening| {
        tokio::task::spawn_local(Outside::new(&entry, listening, &hangs_up).listen())
    });
    let speaks = interpreter.map(|one| tokio::task::spawn_local(one.accept(entry.clone())));
    let accept = tokio::task::spawn_local(socket::accept(entry, listener.clone()));
    let upgrade = config.again.as_ref().map(|again| Upgrade {
        host: &host,
        creators: &creators,
        terminals: &terminals,
        listener: &listener,
        beside: beside.as_ref(),
        again,
    });
    tokio::select! {
        () = config.stop.cancelled() => {}
        () = handover::stay(upgrade, asks, &open) => {}
    }
    // From here on a program that ends because the server does has not ended
    // for its block.
    for task in [accept, watch, wakes, pump, stops, sums]
        .into_iter()
        .chain(speaks)
        .chain(others)
    {
        task.abort();
    }
    // Nobody else comes in, and the ways in stay until those here have heard.
    open.send_replace(false);
    tokio::join!(
        terminals.shut(&host, LAST_WORDS),
        before::leave(&host, LAST_WORDS),
        handover::part(&host),
        end_plugins(beside)
    );
    hang_up(&hangs_up, outside).await;
    keep_awake::release();
    // Whoever finds the address free starts here at once.
    drop(audit);
    host.with(|server, _| server.registry.keep_mut().let_go());
    address.leave();
    Ok(())
}

async fn end_plugins(beside: Option<Beside>) {
    if let Some(beside) = beside {
        beside.end().await;
    }
}

/// Let those from elsewhere go, who have heard by now that it ends.
async fn hang_up(hangs_up: &CancellationToken, outside: Option<JoinHandle<()>>) {
    hangs_up.cancel();
    if let Some(outside) = outside {
        drop(tokio::time::timeout(HANGS_UP_WITHIN, outside).await);
    }
}

/// Where it is reached. One that goes on for another has that address already.
fn address(dir: &Path, named: Option<&Path>, goes_on: bool) -> Result<Address, Error> {
    let own = dir.join(SOCKET);
    let socket = named.unwrap_or(&own);
    if goes_on {
        Address::keep(socket)
    } else {
        Address::claim(socket)
    }
}

/// Programs here may use the ssh-agent of whoever is attached, if the person
/// wants that.
fn offer_agent(host: &Host, socket: &Path, stop: &CancellationToken) {
    if host.with(|server, _| server.settings.now().forward.agent) {
        ssh_agent::start(host, socket, stop);
    }
    let agent = host.broker(|broker| broker.socket.clone());
    host.with(|server, _| server.registry.set_ssh_agent(agent));
}

/// The server with what is on record, before anything happens in it.
fn host(config: &Config, door: Door) -> Result<Host, Error> {
    if let Some(again) = &config.again {
        again.remember_permissions();
    }
    let path = place::prepare(&config.dir)?;
    let now = now_stamp();
    let opened = open(&path, place::is_usual(&config.dir), now)?;
    for aside in &opened.unseen {
        tracing::warn!(?aside, "a part of the store was set aside");
    }
    if !opened.claimed.is_empty() {
        tracing::warn!(
            store = %path.display(),
            requests = opened.claimed.len(),
            "the answers to some earlier requests can't be read; they stay carried out, and asking again is refused"
        );
    }
    if opened.mended {
        // What was lost may still be in there.
        v2::set_aside(&path);
    }
    copies::keep(path, opened.journal_seq == 0, config.stop.clone());
    let mut keys = OsKeys;
    let id = InstanceId::from_bytes(keys.fresh());
    let stored = Stored::new(opened.store, opened.journal_seq);
    let registry = Registry::new(opened.model, stored, Rest::new(id), id, Box::new(OsKeys));
    let registry = registry.map_err(|why| Error::Records(why.to_string()))?;
    Ok(Host::new(
        registry,
        id,
        config.name.clone(),
        Current::new(config.settings.clone()),
        opened.claimed,
        config.judges_within,
        door,
    ))
}

/// A creator that is built in.
type Held = (CreatorName, Connected);

/// Take one, with what it had in the server process before, and all it says
/// until it is over.
fn hold(
    host: &Host,
    creator: Arc<dyn Creator>,
    before: Option<&mut Before>,
) -> (Held, JoinHandle<()>) {
    let name = creator.declare().name;
    let runs = before.map(|before| before.runs_of(&name));
    let (linked, said) = Connected::new(creator, runs.unwrap_or_default(), None);
    let id = host.with(|server, _| {
        let registry = &mut server.registry;
        registry.connect_built_in(&name, linked.clone(), said.clone())
    });
    let pump = tokio::task::spawn_local(host.clone().pump(id, said));
    ((name, linked), pump)
}

/// The store, made if there is none: with what the 1.x server has, if this one
/// `follows` it.
fn open(path: &std::path::Path, follows: bool, now: Stamp) -> Result<v2::Opened, v2::Error> {
    match Store::open(path, now) {
        Err(v2::Error::Missing(_) | v2::Error::Unfinished(_)) => {
            let came = follows.then(|| came::bring(path, now)).flatten();
            drop(came.map_or_else(|| Store::create(path, &copies::first(now), now), Ok)?);
            Store::open(path, now)
        }
        opened => opened,
    }
}

/// Be the server process: serve on this thread until the system asks it to
/// end, and say what goes wrong on stderr.
///
/// It follows the person's config, and like 1.x it does not start with a broken
/// one.
///
/// # Errors
///
/// [`enum@Error`].
pub fn run(
    dir: PathBuf,
    name: String,
    engine: Arc<dyn TerminalEngineFactory>,
    again: Again,
    programs: Programs,
    interpreter: Interpreter,
) -> Result<(), Error> {
    // Only fails when there is one already, which is then as good.
    drop(
        tracing_subscriber::fmt()
            .with_writer(std::io::stderr)
            .with_max_level(tracing::Level::INFO)
            .try_init(),
    );
    let theirs = loader::load().map_err(|why| Error::Config {
        path: loader::config_path(),
        why,
    })?;
    until_signal(Config {
        name,
        programs,
        interpreter: Some(interpreter),
        again: Some(again),
        ..Config::of(&theirs, dir, engine)
    })
}

/// Serve on this thread until the system asks it to end.
///
/// # Errors
///
/// [`enum@Error`].
pub fn until_signal(config: Config) -> Result<(), Error> {
    use tokio::signal::unix::{SignalKind, signal};

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let stop = config.stop.clone();
    tokio::task::LocalSet::new().block_on(&runtime, async move {
        let (mut term, mut int) = (
            signal(SignalKind::terminate())?,
            signal(SignalKind::interrupt())?,
        );
        tokio::task::spawn_local(async move {
            tokio::select! {
                _ = term.recv() => {}
                _ = int.recv() => {}
            }
            stop.cancel();
        });
        tokio::spawn(run_log_rotation_task());
        serve(config).await
    })
}

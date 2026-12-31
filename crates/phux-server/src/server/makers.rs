//! Creators that this program can be itself. When something of theirs is
//! asked for and they are not there, the server starts them and does it then.
//!
//! So whoever asks, wherever they are, needs to know nothing of it. Plugins
//! name programs of their own for that (`[[creators]]`). What a program of
//! somebody else makes needs that program: nobody here knows how it is started,
//! and the answer says so.
//!
//! Each says which addresses and formats it opens. Of several that offer the
//! same the first one gets it: the person's plugins in the order of their
//! config, then those that come with phux, then phux itself.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use futures_util::future::join_all;
use phux_config::instance::running_executable;
use phux_config::socket::CREATOR_SERVER_ENV;
use phux_core::block::{BlockKey, CreatorName, FlavorName, Op, Refusal, RunId};
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::host::open::Opens;
use phux_protocol::wire::frame::ErrorCode;
use rustix::process::{Pid, Signal, WaitOptions, kill_process, waitpid};
use tokio::signal::unix::{SignalKind, signal};

use super::again;
use super::asks::Head;
use super::calls::MOST_CALLS;
use super::host::{Host, Server};
use super::renamed::Renamed;
use crate::creators::new_blocks;
use crate::edge::No;
use crate::plugin_startup::{Owner, PluginStartupConfig};

/// The first word of a command that means the program that the server is.
const OWN: &str = "phux";

/// What `words` of a plugin start.
pub(super) fn command_of(words: &[OsString]) -> std::io::Result<Command> {
    let (first, rest) = words
        .split_first()
        .ok_or(std::io::ErrorKind::InvalidInput)?;
    let mut command = if first == OWN {
        Command::new(running_executable()?)
    } else {
        Command::new(first)
    };
    command.args(rest);
    Ok(command)
}

/// A program that is a creator. It finds the server in `PHUX_SOCKET`.
#[derive(Debug, Clone)]
pub struct Maker {
    /// The name that it registers under.
    pub name: CreatorName,
    /// How it is started. `phux` as the first word is this program.
    pub command: Vec<OsString>,
    /// The addresses and formats that its flavors open.
    pub opens: Vec<Opens>,
    /// Who made one of its flavors before, and which.
    pub was: Option<(CreatorName, FlavorName)>,
    /// The plugin that names it.
    pub(crate) owner: Option<Owner>,
}

impl Maker {
    /// One that no plugin names and that opens nothing.
    #[must_use]
    pub const fn new(name: CreatorName, command: Vec<OsString>) -> Self {
        Self {
            name,
            command,
            opens: Vec::new(),
            was: None,
            owner: None,
        }
    }

    fn start(&self, at: &Path, plugins: Option<&Path>) -> std::io::Result<u32> {
        let mut command = command_of(&self.command)?;
        if let Some((owner, plugins)) = self.owner.as_ref().zip(plugins) {
            owner.has(&mut command, plugins)?;
        }
        let child = command
            .env("PHUX_SOCKET", at)
            .env(CREATOR_SERVER_ENV, at)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(child.id())
    }
}

/// Those that phux itself is.
pub type Programs = Vec<Maker>;

/// Why something is refused whose creator is not there.
pub(super) const CREATOR_AWAY: &str = "creator_away";

/// How long one may take to be there.
pub(super) const COMES_WITHIN: Duration = Duration::from_secs(10);

#[derive(Debug, Default)]
pub(super) struct Makers {
    /// Those that phux is itself.
    own: Programs,
    /// All of them, each with what it is the first to open.
    programs: BTreeMap<CreatorName, Maker>,
    /// Where plugins keep what is theirs.
    plugins: Option<PathBuf>,
    pub(super) renamed: Renamed,
    /// Those started here that have not ended.
    started: BTreeMap<CreatorName, u32>,
}

impl Makers {
    /// What `creator` opens, which nobody before it does.
    pub(super) fn opened_by(&self, creator: &CreatorName) -> &[Opens] {
        let maker = self.programs.get(creator);
        maker.map_or(&[], |maker| &maker.opens)
    }

    pub(super) fn can_start(&self, creator: &CreatorName) -> bool {
        self.programs.contains_key(creator)
    }

    /// Everybody who opens something.
    pub(super) fn openers(&self) -> impl Iterator<Item = &CreatorName> {
        let openers = self.programs.values();
        let openers = openers.filter(|maker| !maker.opens.is_empty());
        openers.map(|maker| &maker.name)
    }

    /// Take these of plugins, and end what nobody names any more. Its tiles end
    /// with it. Say whether there is one that could not be started before.
    pub(super) fn offer(&mut self, plugins: Vec<Maker>) -> bool {
        let all = plugins.into_iter().chain(self.own.iter().cloned());
        let before = std::mem::replace(&mut self.programs, by_name(all));
        for (creator, pid) in &self.started {
            let pid = i32::try_from(*pid).ok().and_then(Pid::from_raw);
            let pid = pid.filter(|_| !self.programs.contains_key(creator));
            if let Some(Err(error)) = pid.map(|pid| kill_process(pid, Signal::TERM)) {
                tracing::warn!(%creator, %error, "it can't be ended");
            }
        }
        let mut now = self.programs.keys();
        now.any(|creator| !before.contains_key(creator))
    }
}

/// The first of each name, with what nobody before it opens.
fn by_name(all: impl Iterator<Item = Maker>) -> BTreeMap<CreatorName, Maker> {
    let mut named = BTreeMap::new();
    let mut schemes = BTreeSet::new();
    let mut formats = BTreeSet::new();
    for mut maker in all {
        if named.contains_key(&maker.name) {
            tracing::warn!(creator = %maker.name, "it is named twice: the first one counts");
            continue;
        }
        for opens in &mut maker.opens {
            opens.schemes.retain(|one| schemes.insert(one.clone()));
            opens.formats.retain(|one| formats.insert(one.clone()));
        }
        maker
            .opens
            .retain(|opens| !(opens.schemes.is_empty() && opens.formats.is_empty()));
        named.insert(maker.name.clone(), maker);
    }
    named
}

/// Whom it starts finds it at `socket`.
pub(super) fn lives_at(
    host: &Host,
    socket: &Path,
    own: Programs,
    plugins: Option<&PluginStartupConfig>,
) {
    host.with(|server, _| {
        socket.clone_into(&mut server.at);
        server.makers.renamed = Renamed::of(&own);
        server.makers.own = own;
        server.makers.plugins = plugins.map(|plugins| plugins.profile.clone());
        let named = plugins.map(|plugins| plugins.catalog.creators.clone());
        server.makers.offer(named.unwrap_or_default());
        if let Some(plugins) = plugins {
            let talkers = plugins.catalog.talkers.clone();
            server.talkers.are(talkers, &plugins.profile);
        }
    });
}

impl Host {
    /// Have `creator` there. When that is impossible, say why.
    pub(super) async fn come(&self, creator: &CreatorName) -> Result<(), String> {
        let is_ready = |server: &Server| server.registry.is_ready(creator);
        // One that a person started may not have said yet what it has. When it
        // hangs there, it is in nobody's way.
        let is_settled = |server: &Server| is_ready(server) || !server.is_just_there(creator);
        self.until(COMES_WITHIN, is_settled).await;
        // One that was started before may be about to end. Another one is
        // started after it.
        let mut is_ours = false;
        while !is_ours && !self.with(|server, _| is_ready(server)) {
            is_ours = self.with(|server, _| server.start_maker(creator))?;
            let is_decided =
                |server: &Server| is_ready(server) || !server.makers.started.contains_key(creator);
            if !self.until(COMES_WITHIN, is_decided).await {
                return Err(format!("{creator} was started and does not answer"));
            }
        }
        if self.with(|server, _| is_ready(server)) {
            Ok(())
        } else {
            Err(format!("{creator} was started and ended at once"))
        }
    }

    /// Have all of them there, or say why the first one is not.
    pub(super) async fn all_come(&self, creators: &[CreatorName]) -> Result<(), String> {
        for creator in creators {
            self.come(creator).await?;
        }
        Ok(())
    }

    /// The same for one that may be the program of somebody else. That is there
    /// when they start it, however late.
    pub(super) async fn come_or_wait(&self, creator: &CreatorName) -> Result<(), String> {
        if self.with(|server, _| server.makers.can_start(creator)) {
            return self.come(creator).await;
        }
        self.becomes(|server| server.registry.is_ready(creator))
            .await;
        Ok(())
    }
}

/// Start those that are away and have blocks here that ran, and those blocks
/// again: nobody else has them. One that a person started, or that an earlier
/// server did, gets `within` to come back by itself.
pub(super) async fn come_back(host: &Host, within: Duration) {
    let away = host.with(|server, _| server.away());
    join_all(away.iter().map(|(creator, runs)| async move {
        let is_ready = |server: &Server| server.registry.is_ready(creator);
        if host.until(within, is_ready).await || host.come(creator).await.is_err() {
            return;
        }
        for (block, run) in runs {
            let is_over = |server: &Server| !server.known.is_open(*block, *run);
            let is_held = |server: &Server| server.registry.flavor_of(*block).is_some();
            let is_settled = |server: &Server| is_over(server) || is_held(server);
            host.until(COMES_WITHIN, is_settled).await;
            if host.with(|server, _| is_over(server)) {
                again::late(host, *block, *run).await;
            }
        }
    }))
    .await;
}

impl Server {
    /// What ran of each creator that can be started here and is not there.
    fn away(&self) -> BTreeMap<CreatorName, Vec<(BlockKey, RunId)>> {
        let mut away = BTreeMap::<_, Vec<_>>::new();
        for block in self.known.blocks() {
            let creator = &block.made_by.creator;
            let run = block.run.as_ref().filter(|run| run.state.may_be_running());
            let Some(run) = run else { continue };
            if self.makers.can_start(creator) && !self.registry.is_up(creator) {
                let runs = away.entry(creator.clone()).or_default();
                runs.push((block.key, run.id));
            }
        }
        away
    }

    /// Whether one is there that was not started here.
    fn is_just_there(&self, creator: &CreatorName) -> bool {
        self.registry.is_up(creator) && !self.makers.started.contains_key(creator)
    }

    /// `false`: it was started before and is still there.
    fn start_maker(&mut self, creator: &CreatorName) -> Result<bool, String> {
        let maker = self.makers.programs.get(creator);
        let maker = maker.ok_or_else(|| Refusal::CreatorAway(creator.clone()).to_string())?;
        if self.makers.started.contains_key(creator) {
            return Ok(false);
        }
        let started = maker.start(&self.at, self.makers.plugins.as_deref());
        let pid = started.map_err(|why| format!("{creator} can't be started: {why}"))?;
        self.started(creator.clone(), pid);
        Ok(true)
    }

    /// Those that this process is the parent of, for the one that takes its
    /// place.
    pub(super) fn makers_there(&self) -> Vec<(CreatorName, u32)> {
        let there = self.makers.started.iter();
        there.map(|(name, pid)| (name.clone(), *pid)).collect()
    }

    /// This process is the parent of `creator` and hears when it ends.
    pub(super) fn started(&mut self, creator: CreatorName, pid: u32) {
        self.makers.started.insert(creator.clone(), pid);
        if let Some(host) = self.host() {
            tokio::task::spawn_local(ends(host, creator, pid));
        }
    }

    /// Who has to be there for `message`, if each of them is or can be started
    /// here.
    pub(super) fn makers_of(&self, message: &FromClient) -> Option<Vec<CreatorName>> {
        let FromClient::Apply(ask) = message else {
            return None;
        };
        let op = serde_json::to_value(&*ask.op).ok()?;
        let makers: Vec<_> = match serde_json::from_value(op).ok()? {
            Op::RunAgain { block, .. } => {
                vec![self.known.block(block)?.made_by.creator.clone()]
            }
            op => {
                let new = new_blocks(&op).into_iter();
                new.map(|block| block.made_by.creator.clone()).collect()
            }
        };
        let can_be = |creator: &CreatorName| {
            self.registry.is_ready(creator) || self.makers.can_start(creator)
        };
        makers.iter().all(can_be).then_some(makers)
    }

    /// Have `creators` there, then do what this client asks. It hears why not.
    pub(super) fn once_there(
        &mut self,
        client: u32,
        head: Head,
        creators: Vec<CreatorName>,
        asks: FromClient,
    ) {
        let Some((one, host)) = self.clients.get(&client).zip(self.host()) else {
            return;
        };
        if one.calls >= MOST_CALLS {
            let why = "this client waits for too many answers";
            let no = No::new(ErrorCode::ResourceExhausted, "busy", why);
            return self.refuse(client, &head, no);
        }
        if let Some(one) = self.clients.get_mut(&client) {
            one.calls += 1;
        }
        tokio::task::spawn_local(async move {
            let there = host.all_come(&creators).await;
            host.with(|server, now| {
                let Some(one) = server.clients.get_mut(&client) else {
                    return;
                };
                one.calls -= 1;
                let away = |why| No::new(ErrorCode::Unavailable, CREATOR_AWAY, why);
                let answer = there
                    .map_err(away)
                    .and_then(|()| server.do_or_hold(client, asks, now));
                if let Err(no) = answer {
                    server.refuse(client, &head, no);
                }
            });
        });
    }
}

/// Wait for its end: it ends by itself, once it has nothing left to do. By its
/// number, for the process before may have started it.
async fn ends(host: Host, creator: CreatorName, pid: u32) {
    let id = i32::try_from(pid).ok().and_then(Pid::from_raw);
    let ended = signal(SignalKind::child());
    if let Some((id, mut ended)) = id.zip(ended.ok()) {
        while matches!(waitpid(Some(id), WaitOptions::NOHANG), Ok(None)) {
            ended.recv().await;
        }
    }
    tracing::info!(%creator, pid, "what the server started ended");
    host.with(|server, _| server.makers.started.remove(&creator));
}

#[cfg(test)]
pub(super) mod tests;

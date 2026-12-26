//! A new program takes this one's place, and everything goes on in it.
//!
//! The process stays and becomes the new program (`exec`), so what it started
//! is still its own. The new one gets one file ([`file`]): which runs go on,
//! what their creators carry of them, and what was typed last.
//!
//! What a creator can't carry would end. The person is told which that are
//! before anything happens, and only what they name in their answer may end.
//!
//! Until the very last step everything can be taken back: nobody connects and
//! what clients say waits, each creator has its runs back as soon as the
//! holds are dropped, and then everything that waited is done.

mod before;
mod file;
mod memory;
mod program;

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Seek as _, SeekFrom, Write as _};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::join_all;
use phux_core::block::{BlockKey, CreatorName, Fate, RunId};
use phux_core::{FreshKeys as _, InstanceId, Stamp};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::host::{Ends, UpgradeAnswer, UpgradeAsked};
use phux_protocol::wire::frame::DetachReason;
use tokio::net::UnixListener;
use tokio::sync::{mpsc, oneshot, watch};

use super::host::{Host, Server};
use super::plugins::Beside;
use super::terminal::{Copies, How, Terminals};
use crate::creators::{HandedOver, Linked};
use crate::runtime::upgrade::{
    FdFlagsGuard, InheritedUpgradeEnv, PROBE_TIMEOUT, UpgradeError, cleanup_executable_snapshot,
    pin_validated_executable, preflight_blob,
};
use crate::state::OsKeys;
use crate::upgrade::{SNAPSHOT_DIR_ENV, SOURCE_EXE_ENV};

pub(super) use before::Before;
use file::Typed;
pub(crate) use file::preflight;
use memory::Memory;
use program::{Checked, take_name};

/// How long a creator has to say what it carries of its runs.
const CARRIES_WITHIN: Duration = Duration::from_secs(5);
/// How long the next program may read what is copied ahead. Nobody waits for it.
const READS_AHEAD_WITHIN: Duration = Duration::from_secs(600);
/// How long answers that are on their way may take.
const ANSWERS_WITHIN: Duration = Duration::from_secs(1);
/// How long a client has to hang up once the server said its last. Until then
/// what a person types still comes.
const LEAVES_WITHIN: Duration = Duration::from_millis(500);
const LOOK_AGAIN: Duration = Duration::from_millis(5);

/// Most messages of clients that wait. An upgrade is over long before a
/// person or a program gets there.
const MOST_WAITING: usize = 16 * 1024;

type Key = (BlockKey, RunId);

/// How soon the end comes for which [`RETURNS`](wire::host::RETURNS) was said.
const RETURNS_WITHIN: Duration = Duration::from_secs(10);

/// The server ends. Its clients hear so and hang up: one that only lost its
/// connection would try again.
pub(super) async fn part(host: &Host) {
    host.with(|server, _| {
        let said = server.returns;
        let why = if said.is_some_and(|said| said.elapsed() < RETURNS_WITHIN) {
            DetachReason::Restarting
        } else {
            DetachReason::ServerShutdown
        };
        for client in server.clients.values() {
            client.out.part(why);
        }
    });
    host.until(LEAVES_WITHIN, |server| server.clients.is_empty())
        .await;
    part_links(host).await;
}

/// The last clients had their word over these links.
async fn part_links(host: &Host) {
    if let Some(links) = host.with(|server, _| server.links.clone()) {
        links.part();
        // Their connections still have to say it.
        tokio::time::sleep(LOOK_AGAIN).await;
    }
}

/// Someone asked for it, and the new program can run here.
pub(super) struct Asked {
    program: Arc<Checked>,
    may_end: Vec<wire::BlockKey>,
    answer: oneshot::Sender<Result<UpgradeAnswer, String>>,
}

/// How a client asks for it.
#[derive(Debug, Clone)]
pub(super) struct Door {
    /// `None` when this one can't be started again.
    asks: Option<mpsc::Sender<Asked>>,
    /// The installed program, when this one runs from elsewhere.
    installed: Option<PathBuf>,
}

impl Door {
    pub(super) fn new(again: Option<&Again>) -> (Self, mpsc::Receiver<Asked>) {
        let (asks, asked) = mpsc::channel(1);
        let door = Self {
            asks: again.map(|_| asks),
            installed: again.and_then(|again| again.env.source_exe.clone()),
        };
        (door, asked)
    }

    /// Look at the new program first, which takes the longest and stops
    /// nobody, and then let the server do it.
    pub(super) async fn ask(self, asked: UpgradeAsked) -> Result<UpgradeAnswer, String> {
        let Self { asks, installed } = self;
        let asks = asks.ok_or("this server can't be replaced while it runs")?;
        let program = tokio::task::spawn_blocking(move || {
            // It reads all of the program.
            let program = Checked::of(pin_validated_executable(installed.as_deref())?)?;
            Ok::<_, UpgradeError>(Arc::new(program))
        });
        let program = program.await.map_err(|why| why.to_string())?;
        let program = program.map_err(|why| why.to_string())?;
        let (answer, answered) = oneshot::channel();
        let asked = Asked {
            program,
            may_end: asked.may_end,
            answer,
        };
        let sent = asks.try_send(asked);
        sent.map_err(|_| "another upgrade is on its way".to_owned())?;
        let gone = |_| Err("the server is ending".to_owned());
        answered.await.unwrap_or_else(gone)
    }
}

/// How this program is started once more.
#[derive(Debug)]
pub struct Again {
    /// Its arguments, without what says that it goes on from another.
    args: Vec<OsString>,
    /// The file to go on from, if it does.
    pub(super) resume: Option<RawFd>,
    env: InheritedUpgradeEnv,
}

/// What says that a server goes on from another.
const RESUME: &str = "--resume";
/// What says where it listens.
const SOCKET: &str = "--socket";

impl Again {
    /// As this process was started. Called before it has a second thread.
    ///
    /// # Errors
    ///
    /// `--resume` came without the number of a file.
    pub fn of_this_process() -> Result<Self, String> {
        let mut again = Self::read(std::env::args_os().skip(1))?;
        if again.resume.is_some() {
            again.env = InheritedUpgradeEnv::take_from_env();
            cleanup_executable_snapshot(again.env.snapshot_dir.as_deref());
            take_name(again.env.source_exe.as_deref());
        }
        Ok(again)
    }

    /// Started again it stays on `socket`. The new program may be older or newer
    /// and look for one elsewhere, and a server of 1.x reads nothing of this one.
    #[must_use]
    pub fn on(mut self, socket: &Path) -> Self {
        let names_one =
            |arg: &OsString| arg == SOCKET || arg.to_string_lossy().starts_with("--socket=");
        if !self.args.iter().any(names_one) {
            self.args.extend([SOCKET.into(), socket.into()]);
        }
        self
    }

    /// Whether it goes on from another.
    pub(super) const fn goes_on(&self) -> bool {
        self.resume.is_some()
    }

    /// Its arguments, without what says that it goes on from another.
    pub fn args(&self) -> impl Iterator<Item = OsString> + '_ {
        self.args.iter().cloned()
    }

    fn read(mut all: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let (mut args, mut resume) = (Vec::new(), None);
        while let Some(arg) = all.next() {
            if arg == RESUME {
                let fd = all.next().and_then(|fd| fd.to_str()?.parse().ok());
                resume = Some(fd.ok_or("--resume takes the number of an open file")?);
            } else {
                args.push(arg);
            }
        }
        Ok(Self {
            args,
            resume,
            env: InheritedUpgradeEnv::none(),
        })
    }
}

/// Why it does not happen.
enum Not {
    /// These would end, and nobody said that they may.
    Ends(Vec<Ends>),
    Failed(String),
}

impl std::fmt::Display for Not {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ends(ends) => write!(f, "{} programs would end", ends.len()),
            Self::Failed(why) => f.write_str(why),
        }
    }
}

fn failed(why: impl std::fmt::Display) -> Not {
    Not::Failed(why.to_string())
}

/// The descriptors and the states, and what gives the runs back.
type Runs = BTreeMap<CreatorName, HandedOver>;

/// Whether the new program can go on from `file`.
async fn try_out(program: &Arc<Checked>, file: &File, within: Duration) -> Result<(), Not> {
    let program = program.clone();
    let mut file = file.try_clone().map_err(failed)?;
    let tried =
        tokio::task::spawn_blocking(move || preflight_blob(program.tried(), &mut file, within));
    tried.await.map_err(failed)?.map_err(failed)
}

/// All that the new program gets.
struct Ready {
    program: Arc<Checked>,
    file: File,
    /// Closes the descriptors again for what is started later, if it fails.
    _open: FdFlagsGuard,
    /// The descriptors themselves, and what gives the runs back.
    _runs: Runs,
}

/// Let a new program take over whenever one is asked for. While it tries,
/// nobody comes in: `open` says whether they may.
pub(super) async fn stay(
    upgrade: Option<Upgrade<'_>>,
    mut asks: mpsc::Receiver<Asked>,
    open: &watch::Sender<bool>,
) {
    while let Some(asked) = asks.recv().await {
        if let Some(upgrade) = &upgrade {
            let how = upgrade.look_ahead(&asked).await;
            open.send_replace(false);
            upgrade.run(asked, how).await;
            open.send_replace(true);
        }
    }
    std::future::pending::<()>().await;
}

/// What an upgrade needs of the server.
pub(super) struct Upgrade<'a> {
    pub(super) host: &'a Host,
    pub(super) creators: &'a [(CreatorName, Linked)],
    pub(super) terminals: &'a Terminals,
    pub(super) listener: &'a UnixListener,
    pub(super) beside: Option<&'a Beside>,
    pub(super) again: &'a Again,
}

impl Upgrade<'_> {
    /// Do as much as can be done while everybody is still served: every
    /// terminal is copied, and the next program has read it. Gives how they
    /// are carried then.
    async fn look_ahead(&self, asked: &Asked) -> How {
        match self.copy(&asked.program).await {
            Ok(copies) => How::Engine(copies),
            Err(why) => {
                // Its engine may be another, and any engine can draw.
                tracing::warn!(%why, "the terminals are handed over as pictures");
                How::Picture
            }
        }
    }

    async fn copy(&self, program: &Arc<Checked>) -> Result<Arc<Copies>, Not> {
        let copies = Arc::new(file::begin().map_err(failed)?);
        let tries = self.terminals.copy_ahead(&copies).await.map_err(failed)?;
        let rest = file::write(self.listener.as_raw_fd(), &Runs::new(), &tries);
        let file = file::finish(&How::Engine(copies.clone()), &rest.map_err(failed)?);
        try_out(program, &file.map_err(failed)?, READS_AHEAD_WITHIN).await?;
        copies.are_tried();
        // That took a while, and some went on.
        self.terminals.copy_ahead(&copies).await.map_err(failed)?;
        Ok(copies)
    }

    /// Do it. This comes back only when it did not happen, and then
    /// everything goes on as it was. Nobody may be accepted meanwhile.
    async fn run(&self, asked: Asked, how: How) {
        self.host
            .with(|server, _| server.waiting = Some(Vec::new()));
        let refused = match self.prepare(asked.program, how, &asked.may_end).await {
            Ok(ready) => {
                let began = UpgradeAnswer {
                    began: true,
                    ends: Vec::new(),
                };
                drop(asked.answer.send(Ok(began)));
                let why = self.leave(ready).await;
                tracing::error!(%why, "the upgrade failed at its end, and this server goes on");
                self.terminals.carry_as(How::Picture).await;
                return;
            }
            Err(Not::Ends(ends)) => Ok(UpgradeAnswer { began: false, ends }),
            Err(Not::Failed(why)) => Err(why),
        };
        self.host.with(Server::hear_what_waited);
        drop(asked.answer.send(refused));
        // Lets go of the file.
        self.terminals.carry_as(How::Picture).await;
    }

    async fn prepare(
        &self,
        program: Arc<Checked>,
        how: How,
        may_end: &[wire::BlockKey],
    ) -> Result<Ready, Not> {
        let (runs, file) = self.carry(how, may_end).await?;
        try_out(&program, &file, PROBE_TIMEOUT).await?;
        let mut open = FdFlagsGuard::new();
        let carried = runs.values().flat_map(|handed| handed.carried.values());
        let fds = carried.flat_map(|run| run.carried.fds.iter().map(AsRawFd::as_raw_fd));
        for fd in fds.chain([self.listener.as_raw_fd(), file.as_raw_fd()]) {
            open.clear_cloexec(fd).map_err(failed)?;
        }
        Ok(Ready {
            program,
            file,
            _open: open,
            _runs: runs,
        })
    }

    /// What the creators carry, and the file with it.
    async fn carry(&self, how: How, may_end: &[wire::BlockKey]) -> Result<(Runs, File), Not> {
        self.terminals.carry_as(how.clone()).await;
        let asked = self.creators.iter().map(|(name, linked)| async move {
            (name.clone(), linked.hand_over(CARRIES_WITHIN).await)
        });
        let runs: Runs = join_all(asked).await.into_iter().collect();
        let ends = self.host.with(|server, _| server.would_end(&runs));
        if ends.iter().any(|ends| !may_end.contains(&ends.block)) {
            return Err(Not::Ends(ends));
        }
        let rest = file::write(self.listener.as_raw_fd(), &runs, &[]).map_err(failed)?;
        let file = file::finish(&how, &rest).map_err(failed)?;
        Ok((runs, file))
    }

    /// Say goodbye and become the new program. Comes back with why not.
    async fn leave(&self, mut ready: Ready) -> io::Error {
        self.host.with(|server, _| server.refuse_held());
        if let Some(beside) = self.beside {
            beside.pause().await;
        }
        self.host.until(ANSWERS_WITHIN, Server::owes_nothing).await;
        self.host.with(|server, _| {
            for client in server.clients.values() {
                client.out.finish();
            }
        });
        let is_alone = |server: &Server| server.clients.is_empty();
        if !self.host.until(LEAVES_WITHIN, is_alone).await {
            // The others may go on sending until the very end.
            self.host.with(|server, _| {
                for client in server.clients.values() {
                    client.out.close();
                }
            });
            self.host.until(LEAVES_WITHIN, is_alone).await;
        }
        part_links(self.host).await;
        let memory = self.host.with(|server, _| {
            let typed = server.typed_meanwhile();
            server.memory(typed)
        });
        let Err(why) = self.become_it(&mut ready, &memory);
        crate::keep_awake::nudge();
        // Its creator has a run again before anything is typed into it.
        drop(ready);
        self.host.with(|server, _| server.type_again(memory.typed));
        if let Some(beside) = self.beside {
            beside.resume();
        }
        let links = self.host.with(|server, _| server.links.clone());
        // It has said why, if the config can't be read.
        drop(links.map(|links| links.follow()));
        why
    }

    fn become_it(&self, ready: &mut Ready, memory: &Memory) -> io::Result<Infallible> {
        ready.file.seek(SeekFrom::End(0))?;
        ready.file.write_all(&file::write_memory(memory)?)?;
        ready.file.rewind()?;
        // What keeps the computer awake watches this process, which stays.
        crate::keep_awake::release();
        crate::audit::write_out();
        Err((ready.program.command()?)
            .args(&self.again.args)
            .arg(RESUME)
            .arg(ready.file.as_raw_fd().to_string())
            .env(SOURCE_EXE_ENV, ready.program.installed())
            .env(SNAPSHOT_DIR_ENV, ready.program.copy())
            .exec())
    }
}

impl Server {
    /// Every run that would end with this process, and is not ending anyway.
    fn would_end(&self, handed: &BTreeMap<CreatorName, HandedOver>) -> Vec<Ends> {
        let is_carried =
            |key: &Key| (handed.values()).any(|handed| handed.carried.contains_key(key));
        let refused = |key: &Key| handed.values().find_map(|handed| handed.refused.get(key));
        // As a server finds them that started none of them.
        let other = InstanceId::from_bytes(OsKeys.fresh());
        let left = self.known.after_restart(other);
        left.filter(|(block, run, fate)| *fate != Fate::Stays && !is_carried(&(*block, *run)))
            .filter_map(|(key, run, _)| {
                let block = self.known.block(key)?;
                let why = refused(&(key, run)).map_or_else(
                    || format!("{} can't take it along", block.made_by.creator),
                    |refused| refused.why.clone(),
                );
                Some(Ends {
                    block: wire::BlockKey::from_bytes(*key.as_bytes()),
                    name: (block.name.clone()).unwrap_or_else(|| format!("@{}", block.alias.0)),
                    why,
                })
            })
            .collect()
    }

    /// The message, unless it waits until an upgrade is over or did not
    /// happen. `Err`: too many do.
    pub(super) fn heard_now(
        &mut self,
        client: u32,
        message: FromClient,
    ) -> Result<Option<FromClient>, TooMany> {
        // One that leaves takes nothing back of what it said.
        if self.waiting.is_none() || matches!(message, FromClient::Detach(_)) {
            return Ok(Some(message));
        }
        let typed = match &message {
            FromClient::Input(input) => self.typed((client, input.stream), input),
            _ => None,
        };
        let typed = typed.and_then(Result::ok);
        let waiting = self.waiting.get_or_insert_default();
        if waiting.len() >= MOST_WAITING {
            return Err(TooMany);
        }
        waiting.push(Waits {
            client,
            message,
            typed: typed.map(|(block, input)| Typed { block, input }),
        });
        Ok(None)
    }

    /// Nothing was upgraded, so all of it is done now.
    fn hear_what_waited(&mut self, now: Stamp) {
        for waits in self.waiting.take().unwrap_or_default() {
            if self.clients.contains_key(&waits.client) {
                self.hear(waits.client, waits.message, now);
            } else {
                self.type_again(waits.typed);
            }
        }
    }

    /// What clients typed since they are not heard any more. Whatever else
    /// they asked they ask again: they got no answer.
    fn typed_meanwhile(&mut self) -> Vec<Typed> {
        let waiting = self.waiting.take().unwrap_or_default();
        waiting
            .into_iter()
            .filter_map(|waits| waits.typed)
            .collect()
    }

    fn type_again(&mut self, typed: impl IntoIterator<Item = Typed>) {
        for Typed { block, input } in typed {
            if let Err(why) = self.registry.input(block, input) {
                tracing::warn!(%why, "something that was typed during the upgrade is lost");
            }
        }
    }
}

/// Something a client said meanwhile.
#[derive(Debug)]
pub(super) struct Waits {
    client: u32,
    message: FromClient,
    /// What it types, and where: the client may be gone when it is done.
    typed: Option<Typed>,
}

/// See [`MOST_WAITING`].
#[derive(Debug)]
pub(super) struct TooMany;

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::Again;

    type Tested = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_server_starts_again_as_it_was_started() -> Tested {
        let read = |all: &[&str]| Again::read(all.iter().map(Into::into));
        let again = read(&["server", "--resume", "12", "--name", "a"])?;
        assert_eq!(again.args, ["server", "--name", "a"]);
        assert_eq!(again.resume, Some(12));
        let named = again.on(Path::new("/s"));
        assert_eq!(named.args, ["server", "--name", "a", "--socket", "/s"]);
        assert_eq!(named.on(Path::new("/t")).args.last(), Some(&"/s".into()));
        assert!(read(&["--resume"]).is_err());
        assert!(read(&["--resume", "x"]).is_err());
        assert_eq!(read(&["--dir", "x"])?.resume, None);
        Ok(())
    }
}

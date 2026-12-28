//! Creators that this program can be itself. When something of theirs is
//! asked for and they are not there, the server starts them and does it then.
//!
//! So whoever asks, wherever they are, needs to know nothing of it. What a
//! program of somebody else makes needs that program: nobody here knows how it
//! is started, and the answer says so.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use phux_config::instance::running_executable;
use phux_config::socket::CREATOR_SERVER_ENV;
use phux_core::block::{CreatorName, Op, Refusal};
use phux_protocol::v2::client::FromClient;
use phux_protocol::wire::frame::ErrorCode;
use rustix::process::{Pid, WaitOptions, waitpid};
use tokio::signal::unix::{SignalKind, signal};

use super::asks::Head;
use super::calls::MOST_CALLS;
use super::host::{Host, Server};
use crate::creators::new_blocks;
use crate::edge::No;

/// What this program is started with to be a creator, by the creator's name.
/// It finds the server in `PHUX_SOCKET`.
pub type Programs = BTreeMap<CreatorName, Vec<OsString>>;

/// Why something is refused whose creator is not there.
pub(super) const CREATOR_AWAY: &str = "creator_away";

/// How long one may take to be there.
const COMES_WITHIN: Duration = Duration::from_secs(10);

#[derive(Debug, Default)]
pub(super) struct Makers {
    programs: Programs,
    /// Those started here that have not ended.
    started: BTreeMap<CreatorName, u32>,
}

impl Makers {
    pub(super) const fn new(programs: Programs) -> Self {
        Self {
            programs,
            started: BTreeMap::new(),
        }
    }
}

/// Whom it starts finds it there.
pub(super) fn lives_at(host: &Host, socket: &Path, programs: Programs) {
    host.with(|server, _| {
        socket.clone_into(&mut server.at);
        server.makers = Makers::new(programs);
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
        if self.with(|server, _| server.makers.programs.contains_key(creator)) {
            return self.come(creator).await;
        }
        self.becomes(|server| server.registry.is_ready(creator))
            .await;
        Ok(())
    }
}

impl Server {
    /// Whether one is there that was not started here.
    fn is_just_there(&self, creator: &CreatorName) -> bool {
        self.registry.is_up(creator) && !self.makers.started.contains_key(creator)
    }

    /// `false`: it was started before and is still there.
    fn start_maker(&mut self, creator: &CreatorName) -> Result<bool, String> {
        let args = self.makers.programs.get(creator);
        let args = args.ok_or_else(|| Refusal::CreatorAway(creator.clone()).to_string())?;
        if self.makers.started.contains_key(creator) {
            return Ok(false);
        }
        let child = running_executable().and_then(|program| {
            Command::new(program)
                .args(args)
                .env("PHUX_SOCKET", &self.at)
                .env(CREATOR_SERVER_ENV, &self.at)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
        });
        let child = child.map_err(|why| format!("{creator} can't be started: {why}"))?;
        self.started(creator.clone(), child.id());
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
            self.registry.is_ready(creator) || self.makers.programs.contains_key(creator)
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

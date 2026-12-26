//! Creators that this program can be itself. When something of theirs is
//! asked for and they are not there, the server starts them and does it then.
//!
//! So whoever asks, wherever they are, needs to know nothing of it. What a
//! program of somebody else makes needs that program: nobody here knows how it
//! is started, and the answer says so.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::process::Stdio;
use std::time::Duration;

use phux_config::instance::running_executable;
use phux_core::block::{CreatorName, Op, Refusal};
use phux_protocol::v2::client::FromClient;
use phux_protocol::wire::frame::ErrorCode;
use tokio::process::{Child, Command};

use super::asks::Head;
use super::calls::MOST_CALLS;
use super::host::{Host, Server};
use crate::creators::new_blocks;
use crate::edge2::No;

/// What this program is started with to be a creator, by the creator's name.
/// It finds the server in `PHUX_SOCKET`.
pub type Programs = BTreeMap<CreatorName, Vec<OsString>>;

/// How long one may take to be there.
const COMES_WITHIN: Duration = Duration::from_secs(10);

#[derive(Debug, Default)]
pub(super) struct Makers {
    programs: Programs,
    /// Those started here that have not ended.
    started: BTreeSet<CreatorName>,
}

impl Makers {
    pub(super) const fn new(programs: Programs) -> Self {
        Self {
            programs,
            started: BTreeSet::new(),
        }
    }
}

impl Host {
    /// Have `creator` there. When that is impossible, say why.
    pub(super) async fn come(&self, creator: &CreatorName) -> Result<(), String> {
        let is_ready = |server: &Server| server.registry.is_ready(creator);
        // One that was started before may be about to end. Another one is
        // started after it.
        let mut is_ours = false;
        while !is_ours && !self.with(|server, _| is_ready(server)) {
            is_ours = self.with(|server, _| server.start_maker(creator))?;
            let is_decided =
                |server: &Server| is_ready(server) || !server.makers.started.contains(creator);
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
}

impl Server {
    /// `false`: it was started before and is still there.
    fn start_maker(&mut self, creator: &CreatorName) -> Result<bool, String> {
        let args = self.makers.programs.get(creator);
        let args = args.ok_or_else(|| Refusal::CreatorAway(creator.clone()).to_string())?;
        if self.makers.started.contains(creator) {
            return Ok(false);
        }
        let child = running_executable().and_then(|program| {
            Command::new(program)
                .args(args)
                .env("PHUX_SOCKET", &self.at)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
        });
        let child = child.map_err(|why| format!("{creator} can't be started: {why}"))?;
        self.makers.started.insert(creator.clone());
        if let Some(host) = self.host() {
            tokio::task::spawn_local(ends(host, creator.clone(), child));
        }
        Ok(true)
    }

    /// Who is to be started for `message`, if `no` only says that they are
    /// away.
    pub(super) fn makers_of(&self, no: &No, message: &FromClient) -> Option<Vec<CreatorName>> {
        let FromClient::Apply(ask) = message else {
            return None;
        };
        if no.refusal.reason != "creator_away" {
            return None;
        }
        let op = serde_json::to_value(&*ask.op).ok()?;
        let away: Vec<_> = match serde_json::from_value(op).ok()? {
            Op::RunAgain { block, .. } => {
                vec![self.known.block(block)?.made_by.creator.clone()]
            }
            op => {
                let new = new_blocks(&op).into_iter();
                new.map(|block| block.made_by.creator.clone()).collect()
            }
        };
        let is_ours = |creator: &CreatorName| {
            self.registry.is_ready(creator) || self.makers.programs.contains_key(creator)
        };
        away.iter().all(is_ours).then_some(away)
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
            let mut there = Ok(());
            for creator in &creators {
                if there.is_ok() {
                    there = host.come(creator).await;
                }
            }
            host.with(|server, now| {
                let Some(one) = server.clients.get_mut(&client) else {
                    return;
                };
                one.calls -= 1;
                let away = |why| No::new(ErrorCode::Unavailable, "creator_away", why);
                let answer = there
                    .map_err(away)
                    .and_then(|()| server.judge(client, asks, now));
                if let Err(no) = answer {
                    server.refuse(client, &head, no);
                }
            });
        });
    }
}

/// Wait for its end: it ends by itself, once it has nothing left to do.
async fn ends(host: Host, creator: CreatorName, mut child: Child) {
    match child.wait().await {
        Ok(ended) if ended.success() => {}
        Ok(ended) => tracing::warn!(%creator, %ended, "what the server started for it ended"),
        Err(why) => tracing::warn!(%creator, %why, "what the server started for it is lost"),
    }
    host.with(|server, _| server.makers.started.remove(&creator));
}

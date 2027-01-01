//! What the session of an agent says, told to the block that the agent runs in.
//!
//! Core tells it and not whoever adds the records: it is right as well when
//! they are killed in between, when a session ends by itself, and in the next
//! server process.
//!
//! The other way round a session is told whether it is the newest in its
//! block: one can only talk with that one.

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::sync::Arc;

use phux_core::block::{Block, BlockKey, Caller, Delta, Model, RunId, Transition};
use phux_core::{FreshKeys as _, OperationId};
use phux_protocol::v2::agent::{CREATOR, Detail, SESSION};
use phux_protocol::v2::terminal::{REPORT, REPORT_ARGS, Report};
use phux_protocol::v2::{Activity, Open};
use phux_resource::creator::Activity as Waits;

use super::super::host::Server;
use super::super::terminal::named;
use super::json;
use crate::creators::Method;
use crate::state::OsKeys;

/// Who hears which session is the newest in a block.
pub(in crate::server) trait Hears: Debug {
    /// It is `session` in `host`, or none. It may be said again.
    fn newest_in(&self, host: BlockKey, session: Option<BlockKey>);

    /// Agents may be reached that were not, or not any more.
    fn may_be_reached(&self);
}

/// Which run of each block was told what. One that has no session is not in
/// here.
#[derive(Debug, Default)]
pub(in crate::server) struct Told {
    all: BTreeMap<BlockKey, (RunId, Activity)>,
    agents: Option<Arc<dyn Hears>>,
}

impl Told {
    /// From here on these hear it too.
    pub(in crate::server) fn tells(&mut self, agents: Arc<dyn Hears>) {
        self.agents = Some(agents);
    }

    /// Look for all agents again.
    pub(in crate::server) fn look_again(&self) {
        if let Some(agents) = &self.agents {
            agents.may_be_reached();
        }
    }
}

fn is_session(block: &Block) -> bool {
    let by = &block.made_by;
    by.creator.as_str() == CREATOR && by.flavor.as_str() == SESSION
}

/// The block that the agent of this session runs in.
fn host_of(model: &Model, session: BlockKey) -> Option<BlockKey> {
    let session = model.block(session).filter(|block| is_session(block))?;
    session.bound_to
}

impl Server {
    /// A session says something else, or a block may have to be told once more.
    pub(in crate::server) fn tell_host(&mut self, block: BlockKey) {
        self.tell_agent(host_of(&self.known, block).unwrap_or(block));
    }

    /// A session may have come, gone, or be bound to another block, and a
    /// program may have started where one is.
    pub(in crate::server) fn tell_hosts(&mut self, before: &Model, commit: &Transition) {
        for delta in &commit.deltas {
            let block = match delta {
                Delta::PutBlock(block) => block.key,
                Delta::DropBlock(block) => *block,
                _ => continue,
            };
            if let Some(host) = host_of(before, block) {
                self.tell_agent(host);
            }
            self.tell_host(block);
        }
    }

    fn tell_agent(&mut self, host: BlockKey) {
        let newest = self.newest_session(host);
        if let Some(agents) = &self.agents.agents {
            agents.newest_in(host, newest.map(|(session, _)| session));
        }
        let says = newest.and_then(|(_, says)| says);
        if says.is_none() && !self.agents.all.contains_key(&host) {
            return;
        }
        let run = self.known.block(host).and_then(|block| block.run.as_ref());
        let Some(run) = run.map(|run| run.id) else {
            self.agents.all.remove(&host);
            return;
        };
        if self.agents.all.get(&host) == says.map(|says| (run, says)).as_ref() {
            return;
        }
        let report = Report {
            activity: Open::Known(says.unwrap_or_default()),
            session: Some(says.is_some()),
        };
        let Ok(args) = json(REPORT_ARGS, &report) else {
            return;
        };
        let method = Method {
            name: named(REPORT),
            args,
            names: None,
            from: Caller::server().attribution(),
            operation: Some(OperationId::from_bytes(OsKeys.fresh())),
        };
        // Refused is one that shows no agents, and one that is not there yet:
        // that is told once it says something.
        let Ok(heard) = self.registry.call(host, method) else {
            return;
        };
        match says {
            Some(says) => self.agents.all.insert(host, (run, says)),
            None => self.agents.all.remove(&host),
        };
        tokio::task::spawn_local(async move {
            if let Ok(Err(why)) = heard.await {
                tracing::debug!(%why, "a block does not take what its agent says");
            }
        });
    }

    /// The newest session in a block, and what it says that its agent does.
    /// While it asks something, its agent waits. A session whose agent is over
    /// says nothing any more, and one that has no conversation yet nothing so
    /// far.
    fn newest_session(&self, host: BlockKey) -> Option<(BlockKey, Option<Activity>)> {
        let bound = self.known.with_bound(host).into_iter();
        let bound = bound.filter(|block| host_of(&self.known, *block) == Some(host));
        let open = bound.filter_map(|block| {
            let status = self.registry.status(block);
            let detail: Detail = serde_json::from_value(status.detail?).ok()?;
            let alias = self.known.block(block)?.alias;
            let says = match status.activity {
                Waits::NeedsYou => Activity::NeedsYou,
                _ => detail.activity,
            };
            let says = detail.about.fresh.is_none().then_some(says);
            (!detail.over).then_some((alias, (block, says)))
        });
        open.max_by_key(|(alias, _)| *alias)
            .map(|(_, newest)| newest)
    }
}

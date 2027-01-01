//! Says who is paired, here or not.

use std::path::Path;

use phux_protocol::v2::BlockKey;

use super::edge::Edge;
use super::words::{Paired, Starts, ToServer};
use crate::policy::ConnectionGrant;
use crate::workload::{WorkloadError, WorkloadRegistry, tickets};

impl Edge {
    /// Say what the files have now, whether anybody of them is let in or not:
    /// the next start may do that.
    pub(super) fn says_paired(&self, ask: u64) {
        let edge = self.clone();
        let tailnet_owner = self.0.listening.tailnet_owner;
        let registry = self.0.listening.env.workload_paths().registry;
        tokio::task::spawn_local(async move {
            let read = tokio::task::spawn_blocking(move || read(&registry)).await;
            let read = read.unwrap_or_else(|why| Err(why.to_string()));
            edge.say(&answer(ask, tailnet_owner, read)).await;
        });
    }
}

type Everybody = (Vec<Paired>, Vec<Starts>);

fn read(registry: &Path) -> Result<Everybody, String> {
    let of = |why: WorkloadError| why.to_string();
    let paired = everybody(&WorkloadRegistry::load(registry).map_err(of)?)
        .ok_or("what somebody who is paired may do can't be said")?;
    // In this order: whoever uses a link in between is then still among these.
    let starts = tickets::starters(registry).map_err(of)?;
    let starts = starts.into_iter().map(|guest| Starts {
        id: guest.id,
        block: BlockKey::from_bytes(*guest.block.as_bytes()),
    });
    Ok((paired, starts.collect()))
}

/// In a line. Nobody is left out for room: that could give more.
fn answer(ask: u64, tailnet_owner: bool, read: Result<Everybody, String>) -> ToServer {
    let none = |why| ToServer::Everybody {
        ask,
        paired: None,
        starts: None,
        tailnet_owner,
        why: Some(why),
    };
    let (paired, starts) = match read {
        Ok(read) => read,
        Err(why) => return none(why),
    };
    let answer = ToServer::Everybody {
        ask,
        paired: Some(paired),
        starts: Some(starts),
        tailnet_owner,
        why: None,
    };
    if answer.line().is_none() {
        return none("too many are paired to list them".to_owned());
    }
    answer
}

/// Everybody with a record that counts. `None` when what one of them may do has
/// no words: without them nobody would know that there is one.
pub(super) fn everybody(records: &WorkloadRegistry) -> Option<Vec<Paired>> {
    let now = jiff::Timestamp::now().as_second();
    let active = records.credentials().iter();
    let active = active.filter(|record| record.is_active_at(now));
    // One that gives nothing that can be read lets nobody in either.
    let grants = active.filter_map(|record| ConnectionGrant::of_record(record, records).ok());
    grants.map(|grant| Paired::of(&grant)).collect()
}

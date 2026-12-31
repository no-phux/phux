//! Protocol 2's records as those [`phux_client_core::blocks`] keeps.
//!
//! Both are the JSON that `phux_core::block` stores, which is how they are
//! turned into one another. `phux-wire-fixtures` checks that they stay so.

use phux_client_core::blocks::{BlockRead, Change, HostChange, HostRead, Live, Read};
use phux_protocol::v2 as wire;
use serde::Serialize;
use serde::de::DeserializeOwned;
use thiserror::Error;

/// A record of one side that the other can't read. A program built from one
/// tree never sees it.
#[derive(Debug, Error)]
#[error("a record can't be read: {0}")]
pub struct NotTheSame(#[from] serde_json::Error);

/// A record of one side as the other's.
///
/// # Errors
///
/// `NotTheSame`.
pub fn same<T: DeserializeOwned>(record: &impl Serialize) -> Result<T, NotTheSame> {
    Ok(serde_json::from_value(serde_json::to_value(record)?)?)
}

/// A session as `SESSION_VIEW` has it.
///
/// # Errors
///
/// `NotTheSame`.
pub fn read(view: &wire::SessionView) -> Result<Read, NotTheSame> {
    Ok(Read {
        host: same(&view.host)?,
        server: same(&view.server)?,
        view: view.view,
        live: view.live,
        session: same(&view.session)?,
        tabs: same(&view.tabs)?,
        blocks: view.blocks.iter().map(block).collect::<Result<_, _>>()?,
        closes: same(&view.closes)?,
        left: same(&view.left)?,
    })
}

fn block(view: &wire::BlockView) -> Result<BlockRead, NotTheSame> {
    Ok(BlockRead {
        block: same(&view.block)?,
        live: Live {
            down: same(&view.down)?,
            status: same(&view.status)?,
            size: same(&view.size)?,
            lease: same(&view.lease)?,
            asks: same(&view.asks)?,
            finished: same(&view.finished)?,
            unseen: same(&view.unseen)?,
            typed: same(&view.typed)?,
        },
    })
}

/// What a change is for the records. Nothing: they don't keep it.
#[must_use]
pub fn changes(change: &wire::Change) -> Vec<Change> {
    // It says itself that only reading again helps.
    try_changes(change).unwrap_or_else(|_| vec![Change::Unknown])
}

fn try_changes(change: &wire::Change) -> Result<Vec<Change>, NotTheSame> {
    use wire::Change as Told;
    Ok(vec![match change {
        Told::Session(session) => Change::Session(same(session)?),
        Told::SessionGone => Change::SessionGone,
        Told::Tab(tab) => Change::Tab(same(tab)?),
        Told::TabGone { tab } => Change::TabGone(same(tab)?),
        Told::Block(block) => Change::Block(same(block)?),
        Told::BlockGone { block, left } => {
            let mut gone = vec![Change::BlockGone(same(block)?)];
            if let Some(left) = left {
                gone.push(Change::Left(same(left)?));
            }
            return Ok(gone);
        }
        Told::Closing(close) => Change::Closing(same(close)?),
        Told::ClosingOver { close, .. } => Change::ClosingOver(same(close)?),
        Told::Status { block, status } => Change::Status(same(block)?, Some(same(status)?)),
        Told::Ask { block, ask } => Change::Ask(same(block)?, same(ask)?),
        Told::AskOver { block, ask } => Change::AskOver(same(block)?, same(ask)?),
        Told::Unseen { block, unseen } => Change::Unseen(same(block)?, same(unseen)?),
        Told::Finished { block, at } => Change::Finished(same(block)?, same(at)?),
        Told::Size { block, size } => Change::Size(same(block)?, Some(same(size)?)),
        Told::Lease { block, lease } => Change::Lease(same(block)?, same(lease)?),
        Told::Typed { block, typed } => Change::Typed(same(block)?, same(typed)?),
        Told::Down { block, down } => Change::Down(same(block)?, same(down)?),
        Told::Missed => Change::Unknown,
        // The host's own lists, or what only an owner's tools show.
        _ => return Ok(Vec::new()),
    }])
}

/// A host's lists as `HOST_VIEW` has them.
///
/// # Errors
///
/// `NotTheSame`.
pub(super) fn host_read(view: &wire::HostView) -> Result<HostRead, NotTheSame> {
    Ok(HostRead {
        host: same(&view.host)?,
        server: same(&view.server)?,
        name: view.name.clone(),
        intake: same(&view.intake)?,
        live: view.live,
        sessions: same(&view.sessions)?,
        hosts: same(&view.hosts)?,
        clients: same(&view.clients)?,
    })
}

/// What a change is for a host's lists. Nothing: they don't keep it.
pub(super) fn host_change(change: &wire::Change) -> Option<HostChange> {
    use wire::Change as Told;
    let known = match change {
        Told::Line(line) => same(line).map(HostChange::Session),
        Told::LineGone(on) => {
            same(&on.host).and_then(|host| Ok(HostChange::SessionGone(host, same(&on.session)?)))
        }
        Told::Host(line) => same(line).map(HostChange::Host),
        Told::HostGone { host } => same(host).map(HostChange::HostGone),
        Told::Client(line) => same(line).map(HostChange::Client),
        Told::ClientGone { client } => Ok(HostChange::ClientGone(*client)),
        Told::Missed => Ok(HostChange::Unknown),
        _ => return None,
    };
    Some(known.unwrap_or(HostChange::Unknown))
}

//! What the server says of a pane, for [`super::check`].

use std::path::Path;

use phux_core::SessionKey;
use phux_core::block::BlockKey;
use phux_protocol::v2::words::Phrase;
use phux_protocol::wire::frame::ErrorCode;
use serde_json::Value;

use super::check::{Pane, Seen, out_of_sight};
use super::tmux;
use crate::attach::AttachError;
use crate::blocks::{Asker, Link, LinkError, same};

impl From<LinkError> for AttachError {
    fn from(why: LinkError) -> Self {
        match why {
            LinkError::Unreached(why) | LinkError::Io(why) => Self::Io(why),
            LinkError::Over(_) => Self::Disconnected,
            why => Self::Protocol(why.to_string()),
        }
    }
}

pub(super) async fn ask(socket: &Path, id: u32) -> Result<Seen, AttachError> {
    let mut link = Link::connect(socket, "phux").await?;
    let server = link.server_pid();
    let pane = pane(&mut link, id).await?;
    // The server sees what a sandbox does not let this process see. Only what
    // runs in tmux is not below its pane, and has to look for itself.
    let hidden =
        matches!(pane, Pane::Runs(Some(root)) if !tmux::named() || out_of_sight(server, root));
    let says = if hidden { own(&mut link).await? } else { None };
    Ok(Seen {
        server,
        pane,
        hidden,
        says,
    })
}

async fn pane(link: &mut Link, id: u32) -> Result<Pane, LinkError> {
    let Some((_, session, block)) = find(link, &format!("@{id}")).await? else {
        return Ok(Pane::Gone);
    };
    link.watch(session).await?;
    let Some(block) = link.mirror().view().and_then(|view| view.block(block)) else {
        return Ok(Pane::Gone);
    };
    let run = block.run.as_ref();
    if run.is_none_or(|run| !run.state.may_be_running()) {
        return Ok(Pane::Ended);
    }
    let proc = run.and_then(|run| run.proc.as_ref());
    Ok(Pane::Runs(proc.map(|proc| proc.pid)))
}

/// The pane the server sees this process in, as a 1.x one says it. `None` when
/// it does not say who this is.
async fn own(link: &mut Link) -> Result<Option<Value>, LinkError> {
    match link.asker() {
        Asker::Unconfirmed => return Ok(None),
        Asker::NoBlock { .. } => return Ok(Some(Value::Null)),
        Asker::Block { .. } => {}
    }
    let own = find(link, "self").await?;
    let said = own.map_or(Value::Null, |(alias, ..)| format!("@{alias}").into());
    Ok(Some(said))
}

/// The one block these words mean: its number, session and key.
async fn find(
    link: &mut Link,
    words: &str,
) -> Result<Option<(u32, SessionKey, BlockKey)>, LinkError> {
    let said = Phrase::read(words, None).map_err(|why| LinkError::Nonsense(why.to_string()))?;
    let found = match link.resolve(&said).await {
        Err(LinkError::Refused(no)) if no.code == ErrorCode::NotFound => return Ok(None),
        found => found?,
    };
    let Some(one) = found.first() else {
        return Ok(None);
    };
    Ok(Some((
        one.alias.0,
        same(&one.session)?,
        same(&one.block.block)?,
    )))
}

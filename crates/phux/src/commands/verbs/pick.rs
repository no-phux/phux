//! The question that `phux pick` has open beside its list, for the clients.

use std::path::PathBuf;

use phux_protocol::v2::terminal::{ASK, ASK_ARGS, AskState, Asked};
use tokio::sync::oneshot;

use super::ask::{One, keeps_answers, read};
use super::asks::{at_of, call};
use super::{Refusal, Server, agents, there};

/// How it ended, when that was not at the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ended {
    Answered(String),
    Interrupted,
}

/// Ask in the pane that this runs in until an answer `fits`, or until the list
/// has one and drops `over`. Without a server that can be asked there is still
/// the list, so that is no failure.
pub(crate) fn ask(
    socket: PathBuf,
    asked: &Asked,
    over: oneshot::Receiver<()>,
    fits: impl Fn(&str) -> bool,
) -> Option<Ended> {
    let (runtime, server) = there(socket, false).ok()?;
    let ended = runtime.block_on(asks(server.ok()?, asked, over, fits));
    ended.ok().flatten()
}

async fn asks(
    mut server: Server,
    asked: &Asked,
    mut over: oneshot::Receiver<()>,
    fits: impl Fn(&str) -> bool,
) -> Result<Option<Ended>, Refusal> {
    let Some(block) = server.own_block().await? else {
        return Ok(None);
    };
    keeps_answers(&mut server, &block).await?;
    // It would take one choice for all of them.
    if asked.many && !server.link.asks_for_several() {
        return Ok(None);
    }
    // Before it is asked, so that its end is not missed.
    agents::watched(&mut server, &block).await?;
    let at = at_of(block.alias.0);
    let said = call(&mut server, &block, ASK, ASK_ARGS, asked).await?;
    let mut one = One {
        of: read(&said)?,
        block,
        at,
    };
    loop {
        let state = tokio::select! {
            biased;
            _ = &mut over => None,
            _ = tokio::signal::ctrl_c() => {
                one.take_back(&mut server).await?;
                return Ok(Some(Ended::Interrupted));
            }
            state = one.wait(&mut server, None) => Some(state?),
        };
        match state {
            None => {
                one.take_back(&mut server).await?;
                return Ok(None);
            }
            Some(AskState::Answered { answer }) if fits(&answer) => {
                return Ok(Some(Ended::Answered(answer)));
            }
            // Other words than an item: as at the list, it is asked again.
            Some(AskState::Answered { .. }) => {
                let said = call(&mut server, &one.block, ASK, ASK_ARGS, asked).await?;
                one.of = read(&said)?;
            }
            Some(AskState::Open | AskState::Withdrawn) => return Ok(None),
        }
    }
}

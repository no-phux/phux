//! What was started from a block, when that block is ended.

use std::collections::BTreeSet;
use std::process::ExitCode;

use phux_client::blocks::{LinkError, same};
use phux_client_core::blocks::Request;
use phux_core::SessionKey;
use phux_core::block::{BlockKey, CloseTarget, Open, Parent, Party};

use super::{Refusal, Server, codes};
use crate::commands::NO_PARENT;
use crate::commands::confirm::{confirmed_for, confirmed_or_more};
use crate::exit_codes::EXIT_FAILURE;

/// How a kill was asked for.
#[derive(Debug, Clone, Copy)]
pub(super) struct Asks {
    pub json: bool,
    pub yes: bool,
    /// What was started from it goes too.
    pub children: bool,
}

/// A block of this host that counts as started by another.
struct Child {
    key: BlockKey,
    alias: u32,
    parent: BlockKey,
    /// It has a view, and may still be running.
    counts: bool,
}

impl Server {
    /// What `spawn --parent` names, and the session that is in.
    pub(super) async fn parent(
        &mut self,
        said: &str,
    ) -> Result<(Parent, Option<SessionKey>), Refusal> {
        if !self.link.takes_parents() {
            let message = "the server is older than `--parent`, and would pass over it";
            let remedy = "leave it out, or upgrade the server with `phux server upgrade`";
            return Err(Refusal::new(
                codes::CLI_ERROR,
                message,
                remedy,
                EXIT_FAILURE,
            ));
        }
        if said == NO_PARENT {
            return Ok((Parent::Nobody, None));
        }
        let found = self.block(said).await?;
        let block = same(&found.block.block).map_err(LinkError::from)?;
        let session = same(&found.session).map_err(LinkError::from)?;
        Ok((Parent::Block(block), Some(session)))
    }

    /// Ask before `ended` are ended, and say what was started from them. The
    /// inner result is what goes with them, or that nobody agreed.
    pub(super) async fn children_to_end(
        &mut self,
        ended: &[BlockKey],
        action: &str,
        asks: Asks,
    ) -> Result<Result<Vec<BlockKey>, ExitCode>, Refusal> {
        let children = if asks.yes && !asks.children {
            Vec::new()
        } else {
            self.started_from(ended).await?
        };
        let keys = children.iter().map(|child| child.key).collect();
        let count = match &children[..] {
            [] => {
                let agreed = confirmed_for(asks.json, asks.yes, action);
                return Ok(agreed.map(|()| Vec::new()));
            }
            [_] => "1 pane".to_owned(),
            several => format!("{} panes", several.len()),
        };
        let named = children.iter().map(|child| format!("@{}", child.alias));
        let named = named.collect::<Vec<_>>().join(", ");
        if asks.children {
            let action = format!("{action} and {count} started from there ({named})");
            return Ok(confirmed_for(asks.json, asks.yes, &action).map(|()| keys));
        }
        let goes_on = if children.len() == 1 { "goes" } else { "go" };
        let action = format!("{action} ({count} started from there {goes_on} on: {named})");
        let all = confirmed_or_more(asks.json, asks.yes, &action, "end those too");
        Ok(all.map(|all| if all { keys } else { Vec::new() }))
    }

    /// End them one after another. One that went meanwhile has ended.
    pub(super) async fn end_all(&mut self, blocks: &[BlockKey]) -> Result<(), Refusal> {
        for block in blocks {
            let close = Request::close(CloseTarget::Block(*block), 0);
            match self.done(&close).await {
                Err(why) if why.err.code != codes::NO_SUCH_TARGET => return Err(why),
                _ => {}
            }
        }
        Ok(())
    }

    /// Every block with a view that runs and was started from `roots`, or from
    /// one that was, in any session. The latest is first, so that a parent goes
    /// after what it started.
    async fn started_from(&mut self, roots: &[BlockKey]) -> Result<Vec<Child>, Refusal> {
        let mut all = Vec::new();
        let host = self.host().await?;
        for line in host.sessions.iter().filter(|line| line.host == host.host) {
            self.watch(line).await?;
            all.extend(self.view()?.blocks().filter_map(|block| {
                let Open::Known(Party::Block(parent)) = &block.started_by.party else {
                    return None;
                };
                let runs = block.run.as_ref();
                Some(Child {
                    key: block.key,
                    alias: block.alias.0,
                    parent: parent.block,
                    counts: block.facts.placeable
                        && runs.is_some_and(|run| run.state.may_be_running()),
                })
            }));
        }
        // A block is made after its parent, so has a higher number.
        all.sort_unstable_by_key(|child| child.alias);
        let mut from: BTreeSet<_> = roots.iter().copied().collect();
        let mut found = Vec::new();
        for child in all {
            if from.contains(&child.parent) && from.insert(child.key) && child.counts {
                found.push(child);
            }
        }
        found.reverse();
        Ok(found)
    }
}

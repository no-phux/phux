//! Closing something.

use phux_core::SessionKey;
use phux_core::block::{BlockKey, CloseTarget};
use phux_protocol::caps::{ServerFeatureExt, ServerFeatureExt2};
use phux_protocol::ids::ResourceKind;

use super::{Hold, Step, Steps};
use crate::blocks::compat1::answer::{no, not_here};
use crate::blocks::compat1::edit::Edit;
use crate::blocks::compat1::{Compat1, describe};
use crate::blocks::outcome::Refused;

impl Compat1 {
    pub(super) fn close(
        &self,
        target: CloseTarget,
        undo_for_ms: u32,
        only_if_empty: bool,
    ) -> Steps {
        let (session, blocks) = match target {
            CloseTarget::Session(session) if only_if_empty => {
                return Ok(vec![Step::DropSession(session)]);
            }
            CloseTarget::Session(session) => {
                let all = self.resources.keys().copied();
                let all = all.filter(|key| self.session_of(*key) == Some(session));
                (session, all.collect())
            }
            CloseTarget::Block(block) => (self.at(block)?, vec![block]),
            CloseTarget::Tab(tab) => {
                let session = self.tab(tab)?;
                let layout = self.layout(session).ok_or_else(not_here)?;
                let at = layout.find(tab).map(|at| &layout.groups[at]);
                let blocks = at.map(|group| {
                    let seen = group.layout.blocks();
                    seen.filter(|block| self.shows(&layout, *block)).collect()
                });
                (session, blocks.unwrap_or_default())
            }
        };
        if only_if_empty {
            self.none_runs(&blocks)?;
        }
        self.end(target, session, blocks, undo_for_ms)
    }

    fn none_runs(&self, blocks: &[BlockKey]) -> Result<(), Box<Refused>> {
        let runs = |block: &&BlockKey| {
            let old = self.resources.get(*block);
            old.is_none_or(|old| {
                let run = old.activation.as_ref();
                run.is_some_and(|run| describe::outcome(run).is_none())
            })
        };
        let Some(block) = blocks.iter().find(runs) else {
            return Ok(());
        };
        Err(no(
            "still_running",
            format!("block {block} may still be running"),
        ))
    }

    fn end(
        &self,
        target: CloseTarget,
        session: SessionKey,
        blocks: Vec<BlockKey>,
        grace_ms: u32,
    ) -> Steps {
        let (mut panes, mut others, mut ended, mut remote) = (vec![], vec![], vec![], vec![]);
        for block in blocks {
            match self.resources.get(&block) {
                None => remote.push(block),
                Some(old) => match &old.live {
                    None => ended.push(block),
                    Some(pane) if old.kind == ResourceKind::Terminal => {
                        panes.push((block, pane.clone()));
                    }
                    Some(pane) => others.push(pane.clone()),
                },
            }
        }
        let whole = matches!(target, CloseTarget::Session(_));
        let undoable = grace_ms > 0
            && !panes.is_empty()
            && (whole || (others.is_empty() && ended.is_empty() && remote.is_empty()));
        if undoable && self.has2(ServerFeatureExt2::UndoClose) {
            return Ok(vec![Step::Hold(Hold {
                target,
                session,
                panes,
                grace_ms,
            })]);
        }
        if whole {
            self.needs(self.has(ServerFeatureExt::SessionKill))?;
            return Ok(vec![Step::EndSession(session)]);
        }
        let mut steps = Vec::new();
        if !panes.is_empty() {
            let panes = panes.into_iter().map(|(_, pane)| pane);
            steps.push(Step::Close(panes.collect()));
        }
        steps.extend(others.into_iter().map(Step::CloseOne));
        steps.extend(ended.into_iter().map(Step::Remove));
        if let CloseTarget::Block(block) = target {
            let layout = self.layout(session);
            let pane = layout.and_then(|layout| self.handle_in(&layout, block));
            steps.extend(
                remote
                    .iter()
                    .filter_map(|_| pane.clone())
                    .map(Step::CloseOne),
            );
        } else if !remote.is_empty() {
            // They go on where they live.
            steps.push(Step::Edit(session, Edit::Take(remote)));
        }
        Ok(steps)
    }
}

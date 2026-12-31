//! Flavors that another creator made before.
//!
//! A block keeps the name of its creator for good, and only that creator can
//! start it again. When a flavor moves to another one, its blocks are given
//! that name before anything of the new server runs, and an older client that
//! asks for one by the old name gets the new one.

use std::collections::BTreeMap;
use std::sync::Arc;

use phux_core::Stamp;
use phux_core::block::{
    CreatorName, Delta, FlavorName, FlavorRef, Model, Outcome, RunState, Transition,
};
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::{self as wire, LayoutNode};

use super::keep::Stored;
use super::makers::Maker;
use crate::creators::{Beside, Keep as _};
use crate::org_store::v2::Error;

/// Who makes a flavor now, by who made it before.
#[derive(Debug, Default)]
pub(super) struct Renamed(BTreeMap<(CreatorName, FlavorName), CreatorName>);

impl Renamed {
    pub(super) fn of(makers: &[Maker]) -> Self {
        let was = |maker: &Maker| Some((maker.was.clone()?, maker.name.clone()));
        Self(makers.iter().filter_map(was).collect())
    }

    fn now(&self, made_by: &FlavorRef) -> Option<&CreatorName> {
        let was = (made_by.creator.clone(), made_by.stands_on().clone());
        self.0.get(&was)
    }

    /// Give the blocks on record their name of today. One that runs in a server
    /// that `goes_on` stays with the program that has it.
    pub(super) fn on_record(
        &self,
        model: &mut Model,
        stored: &mut Stored,
        goes_on: bool,
        now: Stamp,
    ) -> Result<(), Error> {
        let blocks = model.blocks().filter_map(|block| {
            let run = block.run.as_deref();
            let open = run.filter(|run| run.state.may_be_running());
            let creator = self.now(&block.made_by);
            let creator = creator.filter(|_| !(goes_on && open.is_some()))?;
            let mut block = block.clone();
            // Whoever had it would say how it ended under the old name.
            if let Some(run) = block.run.as_mut().filter(|_| open.is_some()) {
                run.known.state = RunState::Ended;
                run.known.ended = Some(now);
                run.known.outcome = Some(Outcome::Unobserved.into());
            }
            block.made_by.creator = creator.clone();
            block.revision = block.revision.next();
            Some(Delta::PutBlock(Arc::new(block)))
        });
        let transition = Transition {
            deltas: blocks.collect(),
            ..Transition::default()
        };
        if transition.deltas.is_empty() {
            return Ok(());
        }
        stored.commit(&transition, &Beside::default(), now)?;
        model.commit(&transition);
        Ok(())
    }

    /// The same for the block that somebody asks for.
    pub(super) fn in_request(&self, message: &mut FromClient) {
        let FromClient::Apply(ask) = message else {
            return;
        };
        let made_by = match &mut *ask.op {
            wire::Op::Open { block, .. } => &mut block.made_by,
            wire::Op::TabOpen { tab, .. } => match &mut tab.layout {
                LayoutNode::Leaf(stack) if stack.blocks.len() == 1 => &mut stack.blocks[0].made_by,
                _ => return,
            },
            _ => return,
        };
        let known = super::same::record::<FlavorRef>(&*made_by);
        let creator = known.as_ref().and_then(|known| self.now(known));
        if let Some(creator) = creator.and_then(|name| name.as_str().parse().ok()) {
            made_by.creator = creator;
        }
    }
}

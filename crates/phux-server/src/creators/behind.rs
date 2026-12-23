//! What a built-in creator said that can be taken while something else waits
//! to be stored.

use std::collections::BTreeSet;

use phux_core::block::BlockKey;
use phux_resource::creator::{FromCreator, Report, Reported, ToCore};

/// What waits to be stored, and what must not pass it.
#[derive(Default)]
pub(super) struct Behind {
    everything: bool,
    blocks: BTreeSet<BlockKey>,
}

impl Behind {
    /// Whose run it is, or whether it goes on, is only known once `message`
    /// is taken.
    pub(super) fn add(&mut self, message: &ToCore) {
        let block = match message {
            ToCore::Said(FromCreator::CreatorRegister { .. }) => {
                self.everything = true;
                return;
            }
            ToCore::Said(
                FromCreator::RunResumed { at, .. }
                | FromCreator::BlockStarted { at, .. }
                | FromCreator::BlockFailed { at, .. }
                | FromCreator::BlockWithdraw { at, .. },
            )
            | ToCore::Reported(Reported {
                at,
                report: Report::BlockEnded { .. } | Report::BlockLost,
            }) => at.block,
            _ => return,
        };
        self.blocks.insert(block);
    }

    /// Whether `message` can be taken before what waits.
    pub(super) fn lets_pass(&self, message: &ToCore) -> bool {
        let block = match message {
            ToCore::Reported(Reported { at, report }) => match report {
                Report::BlockOutput { .. }
                | Report::BlockStatus(_)
                | Report::BlockEvent { .. }
                | Report::BlockAsk(_)
                | Report::BlockUnask { .. }
                | Report::InputTaken { .. } => Some(at.block),
                Report::BlockEnded { .. } | Report::BlockLost | Report::BlockKeep { .. } => {
                    return false;
                }
            },
            ToCore::Said(FromCreator::AnswerTaken { at, .. }) => Some(at.block),
            ToCore::Said(
                FromCreator::StartReview { .. }
                | FromCreator::BlockResult { .. }
                | FromCreator::BlockCut { .. }
                | FromCreator::BlockSaved { .. }
                | FromCreator::Unsupported { .. },
            ) => None,
            ToCore::Said(_) => return false,
        };
        !self.everything && block.is_none_or(|block| !self.blocks.contains(&block))
    }
}

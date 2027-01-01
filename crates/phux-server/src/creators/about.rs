//! What a message from a creator is about, to say which one was not taken.

use phux_core::block::ExternalId;
use phux_resource::creator::{FromCreator, Report, RunAt, ToCore};

/// Everything a message named, to say which one was not taken.
#[derive(Default)]
pub(super) struct About {
    pub(super) what: &'static str,
    pub(super) at: Option<RunAt>,
    pub(super) external: Option<ExternalId>,
    pub(super) request: Option<u32>,
}

pub(super) fn about(message: &ToCore) -> About {
    let said = match message {
        ToCore::Reported(reported) => {
            return About {
                what: name(&reported.report),
                at: Some(reported.at),
                ..About::default()
            };
        }
        ToCore::Said(said) => said,
    };
    let of = |what| About {
        what,
        ..About::default()
    };
    let run = |what, at: &RunAt| About {
        at: Some(*at),
        ..of(what)
    };
    let request = |what, request: &u32| About {
        request: Some(*request),
        ..of(what)
    };
    let external = |what, external: &ExternalId| About {
        external: Some(external.clone()),
        ..of(what)
    };
    match said {
        FromCreator::CreatorRegister { .. } => of("creator_register"),
        FromCreator::ListDone { .. } => of("list_done"),
        FromCreator::Unsupported { .. } => of("unsupported"),
        FromCreator::RunResumed { at, .. } => run("run_resumed", at),
        FromCreator::BlockStarted { at, .. } => run("block_started", at),
        FromCreator::BlockFailed { at, .. } => run("block_failed", at),
        FromCreator::BlockWithdraw { at, .. } => run("block_withdraw", at),
        FromCreator::BlockRebind { at, .. } => run("block_rebind", at),
        FromCreator::AnswerTaken { at, .. } => run("answer_taken", at),
        FromCreator::BlockAnnounce { announce, .. } => {
            external("block_announce", &announce.external)
        }
        FromCreator::BlockWithdrawExternal { external: id, .. } => {
            external("block_withdraw_external", id)
        }
        FromCreator::StartReview { request: n, .. } => request("start_review", n),
        FromCreator::BlockResult { request: n, .. } => request("block_result", n),
        FromCreator::BlockCut { request: n, .. } => request("block_cut", n),
        FromCreator::BlockSaved { request: n, .. } => request("block_saved", n),
    }
}

const fn name(report: &Report) -> &'static str {
    match report {
        Report::BlockEnded { .. } => "block_ended",
        Report::BlockLost => "block_lost",
        Report::BlockStatus(_) => "block_status",
        Report::BlockOutput { .. } => "block_output",
        Report::BlockKeep { .. } => "block_keep",
        Report::BlockEvent { .. } => "block_event",
        Report::BlockAsk(_) => "block_ask",
        Report::BlockUnask { .. } => "block_unask",
        Report::InputTaken { .. } => "input_taken",
    }
}

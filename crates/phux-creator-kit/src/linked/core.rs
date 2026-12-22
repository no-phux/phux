//! Core, as a linked creator's ports reach it: everything becomes a message.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use phux_core::OperationId;
use phux_core::block::{BlockKey, BlockRef, CreatorGeneration, ExternalId};
use phux_resource::creator::{
    Announce, Announced, BlockIo, Body, CoreSide, Cut, CutWhy, FromCreator, InputVerdict, Item,
    Local, Refused, Report, Reported, RunAt, StreamSide, Tag, ToCore, ToCreator, Withdrawn,
};
use tokio::sync::{mpsc, oneshot};

/// Core, as the creator's ports reach it.
#[derive(Debug)]
pub(super) struct Core {
    pub(super) say: mpsc::UnboundedSender<ToCore>,
    pub(super) announcing: Mutex<BTreeMap<ExternalId, Announcing>>,
}

/// An announcement core has not answered.
#[derive(Debug)]
pub(super) struct Announcing {
    pub(super) generation: CreatorGeneration,
    pub(super) io: Arc<dyn BlockIo>,
    pub(super) answer: oneshot::Sender<Result<Announced, Refused>>,
}

impl Core {
    pub(super) fn said(&self, message: FromCreator) {
        self.queue(ToCore::Said(message));
    }

    /// Queue a message. Nobody hears it once the link is gone.
    fn queue(&self, message: ToCore) {
        drop(self.say.send(message));
    }

    pub(super) fn judged(&self, at: RunAt, operation: OperationId, verdict: InputVerdict) {
        self.report(at, Report::InputTaken { operation, verdict });
    }

    pub(super) fn waiting(&self) -> std::sync::MutexGuard<'_, BTreeMap<ExternalId, Announcing>> {
        let waiting = self.announcing.lock();
        waiting.unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn unsupported(&self, line: &str) {
        use phux_resource::creator::LineError;
        if let Err(LineError::Unsupported { what, request }) = ToCreator::from_line(line) {
            self.said(FromCreator::Unsupported { what, request });
        }
    }
}

impl CoreSide for Core {
    fn report(&self, at: RunAt, report: Report) {
        self.queue(ToCore::Reported(Reported { at, report }));
    }

    fn stream(&self, at: RunAt, output: &Tag) -> Arc<dyn StreamSide> {
        Arc::new(StreamOut {
            at,
            output: output.clone(),
            say: self.say.clone(),
        })
    }

    fn announce(
        &self,
        generation: CreatorGeneration,
        announce: Announce,
        io: Arc<dyn BlockIo>,
    ) -> Local<Result<Announced, Refused>> {
        let (answer, recv) = oneshot::channel();
        let waiting = Announcing {
            generation,
            io,
            answer,
        };
        self.waiting().insert(announce.external.clone(), waiting);
        self.said(FromCreator::BlockAnnounce {
            generation,
            announce: Box::new(announce),
        });
        Box::pin(async move {
            let answer = recv.await;
            answer.unwrap_or_else(|_| Err(Refused::new("core went away")))
        })
    }

    fn withdraw(&self, at: RunAt, why: Withdrawn) {
        self.said(FromCreator::BlockWithdraw { at, why });
    }

    fn withdraw_external(
        &self,
        generation: CreatorGeneration,
        external: ExternalId,
        why: Withdrawn,
    ) {
        self.said(FromCreator::BlockWithdrawExternal {
            generation,
            external,
            why,
        });
    }

    fn rebind(&self, at: RunAt, bound_to: Option<BlockKey>, runs_in: Option<BlockRef>) {
        self.said(FromCreator::BlockRebind {
            at,
            bound_to,
            runs_in,
        });
    }

    fn list_done(&self, generation: CreatorGeneration) {
        self.said(FromCreator::ListDone { generation });
    }
}

#[derive(Debug)]
pub(super) struct StreamOut {
    at: RunAt,
    output: Tag,
    pub(super) say: mpsc::UnboundedSender<ToCore>,
}

impl StreamOut {
    fn add(&self, item: Item) {
        let report = Report::BlockOutput {
            output: self.output.clone(),
            item,
        };
        let at = self.at;
        drop(self.say.send(ToCore::Reported(Reported { at, report })));
    }
}

impl StreamSide for StreamOut {
    fn chunk(&self, seq: u64, body: Body) {
        self.add(Item::Chunk { seq, body });
    }

    fn cut(&self, why: CutWhy, cut: Cut) {
        self.add(Item::Cut { why, cut });
    }
}

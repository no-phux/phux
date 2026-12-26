//! The other end of a built-in creator: what it says through its ports.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use phux_core::block::{BlockKey, BlockRef, CreatorGeneration, ExternalId};
use phux_resource::creator::{
    Announce, Announced, BlockIo, Body, CoreSide, Cut, CutWhy, FromCreator, Local, Refused, Report,
    Reported, RunAt, StreamSide, Tag, ToCore, Withdrawn,
};
use tokio::sync::oneshot;

use super::super::said::Queue;

#[derive(Debug)]
pub(super) struct Announcing {
    pub(super) generation: CreatorGeneration,
    pub(super) io: Arc<dyn BlockIo>,
    pub(super) answer: oneshot::Sender<Result<Announced, Refused>>,
}

/// Core, as the creator's ports reach it: everything is queued.
#[derive(Debug)]
pub(super) struct Core {
    pub(super) queue: Arc<Queue>,
    pub(super) announcing: Mutex<BTreeMap<ExternalId, Announcing>>,
}

impl Core {
    pub(super) fn said(&self, message: FromCreator) {
        self.queue.add(ToCore::Said(message));
    }

    pub(super) fn waiting(&self) -> MutexGuard<'_, BTreeMap<ExternalId, Announcing>> {
        let waiting = self.announcing.lock();
        waiting.unwrap_or_else(PoisonError::into_inner)
    }
}

impl CoreSide for Core {
    fn report(&self, at: RunAt, report: Report) {
        self.queue.add(ToCore::Reported(Reported { at, report }));
    }

    fn stream(&self, at: RunAt, output: &Tag) -> Arc<dyn StreamSide> {
        Arc::new(Stream {
            at,
            output: output.clone(),
            queue: self.queue.clone(),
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
            answer.unwrap_or_else(|_| Err(Refused::new("it was announced again meanwhile")))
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
struct Stream {
    at: RunAt,
    output: Tag,
    queue: Arc<Queue>,
}

impl StreamSide for Stream {
    fn chunk(&self, seq: u64, body: Body) {
        self.queue.add_chunk(self.at, &self.output, seq, body);
    }

    fn cut(&self, why: CutWhy, cut: Cut) {
        self.queue.add_cut(self.at, &self.output, why, cut);
    }
}

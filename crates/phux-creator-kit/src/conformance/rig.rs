//! The core under test and the tapped line to it.

use std::cell::Cell;
use std::fmt::Write as _;
use std::time::Duration;

use phux_core::OperationId;
use phux_core::block::{Attribution, Block, BlockKey, CreatorName, Run, RunId, RunState};
use phux_resource::creator::{Answer, Ask, LogRecord, Reply, Tag};

use crate::PATIENCE;
use crate::core::Core;
use crate::subject::Subject;
use crate::tap::Tap;

pub(super) struct Rig<C> {
    pub(super) core: C,
    pub(super) tap: Tap,
    name: CreatorName,
    connection: Cell<Option<u64>>,
    next: Cell<u64>,
}

impl<C: Core> Rig<C> {
    pub(super) fn new(core: C, name: CreatorName) -> Self {
        Self {
            core,
            tap: Tap::default(),
            name,
            connection: Cell::new(None),
            next: Cell::new(1),
        }
    }

    /// Connect the creator. An old connection is left as it is.
    pub(super) fn connect(&self, subject: &impl Subject) {
        let line = self.tap.connect(subject.connect());
        let connection = self.core.connect(&self.name, subject.form(), line);
        self.connection.set(Some(connection));
    }

    pub(super) const fn connection(&self) -> Option<u64> {
        self.connection.get()
    }

    pub(super) fn cut(&self) {
        if let Some(connection) = self.connection.take() {
            self.core.cut(connection);
        }
    }

    pub(super) fn is_up(&self) -> bool {
        let connection = self.connection.get();
        connection.is_some_and(|connection| self.core.is_connected(connection))
    }

    /// Wait until `ready` gives a value.
    pub(super) async fn until<T>(
        &self,
        what: &str,
        ready: impl Fn(&Self) -> Option<T>,
    ) -> Result<T, String> {
        let wait = async {
            loop {
                if let Some(value) = ready(self) {
                    return value;
                }
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        };
        let found = tokio::time::timeout(PATIENCE, wait).await;
        found.map_err(|_| format!("never happened: {what}"))
    }

    /// Wait until everything that was on its way arrived, with all that came
    /// of it. What is seen after that is the state, however slow a creator or
    /// the machine is.
    ///
    /// First some time passes, for what a creator does by itself or not in
    /// the order it was asked. Nothing but time shows that, so a slow one may
    /// do it unseen. It can not fail for being slow.
    pub(super) async fn settle(&self) {
        self.pause().await;
        if self.connection.get().is_some() {
            self.tap.quiet().await;
        }
    }

    /// Let some time pass. Good only for a check that passes when nothing
    /// happened yet.
    pub(super) async fn pause(&self) {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    /// Wait until the creator said what became of a run whose block was
    /// closed, and how it said so. Whatever it says after that it says
    /// knowing of the close.
    pub(super) async fn settled(&self, block: BlockKey) -> Result<String, String> {
        let settled = |host: &Self| {
            let settled = host.tap.settled().into_iter();
            settled.rev().find(|(settled, _)| *settled == block)
        };
        let what = "it said what became of the run";
        self.until(what, settled).await.map(|(_, how)| how)
    }

    /// A new name for one request.
    pub(super) fn operation(&self) -> OperationId {
        let n = self.next.replace(self.next.get() + 1);
        let mut bytes = [0x0c; 16];
        bytes[8..].copy_from_slice(&n.to_be_bytes());
        OperationId::from_bytes(bytes)
    }

    /// Say `reply` to the current revision of a question.
    pub(super) fn reply_to(&self, ask: &Ask, reply: Reply, by: Attribution) -> Answer {
        Answer {
            ask: ask.id.clone(),
            revision: ask.revision,
            operation: self.operation(),
            by,
            reply: reply.into(),
        }
    }

    pub(super) fn block(&self, block: BlockKey) -> Option<Block> {
        self.core.model().block(block).cloned()
    }

    pub(super) fn run(&self, block: BlockKey) -> Option<Run> {
        Some(self.block(block)?.run?.known)
    }

    /// Every block of the creator, by key.
    pub(super) fn blocks(&self) -> Vec<Block> {
        let model = self.core.model();
        let blocks = model.blocks();
        blocks
            .filter(|block| block.made_by.creator == self.name)
            .cloned()
            .collect()
    }

    pub(super) fn asks(&self, block: BlockKey) -> Vec<Ask> {
        self.core.heard(block).asks
    }

    pub(super) fn log(&self, block: BlockKey, output: &Tag) -> Vec<LogRecord> {
        self.core.log(block, output)
    }

    /// Numbers missing between a log's records, or before the first.
    pub(super) fn gaps(&self, block: BlockKey, output: &Tag) -> Vec<(u64, u64)> {
        let mut last = 0;
        let mut gaps = Vec::new();
        for record in self.log(block, output) {
            if record.seq > last + 1 {
                gaps.push((last + 1, record.seq - 1));
            }
            last = record.seq;
        }
        gaps
    }

    /// Runs whose block is gone and which nobody has answered for.
    pub(super) fn owed_stops(&self) -> Vec<(BlockKey, RunId)> {
        let model = self.core.model();
        let stops = model.stops();
        stops.map(|stop| (stop.block, stop.run.id)).collect()
    }

    /// Runs of the creator that look alive and that this registration does
    /// not hold.
    pub(super) fn orphans(&self) -> Vec<BlockKey> {
        let holder = self.tap.generation();
        let blocks = self.blocks();
        let orphans = blocks.iter().filter(|block| {
            let run = block.run.as_ref();
            run.is_some_and(|run| {
                let alive = matches!(
                    run.state,
                    RunState::Starting | RunState::Running | RunState::Stopping
                );
                alive && Some(run.generation) != holder
            })
        });
        orphans.map(|block| block.key).collect()
    }

    /// Everything known of the creator's blocks that a read may not change,
    /// in a form that only compares.
    pub(super) fn fingerprint(&self) -> String {
        let flavors = self.tap.declaration().map(|declared| declared.flavors);
        let outputs = flavors
            .into_iter()
            .flatten()
            .flat_map(|flavor| flavor.outputs);
        let outputs: Vec<_> = outputs.map(|output| output.name).collect();
        let mut all = String::new();
        for block in self.blocks() {
            let heard = self.core.heard(block.key);
            let logs: Vec<_> = outputs
                .iter()
                .map(|output| {
                    let stream = self.core.stream(block.key, output);
                    (self.log(block.key, output).len(), stream)
                })
                .collect();
            let _ = writeln!(all, "{block:?} {heard:?} {logs:?}");
        }
        all
    }
}

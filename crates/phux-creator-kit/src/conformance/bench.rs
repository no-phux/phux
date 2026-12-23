//! What every check needs: a core, the creator on it, and one block.

use phux_core::OperationId;
use phux_core::block::{BlockKey, CreatorName, Opaque, RunId, RunState};
use phux_resource::creator::{CallFailed, Stop};

use super::Stopped;
use super::rig::Rig;
use crate::core::{Core, Use};
use crate::host::owner;
use crate::subject::{MethodSample, Opens, Samples, Subject};
use crate::tap::Trouble;

/// What a check says.
pub(super) type Checked = Result<(), Stopped>;

pub(super) struct Bench<S, C> {
    pub(super) host: Rig<C>,
    pub(super) subject: S,
    pub(super) name: CreatorName,
    pub(super) samples: Samples,
}

impl<S: Subject, C: Core> Bench<S, C> {
    pub(super) fn new(core: C, subject: S) -> Self {
        Self {
            host: Rig::new(core, subject.creator()),
            name: subject.creator(),
            samples: subject.samples(),
            subject,
        }
    }

    /// Connect the creator and wait until its list is done.
    pub(super) async fn connect(&self) -> Checked {
        self.host.connect(&self.subject);
        let listed = |host: &Rig<C>| host.tap.listed().then_some(());
        self.host
            .until("the creator listed what it has", listed)
            .await?;
        self.host.settle().await;
        Ok(())
    }

    /// Connect a creator that disappears once `lines` of its lines arrived.
    pub(super) async fn connect_until(&self, lines: usize) {
        self.host.tap.trouble(Trouble::After(lines));
        self.host.connect(&self.subject);
        self.host.settle().await;
        self.cut();
    }

    /// Cut the connection without a word.
    pub(super) fn cut(&self) {
        self.host.cut();
    }

    /// Connect, and get one running block that has said all it says at first.
    pub(super) async fn block(&self) -> Result<(BlockKey, RunId), Stopped> {
        self.connect().await?;
        self.a_block().await
    }

    /// One running block of a creator that is connected.
    pub(super) async fn a_block(&self) -> Result<(BlockKey, RunId), Stopped> {
        let found = self.found_or_opened().await;
        self.host.settle().await;
        found
    }

    async fn found_or_opened(&self) -> Result<(BlockKey, RunId), Stopped> {
        if let Some(Opens { flavor, good, .. }) = &self.samples.opens {
            let opened = self.host.core.open(&self.name, flavor, good.clone(), None);
            return opened
                .await
                .map_err(|failed| Stopped::Failed(failed.to_string()));
        }
        let blocks = self.host.blocks();
        let first = blocks.iter().find_map(|block| {
            let run = block.run.as_ref()?;
            (run.state == RunState::Running).then_some((block.key, run.id))
        });
        first.ok_or_else(|| Stopped::Failed("it opens nothing and announced nothing".to_owned()))
    }

    pub(super) fn opens(&self) -> Result<Opens, Stopped> {
        need(self.samples.opens.clone(), "it opens nothing")
    }

    /// End a run now, and wait for its end.
    pub(super) async fn end(&self, block: BlockKey, run: RunId, how: Stop) -> Checked {
        self.host.core.stop(block, how);
        let ended = |host: &Rig<C>| host.core.ended(block, run);
        self.host.until("the run ended", ended).await?;
        Ok(())
    }

    /// Use a method as the owner, the way its effect asks for.
    pub(super) async fn call(
        &self,
        block: BlockKey,
        sample: &MethodSample,
        operation: Option<OperationId>,
    ) -> Result<Opaque, CallFailed> {
        let operation = operation.unwrap_or_else(|| self.host.operation());
        let asked = self
            .host
            .core
            .ask(&self.name, Some(block), used(sample), Some(operation));
        asked.await
    }
}

pub(super) fn used(sample: &MethodSample) -> Use {
    Use {
        method: sample.method.clone(),
        args: sample.args.clone(),
        from: owner(),
    }
}

/// `value`, or a reason to skip the check.
pub(super) fn need<T>(value: Option<T>, why: &str) -> Result<T, Stopped> {
    value.ok_or_else(|| Stopped::Skipped(why.to_owned()))
}

/// Fail with `why` unless `holds`.
pub(super) fn ensure(holds: bool, why: impl Into<String>) -> Checked {
    if holds {
        return Ok(());
    }
    Err(Stopped::Failed(why.into()))
}

pub(super) fn worked<T>(result: Result<T, impl std::fmt::Display>) -> Result<T, Stopped> {
    result.map_err(|error| Stopped::Failed(error.to_string()))
}

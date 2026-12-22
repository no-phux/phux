//! What every check needs: a host, the creator on it, and one block.

use phux_core::OperationId;
use phux_core::block::{BlockKey, CreatorName, Opaque, RunId, RunState};
use phux_resource::creator::CallFailed;

use super::Stopped;
use crate::host::{Connected, Host, Use, owner};
use crate::subject::{Form, MethodSample, Opens, Samples, Subject};

/// What a check says.
pub(super) type Checked = Result<(), Stopped>;

pub(super) struct Bench<S> {
    pub(super) host: Host,
    pub(super) subject: S,
    pub(super) name: CreatorName,
    pub(super) samples: Samples,
    connected: Option<Connected>,
}

impl<S: Subject> Bench<S> {
    pub(super) fn new(subject: S) -> Self {
        Self {
            host: Host::new(),
            name: subject.creator(),
            samples: subject.samples(),
            subject,
            connected: None,
        }
    }

    /// Connect the creator and wait until its list is done.
    pub(super) async fn connect(&mut self) -> Checked {
        let link = self.subject.connect();
        let connected = match self.subject.form() {
            Form::Linked => self.host.connect_linked(&self.name, link),
            Form::Outside => self.host.connect(&self.name, link),
        };
        let listed = |host: &Host| host.has_listed(&connected).then_some(());
        self.host
            .until("the creator listed what it has", listed)
            .await?;
        self.connected = Some(connected);
        Ok(())
    }

    /// Connect a program that disappears once `lines` of its lines arrived.
    pub(super) async fn connect_until(&mut self, lines: usize) {
        let link = self.subject.connect();
        let connected = self.host.connect_until(&self.name, link, lines);
        self.host.settle().await;
        self.connected = Some(connected);
        self.cut();
    }

    /// Cut the connection without a word.
    pub(super) fn cut(&mut self) {
        if let Some(connected) = self.connected.take() {
            self.host.cut(&connected);
        }
    }

    /// Forget the connection without cutting it, as when the other end is
    /// dead and nobody noticed.
    pub(super) const fn leave_open(&mut self) -> Option<Connected> {
        self.connected.take()
    }

    /// Connect, and get one running block.
    pub(super) async fn block(&mut self) -> Result<(BlockKey, RunId), Stopped> {
        self.connect().await?;
        self.a_block().await
    }

    /// One running block of a creator that is connected.
    pub(super) async fn a_block(&self) -> Result<(BlockKey, RunId), Stopped> {
        if let Some(Opens { flavor, good, .. }) = &self.samples.opens {
            let opened = self.host.open(&self.name, flavor, good.clone(), None).await;
            return opened.map_err(|failed| Stopped::Failed(failed.to_string()));
        }
        let blocks = self.host.blocks_of(&self.name);
        let first = blocks.iter().find_map(|block| {
            let run = block.run.as_ref()?;
            (run.state == RunState::Running).then_some((block.key, run.id))
        });
        first.ok_or_else(|| Stopped::Failed("it opens nothing and announced nothing".to_owned()))
    }

    pub(super) fn opens(&self) -> Result<Opens, Stopped> {
        need(self.samples.opens.clone(), "it opens nothing")
    }

    /// Wait for a run's end.
    pub(super) async fn end(&self, block: BlockKey, run: RunId) -> Checked {
        let ended = |host: &Host| host.ended(block, run);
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
        self.host.call(block, used(sample), operation).await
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

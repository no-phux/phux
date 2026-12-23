//! The host as a core the checks can run against.

use phux_core::OperationId;
use phux_core::block::{BlockKey, CreatorName, FlavorName, Model, Opaque, Outcome, RunId};
use phux_resource::creator::{
    Answer, AnswerVerdict, CallFailed, Cut, Input, InputVerdict, Local, LogRecord, OpenView,
    Refused, Review, Size, StartFailed, Stop, Tag, ViewFailed,
};

use super::Host;
use crate::core::{Core, Heard, Restart, Use};
use crate::link::Link;
use crate::subject::Form;

/// A method of the host as a future of its own.
macro_rules! later {
    ($self:ident, |$host:ident| $work:expr) => {{
        let $host = $self.clone();
        Box::pin(async move { $work })
    }};
}

impl Core for Host {
    fn connect(&self, name: &CreatorName, form: Form, link: Link) -> u64 {
        let connected = match form {
            Form::Linked => self.connect_linked(name, link),
            Form::Outside => Self::connect(self, name, link),
        };
        u64::from(connected.id)
    }

    fn cut(&self, connection: u64) {
        self.with(|state| {
            if let Ok(id) = u32::try_from(connection) {
                state.gone(id);
            }
        });
    }

    fn is_connected(&self, connection: u64) -> bool {
        self.see(|state| state.conns.keys().any(|id| u64::from(*id) == connection))
    }

    fn restart(&self, how: Restart) -> Local<Result<(), Refused>> {
        later!(self, |host| Self::restart(&host, how, |_| ()))
    }

    fn model(&self) -> Model {
        Self::model(self)
    }

    fn written(&self) -> String {
        // Printing hides what a creator keeps, and this looks for a name.
        let kept: Vec<_> = self.see(|state| {
            let kept = state.kept.values();
            kept.map(|kept| String::from_utf8_lossy(&kept.bytes).into_owned())
                .collect()
        });
        format!("{:?} {kept:?}", self.stored())
    }

    fn ended(&self, block: BlockKey, run: RunId) -> Option<Outcome> {
        Self::ended(self, block, run)
    }

    fn heard(&self, block: BlockKey) -> Heard {
        self.see(|state| {
            let live = state.live.get(&block);
            live.map_or_default(|live| Heard {
                status: live.status.clone(),
                asks: live.asks.values().cloned().collect(),
                snapshots: live.snapshots.clone(),
                kept: state.kept.get(&block).cloned(),
            })
        })
    }

    fn log(&self, block: BlockKey, output: &Tag) -> Vec<LogRecord> {
        Self::log(self, block, output.as_str())
    }

    fn stream(&self, block: BlockKey, output: &Tag) -> (u64, Vec<u8>) {
        Self::stream(self, block, output.as_str())
    }

    fn open(
        &self,
        creator: &CreatorName,
        flavor: &FlavorName,
        options: Opaque,
        saved: Option<Opaque>,
    ) -> Local<Result<(BlockKey, RunId), StartFailed>> {
        let (creator, flavor) = (creator.clone(), flavor.clone());
        later!(self, |host| {
            Self::open(&host, &creator, &flavor, options, saved).await
        })
    }

    fn review(
        &self,
        creator: &CreatorName,
        flavor: &FlavorName,
        saved: Opaque,
    ) -> Local<Result<Review, Refused>> {
        let (creator, flavor) = (creator.clone(), flavor.clone());
        later!(self, |host| {
            Self::review(&host, &creator, &flavor, saved).await
        })
    }

    fn ask(
        &self,
        creator: &CreatorName,
        of: Option<BlockKey>,
        used: Use,
        operation: Option<OperationId>,
    ) -> Local<Result<Opaque, CallFailed>> {
        let creator = creator.clone();
        later!(self, |host| match (of, operation) {
            (None, operation) => host.ask_of(&creator, used, operation).await,
            (Some(block), None) => host.read(block, used).await,
            (Some(block), Some(operation)) => host.call(block, used, operation).await,
        })
    }

    fn answer(&self, block: BlockKey, answer: Answer) -> Local<AnswerVerdict> {
        later!(self, |host| Self::answer(&host, block, answer).await)
    }

    fn input(&self, block: BlockKey, input: Input) -> Local<Option<InputVerdict>> {
        later!(self, |host| {
            let verdict = Self::input(&host, block, input).await;
            verdict.ok().flatten()
        })
    }

    fn view(&self, block: BlockKey, view: OpenView) -> Local<Result<Cut, ViewFailed>> {
        later!(self, |host| Self::view(&host, block, view).await)
    }

    fn save(&self, block: BlockKey) -> Local<Result<Option<Opaque>, Refused>> {
        later!(self, |host| Self::save(&host, block).await)
    }

    fn resize(&self, block: BlockKey, size: Size) {
        Self::resize(self, block, size);
    }

    fn stop(&self, block: BlockKey, how: Stop) {
        Self::stop(self, block, how);
    }

    fn close(&self, block: BlockKey) -> Result<(), Refused> {
        Self::close(self, block)
    }

    fn place(&self, block: BlockKey) -> Result<(), Refused> {
        Self::place(self, block)
    }
}

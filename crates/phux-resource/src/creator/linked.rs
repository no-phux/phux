//! The contract as a creator linked into the server implements it.

use std::fmt::Debug;
use std::future::Future;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use phux_core::ProcIdentity;
use phux_core::block::{Alias, BlockRef, FlavorName, Opaque, RunId};
use serde::{Deserialize, Serialize};

use super::access::Access;
use super::ask::{Answer, AnswerVerdict};
use super::call::{Call, CallFailed, StartFailed};
use super::declare::{Contributed, Declaration};
use super::input::{FastPort, Input, InputVerdict};
use super::output::{OpenView, ViewFailed, ViewStart};
use super::port::{BlockPort, CreatorPort, Gone};
use super::tag::Tag;
use super::values::{Refused, Size, StartHints, StartSummary, Stop};

/// Work awaited on the server's own thread, after its state lock is
/// released. It need not be `Send`: an engine that can't leave its thread
/// can still be waited for.
pub type Local<T> = Pin<Box<dyn Future<Output = T>>>;

/// Makes blocks of its flavors.
///
/// `Send + Sync` because the state that holds it is also read by the input
/// thread. An engine that is not `Send` lives in a task of its own on the
/// server's thread, and this is only a handle to it.
///
/// Every request is about something core has already committed. The answers
/// change the record; they never decide whether it exists.
pub trait Creator: Send + Sync + Debug {
    /// What it offers. The same answer every time.
    fn declare(&self) -> Declaration;

    /// It is registered, and this is what it may do from now on. A creator
    /// with things that already exist announces them now and then says the
    /// list is done; one without has nothing to do here.
    fn registered(&self, core: CreatorPort);

    /// Start a run. Core calls it once per run; repeating the same block and
    /// run gives the same answer and starts nothing more. `core` may be used
    /// before the answer is given.
    fn start(&self, start: Start, core: BlockPort) -> Local<Result<Started, StartFailed>>;

    /// Say what a block with these options would run, without starting
    /// anything. `kept` is what an earlier run of it kept
    /// ([`BlockPort::keep`](super::BlockPort::keep)). The options in the answer
    /// are what is then started, so they may say how to go on.
    ///
    /// # Errors
    ///
    /// [`Refused`] for options that can't run any more.
    fn review(
        &self,
        flavor: &FlavorName,
        options: &Opaque,
        kept: Option<&Opaque>,
    ) -> Result<Review, Refused>;

    /// Take back a run the server carried through an upgrade. The run is
    /// already this registration's, so `core` may be used at once. An error
    /// means nobody holds the run any more, not that it ended: core marks it
    /// lost.
    fn resume(&self, resume: Resume, core: BlockPort) -> Local<Result<Started, StartFailed>>;

    /// Use a method on the creator itself.
    fn call(&self, call: Call) -> Local<Result<Opaque, CallFailed>>;
}

/// A run to start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Start {
    /// The block.
    pub block: BlockRef,
    /// Its short name (`@7`), for a program that has to say where it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<Alias>,
    /// The run.
    pub run: RunId,
    /// What to make: always a flavor the creator declared.
    pub flavor: FlavorName,
    /// The plugin's flavor it was asked for by, when that stands on
    /// `flavor`. For showing; `flavor` and `options` say everything.
    #[serde(default)]
    pub contributed: Option<Contributed>,
    /// How: exactly the bytes that were asked for or reviewed.
    #[serde(with = "super::text::opaque")]
    pub options: Opaque,
    /// What an earlier run saved.
    #[serde(default, with = "super::text::opaque_or_none")]
    pub saved: Option<Opaque>,
    /// Its size, when a viewer has one and this start is not a repeat.
    #[serde(default)]
    pub size: Option<Size>,
    /// Where it was opened.
    #[serde(default)]
    pub hints: StartHints,
    /// This run's own way into phux, for the program it starts. Each time a
    /// start is repeated it is another one.
    #[serde(default)]
    pub access: Option<Access>,
    /// What is started uses ssh keys through this (`SSH_AUTH_SOCK`): those of
    /// whoever lends theirs. Only for a flavor that
    /// [uses it](super::Flavor::uses_ssh_keys), where the config allows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_keys: Option<PathBuf>,
}

/// A run to take back.
#[derive(Debug)]
pub struct Resume {
    /// The run, as it was started.
    pub start: Start,
    /// What the old server process handed over.
    pub carried: Carried,
}

/// What must survive the server replacing itself.
///
/// Descriptors are listed apart from the bytes, and the bytes name one only
/// by its place in the list: core has to keep each open through the change
/// and close what nobody takes, and it can't read the bytes.
#[derive(Debug)]
pub struct Carried {
    /// The creator's own state.
    pub state: Opaque,
    /// Open descriptors.
    pub fds: Vec<OwnedFd>,
    /// What gives the run back.
    pub hold: Hold,
}

/// Held from the moment a run is carried until the next server process has it.
///
/// That process may never come. Dropping this gives the run back then: it goes
/// on where it was, for the same server, and nothing of it is lost.
#[derive(Default)]
pub struct Hold(Option<Box<dyn FnOnce() + Send>>);

impl Hold {
    /// One that calls `back` when it is dropped.
    #[must_use]
    pub fn new(back: impl FnOnce() + Send + 'static) -> Self {
        Self(Some(Box::new(back)))
    }

    /// The run is the next one's, and is never given back.
    pub fn taken(mut self) {
        self.0 = None;
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        if let Some(back) = self.0.take() {
            back();
        }
    }
}

impl std::fmt::Debug for Hold {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Hold").field(&self.0.is_some()).finish()
    }
}

/// What saved options would run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    /// What will really run. It may differ from what was saved, and only
    /// these exact bytes are started.
    #[serde(with = "super::text::opaque")]
    pub options: Opaque,
    /// What a person is shown.
    pub summary: StartSummary,
    /// Whether the owner must agree first.
    pub needs_owner: bool,
}

/// A run that started.
#[derive(Debug, Clone)]
pub struct Started {
    /// The way to reach it.
    pub io: Arc<dyn BlockIo>,
    /// The fast way in, for one that is typed into. It is part of the start
    /// and not asked for later, so there is exactly one per run.
    pub fast: Option<FastPort>,
    /// Its process, when there is one.
    pub proc: Option<ProcIdentity>,
}

/// One run, as core drives it. Nothing here may block: what takes time is
/// awaited.
pub trait BlockIo: Send + Sync + Debug {
    /// Take input. `None` when what became of it will be reported later
    /// ([`BlockPort::input_taken`]). It never waits and never calls into
    /// core.
    fn input(&self, input: Input) -> Option<InputVerdict>;

    /// Take a new size, in the flavor's unit.
    ///
    /// # Errors
    ///
    /// [`Refused`] for one it can't be.
    fn resize(&self, size: Size) -> Result<(), Refused>;

    /// Whether anyone looks at an output now. One nobody looks at need not be
    /// drawn, and everything else goes on
    /// ([`BlockWatched`](super::ToCreator::BlockWatched)).
    fn watched(&self, output: &Tag, watched: bool) {
        let _ = (output, watched);
    }

    /// Use a method on this block.
    fn call(&self, call: Call) -> Local<Result<Opaque, CallFailed>>;

    /// Take an answer to a question it asked.
    fn answer(&self, answer: Answer) -> Local<AnswerVerdict>;

    /// What a later run needs to go on from here, at most
    /// [`phux_core::block::MAX_SAVED_BYTES`]. `None` when there is nothing.
    fn save(&self) -> Local<Result<Option<Opaque>, Refused>>;

    /// Stop. The end is reported like any other end.
    fn stop(&self, how: Stop);

    /// Its block is gone, so nobody can see or stop it from here any more.
    ///
    /// A run core asked for ends now, the way `gone` says, and reports it. One
    /// the creator announced was there before phux and may go on: then it is
    /// withdrawn ([`CreatorPort::withdraw`]). Core keeps the stop on record
    /// until it hears one of the two, and asks again after a restart. Nothing
    /// else about the run is heard.
    fn closed(&self, gone: Gone);

    /// Serve one viewer of a stream.
    fn view(&self, open: OpenView) -> Local<Result<ViewStart, ViewFailed>>;

    /// What must survive the server replacing itself. `None` when nothing
    /// has to: it is announced again instead, or it ends. Of a run that is over
    /// that is what a viewer still sees of it. From here on the
    /// run takes no more of what its program says, or that would be lost, until
    /// its [`Hold`] gives it back.
    fn carry(&self) -> Local<Result<Option<Carried>, Refused>> {
        Box::pin(std::future::ready(Ok(None)))
    }
}

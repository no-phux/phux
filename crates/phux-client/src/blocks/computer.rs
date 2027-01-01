//! [`Computer`]: a server that a program which draws looks at.

mod hearing;
mod inner;
mod keep;
pub(super) mod owed;
mod records;
mod serve;
mod stand_in;

use std::cell::Cell;
use std::sync::Arc;
use std::time::Duration;

use phux_client_core::blocks::Request;
use phux_client_runtime::Target;
use phux_client_runtime::reconnect::Ladder;
use phux_core::SessionKey;
use phux_protocol::Version;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::server::{Failed, ToClient};

pub use records::Records;
pub use stand_in::StandIn;

use inner::{Inner, Left};
use keep::Keep;

/// Called from another thread when there is something new to look at, and not
/// again before [`Computer::news`] was. No lock is held meanwhile.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// How a computer can be reached now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// It is being looked for. `why` the last try did not reach it, for a
    /// person.
    Looking {
        /// Absent on the first try.
        why: Option<String>,
    },
    /// It answers.
    Here(Welcome),
    /// Only a 1.x server answers there.
    Old,
    /// It does not let this device in, in its own words. Nobody tries again
    /// before [`Computer::look`].
    Refused(String),
}

/// What a server said of itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Welcome {
    /// The host, in every [`wire::BlockRef`] to one of its own blocks.
    pub host: wire::HostKey,
    /// This client's number there.
    pub client: u32,
    /// Who it knows this person to be.
    pub you: Option<Arc<wire::Attribution>>,
    /// The version of the protocol.
    pub protocol: Version,
    /// The program's version, to show.
    pub version: String,
    /// How many [`ask::Input`]s that are typing came on the connection before.
    /// Nothing more of them is taken, so what is left of them is lost.
    /// `None`: there was none, or the server can't tell.
    pub typed: Option<u64>,
    /// Whether a 1.x server also runs there, with what was started in it. The
    /// client of 1.x reaches it as it always did.
    pub old_too: bool,
}

/// What happened, in order.
#[derive(Debug)]
pub enum News {
    /// A new connection is there. No view of the one before is open.
    Here,
    /// It is gone, and is made again by itself where that can help.
    Away,
    /// The [`Records`] changed.
    Records,
    /// What became of something that was asked for with [`Computer::once`].
    Became {
        /// Its name.
        operation: wire::OperationId,
        /// What.
        how: Became,
    },
    /// Anything else that the server said: about views, and answers to
    /// [`Computer::say`].
    Said(Box<ToClient>),
}

/// What became of something that was to be done once.
#[derive(Debug)]
pub enum Became {
    /// It is done. For a change of blocks, what it did.
    Done(Option<Box<wire::Applied>>),
    /// The server did not do it, and says why.
    Refused(Box<Failed>),
    /// Whoever asked did not take the answer, for this reason.
    NotTaken(String),
    /// It was not sent, for this reason.
    NotSent(String),
    /// Nobody can tell. Asking again could do it twice, so say so to the
    /// person.
    Unknown(String),
}

/// Something to be done exactly once.
#[derive(Debug, Clone)]
pub enum Once {
    /// Change blocks, tabs or sessions.
    Change(Request),
    /// Put input into a block. It goes in after what was asked before it.
    Input {
        /// The block.
        block: wire::BlockRef,
        /// The run it was typed for, as the open view names it. It goes into
        /// no other.
        run: wire::RunId,
        /// What kind of input it is.
        act: ask::Act,
        /// The input, in a format the block takes.
        input: wire::Opaque,
    },
    /// Answer a question.
    Answer {
        /// The block that asks.
        block: wire::BlockRef,
        /// The question.
        ask: wire::AskId,
        /// Its revision that was read.
        revision: u64,
        /// The answer.
        reply: wire::Reply,
    },
    /// Have a block do something that its creator offers.
    Call {
        /// The block.
        block: wire::BlockRef,
        /// What.
        method: String,
        /// What for, in a format that it takes.
        args: wire::Opaque,
    },
    /// Decide what waits for the owner's yes.
    Decide {
        /// The [`Approval::id`](phux_protocol::approvals::Approval::id).
        id: String,
        /// Whether it may be done, once.
        approve: bool,
    },
}

/// How to try.
#[derive(Debug, Clone, Copy)]
pub struct Tries {
    /// How long one try may take.
    pub within: Duration,
    /// The waits between tries that failed.
    pub ladder: Ladder,
    /// How long a connection may say nothing before it is asked whether it
    /// is there.
    pub quiet: Duration,
    /// How long it has to answer that until it counts as gone.
    pub answers: Duration,
}

impl Default for Tries {
    fn default() -> Self {
        Self {
            within: Duration::from_secs(10),
            ladder: Ladder::INTERACTIVE,
            quiet: Duration::from_secs(10),
            answers: Duration::from_secs(3),
        }
    }
}

/// A computer that somebody looks at, for as long as they do.
///
/// It is for a program that draws: it never waits, may be used from
/// any thread, and says by a [`Wake`] that there is something to look at. The
/// connection is made in the background, and again whenever it breaks.
///
/// - **Where it is**: [`Computer::state`].
/// - **What it has**: [`Computer::records`], the host's lists and the sessions
///   that are followed. They stay while it is away.
/// - **What it said**: [`Computer::news`], in order. After each
///   [`News::Here`] nothing of the connection before is left: open the views
///   again.
/// - **What to do there**: [`Computer::once`], for all that must not be lost
///   and must not happen twice, typing too. [`Computer::say`] for what only
///   matters now, such as opening a view.
///
/// One that still runs 1.x is [`State::Old`]. Use the client of 1.x for it,
/// with the same [`Target`], and look here again when that one says that the
/// server became too new.
///
/// Clones are the same one, and it ends with the last of them.
#[derive(Debug, Clone)]
pub struct Computer {
    inner: Arc<Inner>,
    /// Ends it with the last clone.
    _left: Arc<Left>,
}

impl Computer {
    /// Look for the computer at `target` from now on, and say hello to it as
    /// `name`. It starts no server there.
    ///
    /// # Errors
    ///
    /// The system has no thread for it.
    pub fn open(target: Target, name: &str, tries: Tries, wake: Wake) -> std::io::Result<Self> {
        let computer = Self::new(wake);
        let keep = Keep {
            inner: computer.inner.clone(),
            target,
            name: name.to_owned(),
            tries,
            before: Cell::default(),
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let thread = std::thread::Builder::new().name("phux-computer".to_owned());
        thread.spawn(move || {
            runtime.block_on(keep.run());
            // A name that is still looked up does not hold it.
            runtime.shutdown_background();
        })?;
        Ok(computer)
    }

    fn new(wake: Wake) -> Self {
        let inner = Arc::new(Inner::new(wake));
        Self {
            _left: Arc::new(Left(inner.clone())),
            inner,
        }
    }

    /// Where it is now.
    #[must_use]
    pub fn state(&self) -> State {
        self.inner.lock().state.clone()
    }

    /// Everything since the last call, and wake again from now on.
    #[must_use]
    pub fn news(&self) -> Vec<News> {
        self.inner.take()
    }

    /// Look at what it has. Don't wait in there.
    pub fn records<T>(&self, look: impl FnOnce(&Records) -> T) -> T {
        look(&self.inner.lock().records)
    }

    /// The session on the screen, whose records are then kept up to date. Those
    /// of sessions that need somebody are without being asked for.
    pub fn show(&self, session: Option<SessionKey>) {
        self.inner.tell(|asked| asked.shown[0] = session);
    }

    /// One more session whose records are wanted for now, to say what is in it
    /// before the person goes there.
    pub fn peek(&self, session: Option<SessionKey>) {
        self.inner.tell(|asked| asked.shown[1] = session);
    }

    /// Have it done once, however often the connection breaks meanwhile. What
    /// became of it comes as [`News::Became`] with this name.
    #[must_use = "its outcome has this name"]
    pub fn once(&self, what: Once) -> wire::OperationId {
        let operation = wire::OperationId::from_bytes(*uuid::Uuid::new_v4().as_bytes());
        self.inner.tell(|asked| asked.once.push((operation, what)));
        operation
    }

    /// Say something on the connection that is there now. `false`: there is
    /// none, and it is not kept for the next.
    pub fn say(&self, message: impl Into<FromClient>) -> bool {
        self.inner.say(message.into())
    }

    /// Read something on the connection that is there now. A server refuses to
    /// have that called, and what does more than read has to be. The answer
    /// comes as with [`Self::call`].
    #[must_use]
    pub fn read(&self, to: wire::Target, method: &str, args: wire::Opaque) -> Option<u32> {
        let request_id = self.number();
        let read = ask::BlockRead {
            request_id,
            caller: None,
            to: Box::new(to),
            method: method.to_owned(),
            args,
            asked_by: None,
        };
        self.say(read).then_some(request_id)
    }

    /// Ask something on the connection that is there now, with nothing to
    /// confirm. The answer comes as [`News::Said`] and has this number.
    /// `None`: there is no connection, and it is not kept for the next.
    #[must_use]
    pub fn call(&self, to: wire::Target, method: &str, args: wire::Opaque) -> Option<u32> {
        let request_id = self.number();
        let call = ask::BlockCall {
            request_id,
            caller: None,
            to: Box::new(to),
            method: method.to_owned(),
            args,
            operation: wire::OperationId::from_bytes(*uuid::Uuid::new_v4().as_bytes()),
            confirm: None,
            within_ms: None,
            asked_by: None,
        };
        self.say(call).then_some(request_id)
    }

    /// A number for the next request that is sent with [`Self::say`].
    #[must_use]
    pub fn number(&self) -> u32 {
        self.inner.number()
    }

    /// Look now whether it is there: the app came back, or the person asked.
    pub fn look(&self) {
        self.inner.tell(|asked| asked.look = true);
    }

    /// The qualification probe saw that typing works now, and is about to.
    pub fn trace_input_ready(&self) {
        self.inner.record("input_ready");
    }

    /// The network under this device is another one. A connection that can
    /// move goes along.
    pub fn moved(&self) {
        self.inner.tell(|asked| asked.moved = true);
    }
}

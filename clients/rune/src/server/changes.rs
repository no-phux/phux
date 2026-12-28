//! What a person makes and closes on a computer over protocol 2.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use phux_client::blocks::{Became, Once};
use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::{BlockKey, CloseTarget, PlaceAt, Side};
use phux_core::resource::TerminalLaunch;
use phux_core::{Attrs, OperationId, SessionKey, SessionLifetime};
use phux_protocol::v2 as wire;

use super::given::What;
use super::way::Sought;
use super::{Server, Turn, is_here};

/// How long a close can be taken back, in seconds.
pub(crate) const UNDO_FOR: u32 = 10;

/// What a session is called that nobody named.
const NAME: &str = "phone";

/// The way to something this phone asked for. It ends when the person goes
/// somewhere else first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Going {
    /// Which block it is, was asked.
    Sought(Sought),
    Asked(wire::OperationId),
    /// It is made. Its session may not be in the list yet.
    To(SessionKey, Option<BlockKey>),
}

/// Something that closes, and can be taken back.
#[derive(Debug, PartialEq)]
pub(crate) struct Closed {
    pub(crate) name: String,
    pub(crate) undo: Undo,
    /// How long it can be, in seconds.
    pub(crate) left: f64,
}

/// How to take back a close.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Undo {
    /// The computer it was closed on.
    host: wire::HostKey,
    close: OperationId,
}

impl Server {
    /// Go to the session called `name`, which is made if there is none. A new
    /// one with a name nobody has, for no name.
    pub(crate) fn open_session(&mut self, name: &str) {
        let tabs = shell(None);
        let (lifetime, attrs) = (SessionLifetime::Persistent, Attrs::default());
        let request = if name.is_empty() {
            Request::create_session(self.free_name(), lifetime, attrs, &tabs)
        } else {
            Request::ensure_session(name.to_owned(), lifetime, attrs, &tabs)
        };
        self.make(What::Make, request);
    }

    /// A tab with a shell in `session`, in the folder of what is looked at
    /// there. The server knows a folder where this does not.
    pub(crate) fn open_tab(&mut self, session: SessionKey) {
        let is_here = self.session() == Some(session);
        let folder = is_here.then(|| self.folder()).flatten();
        for tab in shell(folder) {
            self.make(What::Make, Request::open_tab(session, None, &tab));
        }
    }

    /// A tab with this program in the session on screen.
    pub(crate) fn run_in_tab(&mut self, argv: Vec<String>) {
        let Some(session) = self.session() else {
            return;
        };
        let launch = TerminalLaunch {
            argv,
            cwd: self.folder().map(Into::into),
            ..TerminalLaunch::default()
        };
        for tab in terminal(launch) {
            self.make(What::Make, Request::open_tab(session, None, &tab));
        }
    }

    /// A shell beside a block, in the folder of that one.
    pub(crate) fn split(&mut self, session: SessionKey, block: BlockKey, side: Side) {
        let cwd = self.computer.records(|records| {
            let live = records.session(session)?.live_of(block)?;
            live.status.as_ref()?.directory.clone()
        });
        let launch = TerminalLaunch {
            cwd: cwd.map(Into::into),
            ..TerminalLaunch::default()
        };
        let share = None;
        if let Ok(shell) = phux_client::blocks::terminal(launch) {
            let at = PlaceAt::Beside { block, side, share };
            self.make(What::Make, Request::open(&shell, at, None));
        }
    }

    pub(super) fn make(&mut self, what: What, request: Request) {
        let operation = self.once(what, Once::Change(request));
        self.going = Some(Going::Asked(operation));
    }

    /// Whether something was asked for that this phone goes to.
    pub(crate) const fn is_making(&self) -> bool {
        matches!(self.going, Some(Going::Asked(_)))
    }

    /// The same, or it is made and not in the list yet.
    pub(crate) const fn is_going(&self) -> bool {
        self.going.is_some()
    }

    /// The person goes on here: what they asked for comes without them.
    pub(crate) fn stays(&mut self) {
        self.going = None;
    }

    /// Close it, and all that is in it. `name` is what a person calls it.
    pub(crate) fn close(&mut self, target: CloseTarget, name: String) {
        let request = Request::close(target, UNDO_FOR * 1000);
        self.once(What::Close(name), Once::Change(request));
    }

    /// Take from an answer where to go, and what can be taken back.
    pub(super) fn follow(&mut self, operation: wire::OperationId, how: &Became, turn: &mut Turn) {
        let applied = match how {
            Became::Done(applied) => applied.as_deref(),
            _ => None,
        };
        if self.going == Some(Going::Asked(operation)) {
            self.going = applied.and_then(made);
        }
        if let Some(What::Close(name)) = self.owed.get(&operation)
            && let Some(applied) = applied
            && let Some(undo) = self.undo_of(applied)
        {
            turn.closed = Some(Closed {
                name: name.clone(),
                undo,
                left: left_of(applied),
            });
        }
    }

    fn undo_of(&self, applied: &wire::Applied) -> Option<Undo> {
        let close = applied.closing.as_ref()?.close;
        Some(Undo {
            host: self.host()?,
            close: OperationId::from_bytes(*close.as_bytes()),
        })
    }

    /// Take back a close, if it was one of this computer.
    pub(crate) fn take_back(&mut self, undo: Undo) -> bool {
        let is_ours = self.closed_it(undo);
        if is_ours {
            self.change(Request::undo_close(Some(undo.close)));
        }
        is_ours
    }

    pub(crate) fn closed_it(&self, undo: Undo) -> bool {
        self.host() == Some(undo.host)
    }

    /// Go to what was made, once its session is in the list.
    pub(super) fn arrive(&mut self) -> bool {
        let Some(Going::To(session, block)) = self.going else {
            return false;
        };
        let is_listed = self.computer.records(|records| {
            let host = records.host()?;
            let mut lines = host.sessions().into_iter();
            Some(lines.any(|line| is_here(host, line) && line.session.key == session))
        });
        if is_listed != Some(true) {
            return false;
        }
        self.show_session(session);
        self.wish = block;
        self.going = None;
        true
    }

    fn free_name(&self) -> String {
        let taken = self.computer.records(|records| {
            let lines = records.host()?.sessions().into_iter();
            Some(lines.map(|line| line.session.name.clone()).collect())
        });
        let taken: Vec<String> = taken.unwrap_or_default();
        crate::desk::machines::checklist::fresh_name(NAME, &taken)
    }
}

/// One tab with the person's shell.
fn shell(folder: Option<String>) -> Vec<OpenTab> {
    terminal(TerminalLaunch {
        cwd: folder.map(Into::into),
        ..TerminalLaunch::default()
    })
}

/// One tab with a program in a terminal.
pub(super) fn terminal(launch: TerminalLaunch) -> Vec<OpenTab> {
    let block = phux_client::blocks::terminal(launch);
    block.into_iter().map(OpenTab::of).collect()
}

/// How long a close can still be taken back, in seconds. An answer that comes
/// again after a break is about one of before.
fn left_of(applied: &wire::Applied) -> f64 {
    let whole = f64::from(UNDO_FOR);
    let Some(closing) = applied.closing.as_ref().filter(|_| applied.again) else {
        return whole;
    };
    let until = UNIX_EPOCH + Duration::from_millis(closing.until.0);
    let left = until.duration_since(SystemTime::now()).unwrap_or_default();
    left.as_secs_f64().min(whole)
}

/// Where the thing is that a request made or found.
fn made(applied: &wire::Applied) -> Option<Going> {
    let of_tab = || applied.views.first().map(|view| view.session);
    let session = applied.session.or_else(of_tab)?;
    let block = applied.blocks.first();
    let block = block.map(|made| BlockKey::from_bytes(*made.block.block.as_bytes()));
    Some(Going::To(
        SessionKey::from_bytes(*session.as_bytes()),
        block,
    ))
}

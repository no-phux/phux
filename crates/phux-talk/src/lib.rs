//! Talks with agents through their own APIs.
//!
//! An agent that runs in a terminal may have a server beside it that other
//! programs can ask. This finds that server ([`Service`]), follows one session
//! of it, or has the [`Program`] of a plugin read one, and tells what goes on there in the words of
//! [`phux_protocol::v2::talk`], which name no agent. phux's own server is the
//! only one that uses it: a client never hears of the agent's address or of its
//! password.
//!
//! All of them run on one thread beside the server's, so that a long
//! conversation never holds up what somebody types.
//!
//! A panic here would end the server with every terminal in it, so what could
//! panic is refused by the compiler, and everything that is read has a limit.

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing,
    clippy::string_slice
)]

mod acp;
mod opencode;
mod picture;
mod program;
mod service;
mod talk;
mod words;

#[cfg(test)]
type Tested<T = ()> = Result<T, Box<dyn std::error::Error>>;

use std::sync::{Mutex, PoisonError};
use std::{fmt, io, thread};

use phux_protocol::v2::agent::Fresh;
use phux_protocol::v2::talk::{Cut, Phase, State};
use tokio::runtime::Builder;
use tokio::sync::mpsc;
use tokio::task::LocalSet;

pub use program::{Program, Reader, TURNED_OFF};
pub use service::{NoService, Service};
pub use talk::{Far, Heard, News, Question, Talk, Work, pair};

/// How an agent is reached.
#[derive(Debug, Clone, PartialEq)]
pub enum Way {
    /// By its own server.
    Service(Service),
    /// By a program that reads what was said.
    Program(Program),
}

impl Way {
    /// Whether something can be said to it.
    #[must_use]
    pub const fn takes_words(&self) -> bool {
        matches!(self, Self::Service(_))
    }
}

impl From<Service> for Way {
    fn from(service: Service) -> Self {
        Self::Service(service)
    }
}

/// Everyone that is talked with now. There is one in a server. When it is
/// dropped, all talks end at once.
#[derive(Default)]
pub struct Talks {
    /// The thread that they run on, once there was one.
    thread: Mutex<Option<mpsc::UnboundedSender<Begin>>>,
}

/// A talk that begins.
struct Begin {
    way: Way,
    session: String,
    fresh: Option<Fresh>,
    far: Far,
}

impl fmt::Debug for Talks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Talks")
    }
}

impl Talks {
    /// Nobody yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Follow a session, by the id it has where `way` goes. It never waits: how it
    /// goes is the news. The talk ends when the last [`Talk`] is dropped and
    /// what was asked through it has its answers, or when [`Heard`] is dropped.
    ///
    /// A session that is not there yet is `fresh`: it is empty, and the first
    /// thing that is told begins it.
    #[must_use]
    pub fn start(&self, way: impl Into<Way>, session: &str, fresh: Option<Fresh>) -> (Talk, Heard) {
        let (talk, heard, far) = pair();
        let news = far.news.clone();
        let session = session.to_owned();
        let begin = Begin {
            way: way.into(),
            session,
            fresh,
            far,
        };
        if let Err(error) = self.begin(begin) {
            tracing::warn!(%error, "no thread for talks with agents");
            let state = State {
                phase: Phase::Refused,
                why: Some("this computer has no room for another thread".to_owned()),
                ..State::default()
            };
            let cut = Cut {
                state,
                ..Cut::default()
            };
            // It is the first, so there is room.
            let _ = news.try_send(News::Cut(cut));
        }
        (talk, heard)
    }

    fn begin(&self, begin: Begin) -> io::Result<()> {
        let mut thread = self.thread.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(to) = &*thread {
            return to.send(begin).map_err(|_| io::ErrorKind::BrokenPipe.into());
        }
        let (to, begins) = mpsc::unbounded_channel();
        let runtime = Builder::new_current_thread().enable_all().build()?;
        thread::Builder::new()
            .name("phux-talks".to_owned())
            .spawn(move || LocalSet::new().block_on(&runtime, run(begins)))?;
        let sent = to.send(begin);
        *thread = Some(to);
        drop(thread);
        sent.map_err(|_| io::ErrorKind::BrokenPipe.into())
    }
}

/// Runs each talk that begins, until there are no [`Talks`] any more.
async fn run(mut begins: mpsc::UnboundedReceiver<Begin>) {
    while let Some(begin) = begins.recv().await {
        let Begin {
            way,
            session,
            fresh,
            far,
        } = begin;
        match way {
            Way::Service(service) => {
                tokio::task::spawn_local(opencode::talk(service, session, fresh, far));
            }
            Way::Program(program) => {
                tokio::task::spawn_local(program::talk(program, session, far));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// The whole way over the thread, and no one waits for anybody.
    #[tokio::test]
    async fn a_talk_begins_and_ends() -> Tested {
        let service = Service::at(PathBuf::from("/nobody/has/this")).ok_or("no rules")?;
        let talks = Talks::new();
        for _ in 0..2 {
            let (talk, mut heard) = talks.start(service.clone(), "ses_1", None);
            let Some(News::Cut(cut)) = heard.next().await else {
                panic!("no cut");
            };
            assert_eq!(cut.state.phase, Phase::Away);
            drop(talk);
            assert!(heard.next().await.is_none());
        }
        let (_talk, mut heard) = talks.start(service, "ses_1", None);
        assert!(heard.next().await.is_some());
        drop(talks);
        assert!(heard.next().await.is_none());
        Ok(())
    }
}

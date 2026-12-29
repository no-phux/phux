//! Talks with agents through their own APIs.
//!
//! An agent that runs in a terminal may have a server beside it that other
//! programs can ask. This finds that server ([`Service`]), follows one session
//! of it and tells what goes on there in the words of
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

mod service;
mod talk;

use phux_protocol::v2::talk::{Cut, Phase, State};

pub use service::{NoService, Service};
pub use talk::{Far, Heard, News, Question, Talk, Work, pair};

/// Everyone that is talked with now. There is one in a server.
#[derive(Debug, Default)]
pub struct Talks {}

impl Talks {
    /// Nobody yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Follow a session, by the id it has at `service`. It never waits: how it
    /// goes is the news. The talk ends when the last [`Talk`] is dropped and
    /// what was asked through it has its answers, or when [`Heard`] is dropped.
    #[must_use]
    #[expect(clippy::unused_self, reason = "nobody is talked with yet")]
    pub fn start(&self, _service: Service, _session: &str) -> (Talk, Heard) {
        let (talk, heard, far) = pair();
        let state = State {
            phase: Phase::Refused,
            why: Some("phux can't talk with agents yet".to_owned()),
            ..State::default()
        };
        let cut = Cut {
            state,
            ..Cut::default()
        };
        // It is the first, so there is room.
        let _ = far.news.try_send(News::Cut(cut));
        (talk, heard)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn it_says_that_it_is_not_there_yet() {
        let service = Service::default();
        let (_talk, mut heard) = Talks::new().start(service, "ses_1");
        let Some(News::Cut(cut)) = heard.next().await else {
            panic!("no cut");
        };
        assert_eq!(cut.state.phase, Phase::Refused);
        assert!(heard.next().await.is_none());
    }
}

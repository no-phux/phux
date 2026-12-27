//! What a program asks its terminal for that is for a person: the bell, and a
//! notification (OSC 9 and 777).
//!
//! The clipboard (OSC 52) is not here. A viewer gets what the program wrote
//! and finds that in it, as in 1.x, so who does not look gets nothing.

use std::time::Duration;

use phux_core::block::Opaque;
use phux_protocol::v2::terminal::{BELL, NOTIFY, NOTIFY_BODY, Notify};
use phux_resource::creator::BlockPort;
use phux_terminal_api::agent_detect::ProgramNote;
use tokio::sync::watch;
use tokio::time::Instant;

use super::named;

/// How often a program is passed on at most, for each of the two. The last of
/// what comes in between is told after that.
const EVERY: Duration = Duration::from_secs(1);

/// What one program says, and what of it is not told yet.
#[derive(Debug)]
pub(super) struct Says {
    /// None when the person wants none.
    notes: Option<watch::Receiver<Option<ProgramNote>>>,
    noted: Option<Instant>,
    rings: bool,
    rang: Option<Instant>,
}

/// What is to be told now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Due {
    Bell,
    Note,
}

async fn after(last: Option<Instant>) {
    if let Some(last) = last {
        tokio::time::sleep_until(last + EVERY).await;
    }
}

impl Says {
    pub(super) const fn new(notes: Option<watch::Receiver<Option<ProgramNote>>>) -> Self {
        Self {
            notes,
            noted: None,
            rings: false,
            rang: None,
        }
    }

    /// It rang.
    pub(super) const fn ring(&mut self) {
        self.rings = true;
    }

    /// Until something is to be told. A call that is dropped loses nothing.
    pub(super) async fn due(&mut self) -> Due {
        let (rings, last_ring, last_note) = (self.rings, self.rang, self.noted);
        let news = &mut self.notes;
        let bell = async {
            if !rings {
                std::future::pending::<()>().await;
            }
            after(last_ring).await;
        };
        let note = async {
            after(last_note).await;
            let is_new = match news {
                Some(news) => news.changed().await.is_ok(),
                None => false,
            };
            if !is_new {
                std::future::pending::<()>().await;
            }
        };
        tokio::select! {
            () = bell => Due::Bell,
            () = note => Due::Note,
        }
    }

    pub(super) fn tell(&mut self, due: Due, port: &BlockPort) {
        let now = Some(Instant::now());
        match due {
            Due::Bell => {
                (self.rings, self.rang) = (false, now);
                port.event(named(BELL), opaque(BELL, Vec::new()));
            }
            Due::Note => {
                if let Some(body) = self.note() {
                    self.noted = now;
                    port.event(named(NOTIFY), opaque(NOTIFY_BODY, body));
                }
            }
        }
    }

    /// Its program is gone. What it said last is not lost.
    pub(super) fn rest(&mut self, port: &BlockPort) {
        if self.rings {
            self.tell(Due::Bell, port);
        }
        // Of the value and not of the channel, which may be closed by now.
        let news = self.notes.as_ref();
        if news.is_some_and(|news| news.borrow().has_changed()) {
            self.tell(Due::Note, port);
        }
    }

    fn note(&mut self) -> Option<Vec<u8>> {
        let note = self.notes.as_mut()?.borrow_and_update().clone()?;
        let (title, body) = note.plain()?;
        serde_json::to_vec(&Notify { title, body }).ok()
    }
}

fn opaque(format: &str, bytes: Vec<u8>) -> Opaque {
    Opaque {
        format: format.into(),
        bytes: bytes.into(),
    }
}

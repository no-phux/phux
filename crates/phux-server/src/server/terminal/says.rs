//! What a program tells its terminal that others wait for: the bell, a
//! notification (OSC 9 and 777), and where a shell's commands begin and end
//! (OSC 133).
//!
//! The clipboard (OSC 52) is not here. A viewer gets what the program wrote
//! and finds that in it, as in 1.x, so who does not look gets nothing.

use std::collections::VecDeque;
use std::time::Duration;

use phux_core::block::Opaque;
use phux_protocol::v2::terminal::{
    BELL, COMMAND_BODY, COMMAND_FINISHED, COMMAND_STARTED, Ended, NOTIFY, NOTIFY_BODY, Notify,
};
use phux_terminal_api::agent_detect::ProgramNote;
use tokio::sync::watch;
use tokio::time::Instant;

use super::run::Run;
use super::{found, lock, named};

/// How often a program is passed on at most, for the bell and for notifications.
/// The last of what comes in between is told after that.
const EVERY: Duration = Duration::from_secs(1);
/// The same for commands. Each that a person types is told, so they wait in
/// line.
const EVERY_COMMAND: Duration = Duration::from_millis(20);
/// How many of a script's wait at most. The oldest go first.
const COMMANDS_WAIT: usize = 64;

/// What one program says, and what of it is not told yet.
#[derive(Debug)]
pub(super) struct Says {
    /// None when the person wants none.
    notes: Option<watch::Receiver<Option<ProgramNote>>>,
    noted: Option<Instant>,
    rings: bool,
    rang: Option<Instant>,
    commands: VecDeque<Said>,
    commanded: Option<Instant>,
}

/// What a shell says of a command.
#[derive(Debug, Clone, Copy)]
pub(super) enum Said {
    Started,
    Finished { exit_code: Option<i32> },
}

/// What is to be told now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Due {
    Bell,
    Note,
    Command,
}

async fn after(last: Option<Instant>, every: Duration) {
    if let Some(last) = last {
        tokio::time::sleep_until(last + every).await;
    }
}

impl Says {
    pub(super) const fn new(notes: Option<watch::Receiver<Option<ProgramNote>>>) -> Self {
        Self {
            notes,
            noted: None,
            rings: false,
            rang: None,
            commands: VecDeque::new(),
            commanded: None,
        }
    }

    /// It rang.
    pub(super) const fn ring(&mut self) {
        self.rings = true;
    }

    /// Its shell started a command, or one is over.
    pub(super) fn command(&mut self, said: Said) {
        if self.commands.len() == COMMANDS_WAIT {
            self.commands.pop_front();
        }
        self.commands.push_back(said);
    }

    /// Until something is to be told. A call that is dropped loses nothing.
    pub(super) async fn due(&mut self) -> Due {
        let (rings, last_ring, last_note) = (self.rings, self.rang, self.noted);
        let (waits, last_command) = (!self.commands.is_empty(), self.commanded);
        let news = &mut self.notes;
        let command = async {
            if !waits {
                std::future::pending::<()>().await;
            }
            after(last_command, EVERY_COMMAND).await;
        };
        let bell = async {
            if !rings {
                std::future::pending::<()>().await;
            }
            after(last_ring, EVERY).await;
        };
        let note = async {
            after(last_note, EVERY).await;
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
            () = command => Due::Command,
        }
    }

    /// Whether that changed what is known of its program.
    pub(super) fn tell(&mut self, due: Due, run: &Run) -> bool {
        let port = &run.port;
        let now = Some(Instant::now());
        match due {
            Due::Bell => {
                (self.rings, self.rang) = (false, now);
                port.event(named(BELL), opaque(BELL, Vec::new()));
            }
            Due::Command => {
                if let Some(said) = self.commands.pop_front() {
                    self.commanded = now;
                    return said.tell(run);
                }
            }
            Due::Note => {
                if let Some(body) = self.note() {
                    self.noted = now;
                    port.event(named(NOTIFY), opaque(NOTIFY_BODY, body));
                }
            }
        }
        false
    }

    /// Its program is gone. What it said last is not lost. Whether that
    /// changed what is known of it.
    pub(super) fn rest(&mut self, run: &Run) -> bool {
        let mut is_other = false;
        if self.rings {
            self.tell(Due::Bell, run);
        }
        while !self.commands.is_empty() {
            is_other |= self.tell(Due::Command, run);
        }
        // Of the value and not of the channel, which may be closed by now.
        let news = self.notes.as_ref();
        if news.is_some_and(|news| news.borrow().has_changed()) {
            self.tell(Due::Note, run);
        }
        is_other
    }

    fn note(&mut self) -> Option<Vec<u8>> {
        let note = self.notes.as_mut()?.borrow_and_update().clone()?;
        let (title, body) = note.plain()?;
        serde_json::to_vec(&Notify {
            title,
            body,
            level: None,
        })
        .ok()
    }
}

impl Said {
    fn tell(self, run: &Run) -> bool {
        let port = &run.port;
        let Self::Finished { exit_code } = self else {
            port.event(named(COMMAND_STARTED), opaque(COMMAND_BODY, Vec::new()));
            return false;
        };
        let commands = found::ended(&mut lock(&run.told).detail, Ended { exit_code });
        let body = serde_json::to_vec(&commands).unwrap_or_default();
        port.event(named(COMMAND_FINISHED), opaque(COMMAND_BODY, body));
        true
    }
}

pub(super) fn opaque(format: &str, bytes: Vec<u8>) -> Opaque {
    Opaque {
        format: format.into(),
        bytes: bytes.into(),
    }
}

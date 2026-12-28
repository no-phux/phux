//! What a person gave a computer over protocol 2: typing, a paste, an answer,
//! a change. Each carries where it goes from its first moment, and this is
//! the one place that says what became of it, also when the phone shows
//! another computer by then.

use std::collections::VecDeque;

use phux_client::blocks::{Became, News, Once, State};
use phux_client_core::blocks::Ask;
use phux_core::block::BlockKey;
use phux_protocol::input::InputEvent;
use phux_protocol::input::paste::{PasteEvent, PasteTrust};
use phux_protocol::v2 as wire;

use super::changes::Undo;
use super::inbox::AskKey;
use super::{Server, Turn};

/// Why something for a program goes nowhere when the person went elsewhere.
pub(crate) const GONE: &str = "that program is not on the screen any more";

/// A program in a block of a computer: where typing and a paste go. Not one
/// that runs there later, nor one that is shown later.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    block: wire::BlockRef,
    run: wire::RunId,
}

/// What was given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum What {
    Typing,
    Paste,
    /// From the field for messages, with its number. The field keeps what
    /// did not arrive.
    Draft(u64),
    Answer,
    /// A session or a tab.
    Make,
    /// An agent, for what a person said.
    Agent(String),
    /// And what it is called.
    Close(String),
    Change,
    /// A finger's way over a program that scrolls by keys. Nobody misses it.
    Scroll,
}

/// What is not on the screen but still on its way, over all computers.
#[derive(Debug, Default)]
pub(crate) struct Given {
    /// Computers that were left while they owed something.
    pub(crate) left: Vec<Server>,
    /// Where the clipboard's text goes that the system was asked for.
    pub(crate) paste: Option<Place>,
    /// The last few requests for a picture or a file, the newest first, each
    /// with its number for the system.
    pub(crate) picks: VecDeque<(u64, Place)>,
    /// The last thing closed that can be taken back, and until when.
    pub(crate) undo: Option<(Undo, f64)>,
}

impl What {
    /// That it was not done, for the person who gave it. `None`: they need
    /// not know.
    pub(crate) fn failed(self, why: &str) -> Option<String> {
        self.say("Not", "", why)
    }

    fn say(self, how: &str, place: &str, why: &str) -> Option<String> {
        let done = match self {
            Self::Typing => "typed",
            Self::Paste => "pasted",
            Self::Draft(_) => "sent",
            Self::Answer => "answered",
            Self::Make => "opened",
            Self::Agent(_) => "started",
            Self::Close(_) => "closed",
            Self::Change => "done",
            Self::Scroll => return None,
        };
        Some(format!("{how} {done}{place}: {why}"))
    }

    /// What became of it, where that is not what was wanted.
    fn became(self, how: &Became, place: &str) -> Option<String> {
        match how {
            Became::Done(_) => None,
            Became::Refused(failed) => self.say("Not", place, &failed.message),
            Became::NotTaken(why) | Became::NotSent(why) => self.say("Not", place, why),
            Became::Unknown(why) => self.say("Maybe not", place, why),
        }
    }
}

impl Place {
    pub(crate) const fn block(&self) -> wire::BlockRef {
        self.block
    }
}

impl Server {
    /// The program that gets what is typed now.
    pub(crate) fn place(&self) -> Option<Place> {
        let pane = self.pane.as_ref()?;
        Some(Place {
            block: super::block_ref(self.host()?, pane.block),
            run: pane.run?,
        })
    }

    /// Whether the program is one of this computer.
    pub(crate) fn has(&self, place: &Place) -> bool {
        self.host() == Some(place.block.host)
    }

    pub(crate) fn host(&self) -> Option<wire::HostKey> {
        let host = self
            .computer
            .records(|records| Some(records.host()?.host()))?;
        Some(wire::HostKey::from_bytes(*host.as_bytes()))
    }

    /// Put `events` into the program they are for, once, in order, and after
    /// what was put before. They wait while the computer is away. `Some`: why
    /// not, for the person.
    pub(crate) fn put(
        &mut self,
        what: What,
        to: Option<Place>,
        events: &[InputEvent],
    ) -> Option<String> {
        if what == What::Scroll && !self.is_here() {
            return None;
        }
        if let State::Refused(why) = self.computer.state() {
            return what.failed(&why);
        }
        let Some(to) = to else {
            return what.failed("nothing here takes it yet");
        };
        if self.place().as_ref() != Some(&to) {
            return what.failed(GONE);
        }
        if what != What::Scroll {
            self.stays();
        }
        self.put_into(what, &to, events);
        None
    }

    /// Say `text` to the block at `to`, which converses, once. It waits while
    /// the computer is away. `Some`: why not, for the person.
    pub(crate) fn tell(&mut self, what: What, to: Option<Place>, text: &str) -> Option<String> {
        if let State::Refused(why) = self.computer.state() {
            return what.failed(&why);
        }
        let Some(to) = to else {
            return what.failed("nothing here takes it yet");
        };
        let tell = wire::Tell {
            text: text.to_owned(),
            when_busy: wire::Open::default(),
            extra: wire::Extra::new(),
        };
        let args = match serde_json::to_vec(&tell) {
            Ok(args) => wire::Opaque::new(wire::TELL, args),
            Err(why) => return what.failed(&why.to_string()),
        };
        let call = Once::Call {
            block: to.block,
            method: wire::TELL.to_owned(),
            args,
        };
        self.once(what, call);
        None
    }

    /// The same for a program that the person may have left since.
    pub(super) fn put_into(&mut self, what: What, to: &Place, events: &[InputEvent]) {
        let Some(first) = events.first() else { return };
        let input = Once::Input {
            block: to.block,
            run: to.run,
            act: wire::terminal::act_of(first),
            input: wire::Opaque::new(wire::terminal::EVENTS, wire::terminal::events_bytes(events)),
        };
        self.once(what, input);
    }

    /// Send the answer to `ask` as it was filled in, once.
    pub(crate) fn answer(&mut self, block: BlockKey, ask: &Ask) {
        let key = AskKey {
            block,
            ask: ask.id.clone(),
        };
        if let Some(once) = self.answers.ready(&self.computer, &key, ask) {
            self.stays();
            let operation = self.once(What::Answer, once);
            self.answers.is_sent(&key, ask.revision, operation);
        }
    }

    pub(super) fn once(&mut self, what: What, once: Once) -> wire::OperationId {
        let operation = self.computer.once(once);
        self.owed.insert(operation, what);
        operation
    }

    /// Say what became of something that was given here, once if several
    /// keys had the same fate. `place`: how to name this computer, where
    /// another one is on the screen.
    pub(super) fn became(
        &mut self,
        operation: wire::OperationId,
        how: Became,
        place: &str,
        turn: &mut Turn,
    ) {
        let Some(what) = self.owed.remove(&operation) else {
            return;
        };
        self.answers.became(operation, &how);
        self.approvals.is_over(operation);
        let draft = match &what {
            What::Draft(number) => Some(*number),
            _ => None,
        };
        let said = match &what {
            What::Agent(said) => Some(said.clone()),
            _ => None,
        };
        match (what.became(&how, place), said) {
            (Some(words), Some(said)) => turn.unheard.push((words, said)),
            (Some(words), None) if !turn.refused.contains(&words) => turn.refused.push(words),
            _ => {}
        }
        turn.drafts.extend(draft.map(|number| (number, how)));
    }

    /// Take it off the screen.
    pub(crate) fn leave(mut self) -> Self {
        self.close_pane();
        self.computer.show(None);
        self
    }

    pub(crate) fn owes(&self) -> bool {
        !self.owed.is_empty() || !self.files.is_empty()
    }

    /// How to name it where another one is on the screen.
    pub(super) fn on_it(&self) -> String {
        format!(" on {}", self.name)
    }

    /// What became of the things given here, while another is on the screen.
    pub(crate) fn poll_left(&mut self) -> Turn {
        let place = self.on_it();
        let mut turn = Turn::default();
        for news in self.computer.news() {
            match news {
                News::Became { operation, how } => {
                    self.follow(operation, &how, &mut turn);
                    self.became(operation, how, &place, &mut turn);
                }
                News::Said(message) => {
                    self.hear_file(&message, &place, &mut turn.refused);
                }
                News::Here => self.push_file_again(),
                News::Away | News::Records => {}
            }
        }
        self.give_up_files(&place, &mut turn.refused);
        if let Some(closed) = &mut turn.closed {
            closed.name.push_str(&place);
        }
        turn.changed = turn.closed.is_some() || !turn.refused.is_empty() || !turn.drafts.is_empty();
        turn.changed |= !turn.unheard.is_empty();
        turn
    }
}

/// A paste of the person's own. What needs a question had it before, as in
/// 1.x, so that the server doesn't refuse its lines.
pub(crate) fn paste(text: &str) -> InputEvent {
    InputEvent::Paste(PasteEvent {
        trust: PasteTrust::Trusted,
        data: text.as_bytes().to_vec(),
    })
}

//! What a person gave a computer over protocol 2: typing, a paste, an answer,
//! a change. Each carries where it goes from its first moment, and this is
//! the one place that says what became of it, also when the phone shows
//! another computer by then.

use phux_client::blocks::{Became, News, Once, State};
use phux_client_core::blocks::Ask;
use phux_core::block::BlockKey;
use phux_protocol::input::InputEvent;
use phux_protocol::v2 as wire;

use super::Two;
use super::inbox::AskKey;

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
    Answer,
    /// A session or a tab.
    Make,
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
    pub(crate) left: Vec<Two>,
    /// Where the clipboard's text goes that the system was asked for.
    pub(crate) paste: Option<Place>,
    /// The last thing closed that can be taken back, and on which computer.
    pub(crate) undo: Option<(String, phux_core::OperationId)>,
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
            Self::Answer => "answered",
            Self::Make => "opened",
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

impl Two {
    /// The program that gets what is typed now.
    pub(crate) fn place(&self) -> Option<Place> {
        let pane = self.pane.as_ref()?;
        let host = self
            .computer
            .records(|records| Some(records.host()?.host()))?;
        let host = wire::HostKey::from_bytes(*host.as_bytes());
        Some(Place {
            block: super::block_ref(host, pane.block),
            run: pane.run?,
        })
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
        let first = events.first()?;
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
        let input = Once::Input {
            block: to.block,
            run: to.run,
            act: wire::terminal::act_of(first),
            input: wire::Opaque::new(wire::terminal::EVENTS, wire::terminal::events_bytes(events)),
        };
        self.once(what, input);
        None
    }

    /// Send the answer to `ask` as it was filled in, once.
    pub(crate) fn answer(&mut self, block: BlockKey, ask: &Ask) {
        let key = AskKey {
            block,
            ask: ask.id.clone(),
        };
        if let Some(once) = self.answers.ready(&self.computer, &key, ask) {
            let operation = self.once(What::Answer, once);
            self.answers.is_sent(&key, ask.revision, operation);
        }
    }

    pub(super) fn once(&mut self, what: What, once: Once) -> wire::OperationId {
        let operation = self.computer.once(once);
        self.owed.insert(operation, what);
        operation
    }

    /// What to say of something that was given here. `place`: how to name
    /// this computer, where another one is on the screen.
    pub(super) fn became(
        &mut self,
        operation: wire::OperationId,
        how: &Became,
        place: &str,
    ) -> Option<String> {
        let what = self.owed.remove(&operation)?;
        self.answers.became(operation, how);
        what.became(how, place)
    }

    /// Take it off the screen. It stays while it owes something.
    pub(crate) fn leave(mut self) -> Option<Self> {
        self.close_pane();
        self.computer.show(None);
        self.owes().then_some(self)
    }

    pub(crate) fn owes(&self) -> bool {
        !self.owed.is_empty()
    }

    /// What became of the things given here, while another is on the screen.
    pub(crate) fn poll_left(&mut self) -> Vec<String> {
        let place = format!(" on {}", self.name);
        let mut say = Vec::new();
        for news in self.computer.news() {
            if let News::Became { operation, how } = news {
                say.extend(self.became(operation, &how, &place));
            }
        }
        say
    }
}

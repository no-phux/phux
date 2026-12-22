//! [`Mirror`]: when to read a session again.

use std::collections::VecDeque;

use super::port::{Read, Update};
use super::view::{SessionView, Step};

/// Most updates kept while waiting for a read. The oldest go first: if the
/// read does not include them, the gap they leave asks for another one.
const MOST_HELD: usize = 1024;

/// A [`SessionView`] that is read again when an update was missed.
///
/// Subscribe before the first read. Updates that arrive while a read is on
/// its way are kept and follow it, and what is shown stays until then.
#[derive(Debug, Clone, Default)]
pub struct Mirror {
    view: Option<SessionView>,
    /// Updates that arrived since a read was asked for.
    held: VecDeque<Update>,
    current: bool,
    gone: bool,
}

/// What to do after telling a [`Mirror`] something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Heard {
    /// Nothing.
    Same,
    /// Draw again, after [`super::Own::settle`].
    Changed,
    /// Ask for the session again. What is here may still be drawn.
    ReadAgain,
    /// The session is gone.
    Gone,
}

impl Mirror {
    /// Nothing yet: ask for the session.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The session, once it was read. Out of date unless
    /// [`Self::is_current`].
    #[must_use]
    pub const fn view(&self) -> Option<&SessionView> {
        self.view.as_ref()
    }

    /// Whether nothing is known to be missing.
    #[must_use]
    pub const fn is_current(&self) -> bool {
        self.current
    }

    /// The connection was replaced, or the server says that updates were
    /// dropped. Always asks for the session again.
    pub fn missed(&mut self) -> Heard {
        self.held.clear();
        self.current = false;
        Heard::ReadAgain
    }

    /// The session was read.
    pub fn read(&mut self, read: Read) -> Heard {
        let ours = self.view.as_ref();
        let older = ours.is_some_and(|ours| {
            ours.server() == read.server && (read.view < ours.view() || read.live < ours.live())
        });
        if older {
            return if self.current {
                Heard::Same
            } else {
                Heard::ReadAgain
            };
        }
        let mut view = SessionView::new(read);
        self.current = true;
        while let Some(update) = self.held.pop_front() {
            match view.apply(update) {
                Step::Done | Step::Old => {}
                // The next read includes it.
                Step::ReadAgain => {
                    self.current = false;
                    break;
                }
                Step::Gone => {
                    self.gone = true;
                    break;
                }
            }
        }
        self.view = Some(view);
        match (self.gone, self.current) {
            (true, _) => Heard::Gone,
            (_, true) => Heard::Changed,
            (_, false) => Heard::ReadAgain,
        }
    }

    /// Something changed.
    pub fn update(&mut self, update: Update) -> Heard {
        if self.gone {
            return Heard::Gone;
        }
        let Some(view) = self.view.as_mut().filter(|_| self.current) else {
            if self.held.len() == MOST_HELD {
                self.held.pop_front();
            }
            self.held.push_back(update);
            return Heard::Same;
        };
        match view.apply(update) {
            Step::Done => Heard::Changed,
            Step::Old => Heard::Same,
            Step::ReadAgain => {
                self.current = false;
                Heard::ReadAgain
            }
            Step::Gone => {
                self.gone = true;
                Heard::Gone
            }
        }
    }
}

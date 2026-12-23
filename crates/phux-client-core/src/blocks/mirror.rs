//! [`Mirror`]: when to read a session again.

use std::collections::VecDeque;

use super::news::{News, Told};
use super::view::{SessionView, Step};

/// Most updates kept while waiting for a read. The oldest go first: if the
/// read does not include them, the gap they leave asks for another one.
const MOST_HELD: usize = 1024;

/// Something read once and then kept up to date: a [`SessionView`] or a
/// [`super::HostView`].
pub trait Followed: Sized {
    /// One whole read of it.
    type Read;
    /// What changed at once.
    type Update;
    /// What is worth telling a person about the changes.
    type Notes: Default + Clone + std::fmt::Debug;

    /// It, as it was read.
    fn from_read(read: Self::Read) -> Self;

    /// Take in what changed, all of it or nothing.
    fn take(&mut self, update: Self::Update, notes: &mut Self::Notes) -> Step;

    /// Note what is new here since `old`, which a whole read took the place
    /// of. `None`: this is the first.
    fn note_since(&self, old: Option<&Self>, notes: &mut Self::Notes);

    /// Whether a read of the same server process is older than this.
    fn is_ahead_of(&self, read: &Self::Read) -> bool;
}

/// A [`SessionView`], or a [`super::HostView`], that is read again when an
/// update was missed.
///
/// Subscribe before the first read. Updates that arrive while a read is on
/// its way are kept and follow it, and what is shown stays until then.
#[derive(Debug, Clone)]
pub struct Mirror<V: Followed = SessionView> {
    view: Option<V>,
    /// Updates that arrived since a read was asked for.
    held: VecDeque<V::Update>,
    current: bool,
    gone: bool,
    notes: V::Notes,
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

impl<V: Followed> Default for Mirror<V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V: Followed> Mirror<V> {
    /// Nothing yet: ask for it.
    #[must_use]
    pub fn new() -> Self {
        Self {
            view: None,
            held: VecDeque::new(),
            current: false,
            gone: false,
            notes: V::Notes::default(),
        }
    }

    /// The session, once it was read. Out of date unless
    /// [`Self::is_current`].
    #[must_use]
    pub const fn view(&self) -> Option<&V> {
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
        if self.gone {
            return Heard::Gone;
        }
        self.held.clear();
        self.current = false;
        Heard::ReadAgain
    }

    /// A read was answered with "no such session", as after a reconnect.
    pub fn gone(&mut self) -> Heard {
        self.held.clear();
        self.current = false;
        self.gone = true;
        Heard::Gone
    }

    /// Whether it is gone. What is here was its last state.
    #[must_use]
    pub const fn is_gone(&self) -> bool {
        self.gone
    }

    /// The session was read.
    pub fn read(&mut self, read: V::Read) -> Heard {
        if self.gone {
            return Heard::Gone;
        }
        if self
            .view
            .as_ref()
            .is_some_and(|ours| ours.is_ahead_of(&read))
        {
            return if self.current {
                Heard::Same
            } else {
                Heard::ReadAgain
            };
        }
        let mut view = V::from_read(read);
        self.current = true;
        // What was held is part of what is new since the old picture.
        let mut unused = V::Notes::default();
        while let Some(update) = self.held.pop_front() {
            match view.take(update, &mut unused) {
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
        view.note_since(self.view.as_ref(), &mut self.notes);
        self.view = Some(view);
        match (self.gone, self.current) {
            (true, _) => Heard::Gone,
            (_, true) => Heard::Changed,
            (_, false) => Heard::ReadAgain,
        }
    }

    /// Something changed.
    pub fn update(&mut self, update: V::Update) -> Heard {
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
        match view.take(update, &mut self.notes) {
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

impl Mirror<SessionView> {
    /// What happened since the last call that a person should hear about,
    /// also when it was only found by reading again. Share one [`Told`]
    /// between all sessions of a host.
    pub fn news(&mut self, told: &mut Told) -> Vec<News> {
        told.hear(&mut self.notes)
    }
}

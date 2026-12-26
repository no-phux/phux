//! A size, a look, a stop or a close that arrives while a run is still starting.
//!
//! A run is held once its creator answers. What is said before that waits
//! here, or the program would go on after phux had given the run up.

use phux_resource::creator::{Gone, RunAt, Size, Stop, Tag};

use super::Inner;

/// What was said to a run while it was starting.
#[derive(Debug, Default)]
pub(super) struct Waits {
    /// The last one.
    size: Option<Size>,
    /// Who looks at its outputs. It is said once, so a run that missed it
    /// would never draw.
    watched: Vec<(Tag, bool)>,
    due: Option<Due>,
}

impl Waits {
    pub(super) const fn is_closed(&self) -> bool {
        matches!(self.due, Some(Due::Closed(_)))
    }
}

/// The end of a run, told as soon as it is held.
#[derive(Debug, Clone, Copy)]
pub(super) enum Due {
    Stop(Stop),
    /// The last word: the block is gone.
    Closed(Gone),
}

impl Inner {
    pub(super) fn begins(&self, at: RunAt) {
        self.starting.borrow_mut().insert(at, Waits::default());
    }

    /// The creator answered. What waited for that.
    pub(super) fn began(&self, at: RunAt) -> Waits {
        self.starting.borrow_mut().remove(&at).unwrap_or_default()
    }

    /// Keep this for a run that is starting. `false`: it is not.
    pub(super) fn owes(&self, at: RunAt, due: Due) -> bool {
        let mut starting = self.starting.borrow_mut();
        let Some(waits) = starting.get_mut(&at) else {
            return false;
        };
        if !matches!(waits.due, Some(Due::Closed(_))) {
            waits.due = Some(due);
        }
        true
    }

    /// Give a run its size. Whoever set it sees in the picture what became of
    /// it.
    pub(super) fn resize(&self, at: RunAt, size: Size) {
        if let Some(io) = self.io(at) {
            drop(io.resize(size));
        } else if let Some(waits) = self.starting.borrow_mut().get_mut(&at) {
            waits.size = Some(size);
        }
    }

    /// Say whether anyone looks at an output.
    pub(super) fn watched(&self, at: RunAt, output: Tag, watched: bool) {
        if let Some(io) = self.io(at) {
            io.watched(&output, watched);
        } else if let Some(waits) = self.starting.borrow_mut().get_mut(&at) {
            waits.watched.push((output, watched));
        }
    }

    /// Stop a run. One that is neither held nor starting is over already.
    pub(super) fn stop(&self, at: RunAt, how: Stop) {
        match self.io(at) {
            Some(io) => io.stop(how),
            None => drop(self.owes(at, Due::Stop(how))),
        }
    }

    /// Say what waited, now that the run is held.
    pub(super) fn catch_up(&self, at: RunAt, waits: Waits) {
        if let Some(size) = waits.size {
            self.resize(at, size);
        }
        for (output, watched) in waits.watched {
            self.watched(at, output, watched);
        }
        match waits.due {
            None => {}
            Some(Due::Stop(how)) => self.stop(at, how),
            Some(Due::Closed(gone)) => {
                let held = self.runs.borrow_mut().remove(&(at.block, at.run));
                if let Some(held) = held {
                    held.started.io.closed(gone);
                }
            }
        }
    }
}

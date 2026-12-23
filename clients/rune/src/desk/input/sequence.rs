//! Keys against `[rune.keys]` sequences and the key mode that is on: a
//! sequence's first key waits for the next; a mode's keys act alone.
//! Neither eats a key it does not bind, as the TUI's prefix never does.

use rune::{Key, KeyEvent, Tx};

use crate::desk::Desk;
use crate::keys::sequence::{Next, Target, event_step};

impl Desk {
    /// A key the sequences or the mode take: `Some(true)` when taken,
    /// `None` to let it go on as it would without them.
    pub(super) fn sequence_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> Option<bool> {
        let typing = &self.features.typing;
        if typing.typed.is_empty() && typing.mode.is_none() && !self.features.keys.sequences().any()
        {
            return None;
        }
        let step = event_step(event, tx.key_base(), tx.physical_key())?;
        if !self.features.typing.typed.is_empty() {
            return self.follow_sequence(step, event, tx);
        }
        if let Some(taken) = self.mode_key(&step, event, tx) {
            return Some(taken);
        }
        let started = vec![step];
        if self.features.keys.sequences().next(&started) != Next::More {
            return None;
        }
        self.features.typing.typed = started;
        self.features.typing.shown = false;
        let delay = self.features.keys.sequences().delay_ms;
        let due = tx.clock() + std::time::Duration::from_millis(delay).as_secs_f64();
        self.features.typing.due = due;
        tx.wake_at(due);
        Some(true)
    }

    /// The next key of a sequence under way: its end runs, a key it can
    /// still take waits for more, and anything else leaves the sequence
    /// and goes on as typed. Escape only leaves.
    fn follow_sequence(&mut self, step: String, event: &KeyEvent, tx: &mut Tx) -> Option<bool> {
        let mut typed = self.features.typing.typed.clone();
        typed.push(step);
        let next = match self.features.keys.sequences().next(&typed) {
            Next::Done(target) => Some(target.clone()),
            Next::More => {
                self.features.typing.typed = typed;
                return Some(true);
            }
            Next::Miss => None,
        };
        self.features.typing.cancel();
        match next {
            Some(target) => {
                self.run_target(target, tx);
                Some(true)
            }
            None if event.key == Key::Escape => Some(true),
            None => None,
        }
    }

    /// A key while a mode is on: one it binds acts; Escape, unless bound,
    /// leaves; the rest go on as outside the mode.
    fn mode_key(&mut self, step: &str, event: &KeyEvent, tx: &mut Tx) -> Option<bool> {
        let mode = self.features.typing.mode.clone()?;
        let sequences = self.features.keys.sequences();
        let bound = (sequences.mode(&mode).into_iter().flatten())
            .find(|(key, _)| key == step)
            .map(|(_, target)| target.clone());
        match bound {
            Some(target) => self.run_target(target, tx),
            None if event.key == Key::Escape => self.features.typing.mode = None,
            None => return None,
        }
        Some(true)
    }

    fn run_target(&mut self, target: Target, tx: &mut Tx) {
        match target {
            Target::Run(action) => self.shortcut(action, tx),
            Target::EnterMode(mode) => {
                let known = self.features.keys.sequences().mode(&mode).is_some();
                self.features.typing.mode = known.then_some(mode);
            }
            Target::ExitMode => self.features.typing.mode = None,
            Target::Nothing => {}
        }
    }

    /// The which-key panel comes up once its delay has passed with the
    /// sequence still waiting. True when it just did.
    pub(crate) fn which_key_due(&mut self, clock: f64) -> bool {
        let typing = &mut self.features.typing;
        if typing.typed.is_empty() || typing.shown || clock < typing.due {
            return false;
        }
        typing.shown = true;
        true
    }
}

#[cfg(test)]
#[path = "sequence_tests.rs"]
mod tests;

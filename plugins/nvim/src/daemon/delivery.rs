//! One physical-pane batch at a time. RPC input acknowledgement is NOT a
//! processing fence: only Neovim consuming our <Ignore> marker releases it.
use std::collections::VecDeque;

use crate::input::Event;

pub(super) struct Batch {
    pub pane: u32,
    pub win: Option<i64>,
    pub events: VecDeque<Event>,
}

#[derive(Debug, PartialEq)]
pub(super) enum Action {
    Mode,
    Select(i64),
    Send(u32, Event),
    Fence,
    Refused(u32, &'static str),
}

#[derive(Default)]
enum Stage {
    #[default]
    Start,
    Mode,
    Select,
    Selected,
    Send,
    Sent,
    Fence,
    Fencing {
        ack: bool,
        seen: bool,
    },
}

#[derive(Default)]
pub(super) struct Delivery {
    pending: VecDeque<Batch>,
    active: Option<Batch>,
    stage: Stage,
    /// Owner observed at the processing fence, never a WinEnter guess.
    owner: i64,
}

impl Delivery {
    pub fn push(&mut self, batch: Batch) {
        self.pending.push_back(batch);
    }

    pub fn cancel(&mut self) -> impl Iterator<Item = u32> + '_ {
        self.stage = Stage::Start;
        self.active
            .take()
            .into_iter()
            .chain(self.pending.drain(..))
            .map(|b| b.pane)
    }

    pub fn target(&self) -> Option<(u32, i64)> {
        let batch = self.active.as_ref()?;
        Some((batch.pane, batch.win?))
    }

    pub fn next(&mut self) -> Option<Action> {
        match self.stage {
            Stage::Start => self.start(),
            Stage::Select => {
                self.stage = Stage::Selected;
                Some(Action::Select(self.active.as_ref()?.win?))
            }
            Stage::Send => self.send(),
            Stage::Fence => {
                self.stage = Stage::Fencing {
                    ack: false,
                    seen: false,
                };
                Some(Action::Fence)
            }
            _ => None,
        }
    }

    fn start(&mut self) -> Option<Action> {
        self.active = self.pending.pop_front();
        let batch = self.active.as_ref()?;
        if batch.win.is_none() {
            return self.refuse("no live window at input admission");
        }
        self.stage = Stage::Mode;
        Some(Action::Mode)
    }

    fn send(&mut self) -> Option<Action> {
        let batch = self.active.as_mut()?;
        if let Some(event) = batch.events.pop_front() {
            self.stage = Stage::Sent;
            return Some(Action::Send(batch.pane, event));
        }
        self.active = None;
        self.stage = Stage::Start;
        self.next()
    }

    /// Called only for the one outstanding request, including errors.
    pub fn response(&mut self, ok: bool, blocking: bool) -> Option<Action> {
        if !ok {
            return self.failed_response();
        }
        match self.stage {
            Stage::Mode => return self.mode(blocking),
            Stage::Selected => self.stage = Stage::Send,
            Stage::Sent => self.stage = Stage::Fence,
            Stage::Fencing { ref mut ack, .. } => *ack = true,
            _ => return None,
        }
        self.finish_fence();
        None
    }

    fn failed_response(&mut self) -> Option<Action> {
        if matches!(self.stage, Stage::Sent) {
            // Paste/mouse handlers may have side effects before failing. Fence
            // those too, refusing the rest of this batch before any new target.
            let batch = self.active.as_mut()?;
            batch.events.clear();
            self.stage = Stage::Fence;
            return Some(Action::Refused(
                batch.pane,
                "input handler failed; batch remainder refused",
            ));
        }
        self.refuse("Neovim rejected targeted delivery")
    }

    fn mode(&mut self, blocking: bool) -> Option<Action> {
        if !blocking {
            self.stage = Stage::Select;
            return None;
        }
        // A half-entered command such as CTRL-W cannot run a deferred window
        // selection. Its own pane may complete it; other panes are refused,
        // not delivered to global current and not allowed to deadlock it.
        if self.active.as_ref()?.win != Some(self.owner) {
            return self.refuse("another pane has an incomplete blocking command");
        }
        self.stage = Stage::Send;
        None
    }

    pub fn fenced(&mut self, owner: i64) {
        if let Stage::Fencing { ref mut seen, .. } = self.stage {
            *seen = true;
            self.owner = owner;
            self.finish_fence();
        }
    }

    fn finish_fence(&mut self) {
        if matches!(
            self.stage,
            Stage::Fencing {
                ack: true,
                seen: true
            }
        ) {
            self.stage = Stage::Send;
        }
    }

    pub fn refuse(&mut self, why: &'static str) -> Option<Action> {
        let pane = self.active.take()?.pane;
        self.stage = Stage::Start;
        Some(Action::Refused(pane, why))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batch(pane: u32) -> Batch {
        Batch {
            pane,
            win: Some(i64::from(pane)),
            events: [Event::Key(format!("{pane}"))].into(),
        }
    }

    fn select(q: &mut Delivery, pane: u32) {
        assert_eq!(q.next(), Some(Action::Mode));
        assert_eq!(q.next(), None); // delayed mode/selection cannot drain B
        q.response(true, false);
        assert_eq!(q.next(), Some(Action::Select(i64::from(pane))));
        assert_eq!(q.next(), None);
        q.response(true, false);
        assert_eq!(
            q.next(),
            Some(Action::Send(pane, Event::Key(format!("{pane}"))))
        );
    }

    #[test]
    fn delayed_selection_and_queued_input_are_not_processing_fences() {
        let mut q = Delivery::default();
        for p in [1, 2, 1] {
            q.push(batch(p));
        }
        for p in [1, 2, 1] {
            select(&mut q, p);
            q.response(true, false); // nvim_input only queued
            assert_eq!(q.next(), Some(Action::Fence));
            q.response(true, false); // marker only queued too
            assert_eq!(q.next(), None);
            q.fenced(i64::from(p)); // Neovim actually consumed the marker
        }
        assert_eq!(q.next(), None);
    }

    #[test]
    fn marker_before_response_and_failed_selection() {
        let mut q = Delivery::default();
        q.push(batch(1));
        q.push(batch(2));
        select(&mut q, 1);
        q.response(true, false);
        assert_eq!(q.next(), Some(Action::Fence));
        q.fenced(1);
        assert_eq!(q.next(), None);
        q.response(true, false);
        assert_eq!(q.next(), Some(Action::Mode));
        q.response(true, false);
        assert_eq!(q.next(), Some(Action::Select(2)));
        assert_eq!(
            q.response(false, false),
            Some(Action::Refused(2, "Neovim rejected targeted delivery"))
        );
        assert_eq!(q.next(), None);
    }

    #[test]
    fn blocking_command_refuses_other_panes_but_its_pane_can_complete_it() {
        let mut q = Delivery {
            owner: 1,
            ..Delivery::default()
        };
        q.push(batch(2));
        q.push(batch(1));
        assert_eq!(q.next(), Some(Action::Mode));
        assert!(matches!(
            q.response(true, true),
            Some(Action::Refused(2, _))
        ));
        assert_eq!(q.next(), Some(Action::Mode));
        q.response(true, true);
        assert!(matches!(q.next(), Some(Action::Send(1, _))));
    }

    #[test]
    fn failed_handler_still_needs_a_processing_fence() {
        let mut q = Delivery::default();
        q.push(batch(1));
        q.push(batch(2));
        select(&mut q, 1);
        assert!(matches!(
            q.response(false, false),
            Some(Action::Refused(1, _))
        ));
        assert_eq!(q.next(), Some(Action::Fence));
        q.response(true, false);
        assert_eq!(q.next(), None);
        q.fenced(1);
        select(&mut q, 2);
    }

    #[test]
    fn closed_target_after_queued_input_does_not_release_other_input() {
        let mut q = Delivery::default();
        q.push(batch(1));
        q.push(batch(2));
        select(&mut q, 1);
        q.response(true, false);
        assert_eq!(q.next(), Some(Action::Fence));
        // The daemon must send this fence even if pane 1 has now closed.
        q.response(true, false);
        assert_eq!(q.next(), None);
        q.fenced(0);
        select(&mut q, 2);
    }

    #[test]
    fn absent_target_never_falls_through() {
        let mut q = Delivery::default();
        q.push(Batch {
            win: None,
            ..batch(1)
        });
        assert!(matches!(q.next(), Some(Action::Refused(1, _))));
        assert_eq!(q.next(), None);
    }
}

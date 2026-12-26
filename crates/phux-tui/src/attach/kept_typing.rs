//! What is typed after a pane was asked to close. Until the server answers,
//! that pane still has the keyboard here, and its program is about to end: the
//! pane that has the keyboard next gets the keys, once and in order.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use phux_protocol::ResourceId;
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::KeyAction;
use tokio::time::Instant;

use crate::attach::pane_state::PaneSlot;
use crate::layout::ArrangementDoc;

/// How long typing waits for the server to say whether the pane is closed.
const LONGEST: Duration = Duration::from_secs(5);

/// Keys and pastes that wait for the pane that has the keyboard next.
#[derive(Debug, Default)]
pub(in crate::attach) struct KeptTyping {
    events: Vec<InputEvent>,
    since: Option<Instant>,
    /// Why typing was left out, for the status bar.
    pub(in crate::attach) notice: Option<String>,
}

/// What is to happen to kept typing now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::attach) enum Due {
    /// A pane that stays has the keyboard: it gets the keys.
    HandOver,
    /// Nobody answered in time.
    Late,
}

impl KeptTyping {
    /// Keep `event`, unless it is not typing, or is only the end of a key that
    /// went down before.
    pub(in crate::attach) fn keep(&mut self, event: &InputEvent) -> bool {
        let is_typing = match event {
            InputEvent::Key(key) => key.action != KeyAction::Release || !self.events.is_empty(),
            InputEvent::Paste(_) => true,
            _ => false,
        };
        if is_typing {
            self.since.get_or_insert_with(Instant::now);
            self.events.push(event.clone());
        }
        is_typing
    }

    pub(in crate::attach) fn take(&mut self) -> Vec<InputEvent> {
        self.since = None;
        std::mem::take(&mut self.events)
    }

    /// Leave out what waits, and say `why`.
    pub(in crate::attach) fn leave_out(&mut self, why: &str) {
        let events = self.take();
        self.leave_out_all(&events, why);
    }

    /// The same for `events` that were taken before.
    pub(in crate::attach) fn leave_out_all(&mut self, events: &[InputEvent], why: &str) {
        let is_typing = |event: &InputEvent| !matches!(event, InputEvent::Key(key) if key.action == KeyAction::Release);
        if events.iter().any(is_typing) {
            self.notice = Some(format!("typing left out: {why}"));
        }
    }

    pub(in crate::attach) fn deadline(&self) -> Option<Instant> {
        self.since.map(|since| since + LONGEST)
    }

    /// Whether the wait is over. `closing` holds the panes this client asked to
    /// close; a popup has the keyboard only for itself.
    pub(in crate::attach) fn due(
        &self,
        workspace: &ArrangementDoc,
        panes: &HashMap<ResourceId, PaneSlot>,
        closing: &HashSet<ResourceId>,
    ) -> Option<Due> {
        let deadline = self.deadline()?;
        let next = focused(workspace).filter(|pane| !closing.contains(*pane));
        if next.is_some() && crate::attach::floating::floating_pane(panes).is_none() {
            return Some(Due::HandOver);
        }
        (Instant::now() >= deadline).then_some(Due::Late)
    }
}

/// The pane in the layout that has the keyboard.
pub(in crate::attach) fn focused(workspace: &ArrangementDoc) -> Option<&ResourceId> {
    workspace.active_group()?.focus.as_ref()
}

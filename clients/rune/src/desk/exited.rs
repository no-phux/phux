//! A pane whose program exited and that its server keeps (ADR-0124, by
//! `defaults.retain-on-exit` or `phux spawn --retain`): it stays in its
//! layout with its last screen and no caret, under a line saying how it
//! ended. Return or a click closes it.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{ExecState, Outcome};

use super::Desk;

/// When this window saw each listed terminal start, and how long the ones
/// that exited ran. A terminal already running when the window first looked
/// has no start, so its line gives no time.
#[derive(Debug, Default)]
pub(super) struct Lifetimes {
    started: HashMap<ResourceId, Option<Instant>>,
    ran: HashMap<ResourceId, Duration>,
}

impl Lifetimes {
    /// Follow a topology listing `listed`; `first` when the window had none.
    pub(super) fn listed<'a>(&mut self, listed: impl Iterator<Item = &'a ResourceId>, first: bool) {
        // A terminal new to a later listing started about now.
        let new = (!first).then(Instant::now);
        let listed: HashMap<ResourceId, Option<Instant>> = listed
            .map(|id| (id.clone(), self.started.get(id).copied().unwrap_or(new)))
            .collect();
        self.ran.retain(|id, _| listed.contains_key(id));
        self.started = listed;
    }

    /// Its program exited now.
    pub(super) fn exited(&mut self, id: &ResourceId) {
        if let Some(Some(started)) = self.started.get(id) {
            self.ran.insert(id.clone(), started.elapsed());
        }
    }
}

/// How a kept pane's program ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Exited {
    pub outcome: Option<Outcome>,
    pub ran: Option<Duration>,
}

impl Exited {
    /// `exited 3 · 4.2 s`, `killed by signal 9`, or `exited`.
    pub(crate) fn line(self) -> String {
        let ended = match self.outcome {
            Some(Outcome::Exited(code)) => format!("exited {code}"),
            Some(Outcome::Signaled(signal)) => format!("killed by signal {signal}"),
            _ => "exited".to_owned(),
        };
        match self.ran {
            Some(ran) => format!("{ended} · {:.1} s", ran.as_secs_f64()),
            None => ended,
        }
    }
}

impl Desk {
    /// How `id`'s program ended, while its server keeps the pane: its record
    /// still has a live handle and its activation has ended.
    pub(crate) fn exited(&self, id: &ResourceId) -> Option<Exited> {
        let client = self.connection.client.as_ref()?;
        let outcome = client.with_control(|control| {
            let activation = control.organization().resource_by_live(id)?.activation?;
            matches!(activation.state, ExecState::Completed | ExecState::Failed)
                .then_some(activation.outcome)
        })?;
        let ran = self.connection.resources.lifetimes.ran.get(id).copied();
        Some(Exited { outcome, ran })
    }

    /// Return, alone, on the focused pane closes it once its program exited.
    pub(super) fn exited_key(&mut self, event: &rune::KeyEvent) -> bool {
        if event.key != rune::Key::Enter || event.mods != rune::Mods::NONE {
            return false;
        }
        let Some(id) = self.shown_resource().cloned() else {
            return false;
        };
        self.close_exited(&id)
    }

    /// Close `id` when its program exited; false for a running pane.
    pub(crate) fn close_exited(&mut self, id: &ResourceId) -> bool {
        if self.exited(id).is_none() {
            return false;
        }
        self.close_resource(id.clone());
        true
    }
}

#[cfg(test)]
mod tests;

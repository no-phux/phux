//! A screen reader in the window: whether one reads it, and what it is told
//! without asking.
//!
//! - Whether one reads: Rune's `Tx::assistive_technology` on a desktop
//!   (`AppKit`, AT-SPI or UI Automation asked for the tree), or the phone
//!   host's `UIAccessibility` report. The grid builds its words only then
//!   (`grid::Reader`).
//! - Attention: an agent that asks, finishes or fails anywhere is said once
//!   (`attention`), as Rex announces a tab's status.
//! - New output: lines the focused terminal prints are read aloud
//!   (`output`), as Terminal.app does, while "Read new output aloud" is on.
//!
//! None of it runs without a reader: the alerts queue drains each poll, and
//! the output tracker forgets what it saw.

use std::time::Duration;

use phux_client_runtime::publication::GridFrame;
use rune::{LiveRegion, Tx};

use super::Desk;
use crate::grid::Reader;

mod attention;
mod output;

/// Where "Read new output aloud" is remembered.
const READ_OUTPUT_PREF: &str = "read_output";

/// The window's screen reader.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each source of the answer, and the setting"
)]
pub(crate) struct Reading {
    /// A reader reads the window: Rune said so last poll, or the host did.
    on: bool,
    /// Rune's word at the last poll.
    system: bool,
    /// The phone host's report (`UIAccessibility`), or a test's.
    reported: bool,
    /// Read new output in the focused terminal aloud.
    read_output: bool,
    output: output::Output,
}

impl Reading {
    pub(super) fn load(prefs: &rune::prefs::Prefs) -> Self {
        Self {
            on: false,
            system: false,
            reported: false,
            read_output: prefs.get(READ_OUTPUT_PREF).unwrap_or(true),
            output: output::Output::default(),
        }
    }
}

impl Desk {
    /// How the terminal grids speak to a screen reader now.
    pub(crate) const fn grid_reader(&self) -> Reader {
        Reader::of(self.assistive_reading(), self.phone.is_some())
    }

    /// Whether assistive technology (`VoiceOver`, Switch Control, or desktop
    /// screen reader) is currently reading the window.
    pub(crate) const fn assistive_reading(&self) -> bool {
        self.accessibility.reading.on
    }

    /// Whether "Read new output aloud" is on.
    pub(crate) const fn read_output(&self) -> bool {
        self.accessibility.reading.read_output
    }

    pub(crate) fn toggle_read_output(&mut self) {
        let reading = &mut self.accessibility.reading;
        reading.read_output = !reading.read_output;
        reading.output = output::Output::default();
        let _ = self.prefs.set(READ_OUTPUT_PREF, &reading.read_output);
    }

    /// The host's report that a screen reader or switch control runs (the
    /// phone), or a test standing in for one. True when the window's
    /// reader changed, so the bridge runs the view.
    pub fn set_assistive_reader(&mut self, on: bool) -> bool {
        self.accessibility.reading.reported = on;
        self.settle_reader()
    }

    /// Follow Rune's word on assistive technology. True when it changed.
    pub(crate) fn follow_reader(&mut self, tx: &Tx) -> bool {
        self.accessibility.reading.system = tx.assistive_technology();
        self.settle_reader()
    }

    fn settle_reader(&mut self) -> bool {
        let reading = &mut self.accessibility.reading;
        let on = reading.system || reading.reported;
        if on == reading.on {
            return false;
        }
        reading.on = on;
        reading.output = output::Output::default();
        self.generation += 1;
        true
    }

    /// Tell the reader what it hasn't asked for: new attention first, then
    /// new output. Without a reader both are dropped.
    pub(in crate::desk) fn speak(&mut self, tx: &mut Tx) {
        let fresh = self.inbox.alerts.take_fresh();
        if !self.accessibility.reading.on {
            return;
        }
        let typing = self.keyboard().map(|(id, _)| id.clone());
        let elsewhere = |target: &crate::alerts::Target| match target {
            crate::alerts::Target::Terminal { id, .. } => {
                !self.focused || typing.as_ref() != Some(id)
            }
            crate::alerts::Target::Inbox => true,
        };
        let said = attention::sentence(fresh.iter().filter(|alert| elsewhere(&alert.target)));
        let spoke = said.is_some();
        if let Some((words, how)) = said {
            tx.announce(words, how);
        }
        self.speak_output(tx, spoke);
    }

    /// Look at the focused terminal and say its finished lines once they
    /// settle, unless `held` (something louder was just said: the lines
    /// wait a poll).
    fn speak_output(&mut self, tx: &mut Tx, held: bool) {
        let live = self.read_output() && self.focused;
        let frame = live.then(|| self.focused_frame()).flatten();
        let reading = &mut self.accessibility.reading;
        let Some(frame) = frame else {
            reading.output = output::Output::default();
            return;
        };
        reading.output.look(&frame, self.clock);
        if held {
            tx.wake_after(Duration::from_millis(50));
            return;
        }
        match reading.output.due(self.clock) {
            output::Due::Say(words) => tx.announce(words, LiveRegion::Polite),
            output::Due::Wait(seconds) => tx.wake_after(Duration::from_secs_f64(seconds)),
            output::Due::Nothing => {}
        }
    }

    /// The keyboard's terminal's frame; `None` on the alternate screen
    /// (vim, htop) or scrolled back, where nothing new is being printed.
    fn focused_frame(&self) -> Option<std::sync::Arc<GridFrame>> {
        let client = self.connection.client.as_ref()?;
        let (id, view) = self.keyboard()?;
        if client.is_alt_screen(id) {
            return None;
        }
        let frame = client.acquire_view(view?)?;
        let bar = frame.scrollbar;
        if bar.offset + bar.len < bar.total {
            return None;
        }
        Some(frame)
    }
}

#[cfg(test)]
mod tests;

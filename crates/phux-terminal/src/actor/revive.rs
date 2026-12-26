//! Brings a pane back whose engine failed.
//!
//! Blood's engine survives its own fault, but the terminal that was in use is gone with its history:
//! every later call answers an error. The program and the input lane do not need the engine, so they
//! go on; the pane gets an empty terminal, a line that says so, and a program that draws again.

use std::cell::Cell;
use std::time::Duration;

use phux_config_core::limits::ScrollbackLimits;
use phux_protocol::caps::TerminalDefaultColors;
use phux_protocol::wire::frame::TombstoneReason;
use phux_terminal_api::agent_detect::ProgramNote;
use tokio::time::Instant;

use super::agent_start::AgentStart;
use super::{CanonicalTerminal, GhosttyTerminal, TerminalActor, TerminalActorError, effects};

/// How long the program sees one row less. A program compares sizes when it handles the signal, so the
/// old size must still differ by then.
const SHRUNK: Duration = Duration::from_millis(150);
/// A pane that fails again this soon is not asked to draw, which may be what makes it fail.
const APART: Duration = Duration::from_secs(10);

const NOTICE: &str =
    "This pane's terminal engine failed and was started again. The program still runs.";

/// What a fresh terminal needs that only the failed one knew.
#[derive(Debug)]
pub(super) struct Revival {
    scrollback: ScrollbackLimits,
    pub(super) colors: Cell<Option<TerminalDefaultColors>>,
    /// Whether the alternate screen was shown.
    pub(super) alternate: Cell<bool>,
    last: Option<Instant>,
    count: u32,
    /// When the program gets its last row back.
    grow_at: Option<Instant>,
}

impl Revival {
    pub(super) const fn new(
        scrollback: ScrollbackLimits,
        colors: Option<TerminalDefaultColors>,
    ) -> Self {
        Self {
            scrollback,
            colors: Cell::new(colors),
            alternate: Cell::new(false),
            last: None,
            count: 0,
            grow_at: None,
        }
    }
}

impl TerminalActor {
    pub(super) fn engine_failed(&self) -> bool {
        let canonical = self.terminal.borrow();
        canonical
            .try_terminal()
            .is_some_and(|terminal| terminal.cols().is_err())
    }

    /// Whether the last failure was only just.
    pub(super) fn fails_again(&self, now: Instant) -> bool {
        self.revival.last.is_some_and(|last| now - last <= APART)
    }

    /// Replace the failed terminal. Whether it worked; every client is then owed a resync.
    pub(super) fn revive(&mut self) -> bool {
        let now = Instant::now();
        // What is asked of the program, and told to people, is told once in a while.
        let speaks = !self.fails_again(now);
        self.revival.last = Some(now);
        self.revival.count += 1;
        if speaks {
            tracing::error!(
                program = super::resume::pane_child_pid(&self.process),
                failures = self.revival.count,
                cols = self.cols,
                rows = self.rows,
                cell_px = ?self.cell_px,
                alternate = self.revival.alternate.get(),
                build = env!("CARGO_PKG_VERSION"),
                "the terminal engine of this pane failed; its program gets a fresh one"
            );
        }
        let terminal = match self.successor() {
            Ok(terminal) => terminal,
            Err(error) => {
                tracing::error!(%error, "no fresh terminal for this pane");
                return false;
            }
        };
        self.invalidate_all_native_cursors(TombstoneReason::Resize);
        // The pin points into the failed terminal, so it goes first.
        let agent = self.agent_start.take();
        self.agent_start = agent.and_then(|_| AgentStart::mark(&terminal));
        self.terminal
            .replace(CanonicalTerminal::Plain(Some(terminal)));
        let synth = self.synth.get_mut();
        synth.note_full_redraw();
        synth.note_foreign_walk();
        self.terminal_dirty_since_tick = true;
        self.agent_dirty_since_detect = true;
        self.publish_input_snapshot();
        if speaks {
            self.effects
                .borrow_mut()
                .push(effects::Effect::Note(ProgramNote {
                    title: "phux".to_owned(),
                    body: NOTICE.to_owned(),
                }));
            self.source_events();
            self.shrink_for_a_moment(now);
        }
        true
    }

    /// An empty terminal in the state of the failed one, as far as that is known: not a hidden cursor,
    /// nor theme and size reports (modes 2031 and 2048), until the program asks for them again.
    fn successor(&self) -> Result<GhosttyTerminal<'static>, TerminalActorError> {
        let modes = self.process.input_snapshot_tx.borrow().replay();
        let limits = self.revival.scrollback;
        let mut terminal = Self::fresh_terminal(self.cols, self.rows, self.cell_px, limits)?;
        if let Some(colors) = self.revival.colors.get() {
            Self::install_default_colors(&mut terminal, colors)?;
        }
        if let Some(keep) = &self.keep {
            terminal.vt_write(&keep.load(self.rows));
        }
        terminal.vt_write(
            format!("\x1b[7mphux: {NOTICE} Earlier output that is not above is lost.\x1b[0m\r\n")
                .as_bytes(),
        );
        if self.revival.alternate.get() {
            terminal.vt_write(b"\x1b[?1049h");
        }
        terminal.vt_write(&modes);
        terminal.vt_write(format!("\x1b]2;{}\x1b\\", self.last_title).as_bytes());
        // Last, so that nothing above reaches the program or counts as its output.
        Self::install_effects(&mut terminal, &self.size_report, &self.effects)?;
        if let Some(tx) = &self.process.pty_tx {
            let fast = self
                .process
                .pty
                .as_ref()
                .map(|pty| std::sync::Arc::downgrade(&pty.fast));
            Self::install_pty_writer(&mut terminal, tx, fast)?;
        }
        Ok(terminal)
    }

    /// A program draws its whole screen again when its size changes.
    fn shrink_for_a_moment(&mut self, now: Instant) {
        if self.rows > 1 {
            self.set_pty_size(self.cols, self.rows - 1);
        } else {
            self.set_pty_size(self.cols.saturating_sub(1).max(1), self.rows);
        }
        self.process.resize_pending = true;
        self.revival.grow_at = Some(now + SHRUNK);
    }

    /// When [`Self::grow_back`] is due.
    pub(super) const fn growing_at(&self) -> Option<Instant> {
        self.revival.grow_at
    }

    pub(super) fn grow_back(&mut self) {
        self.revival.grow_at = None;
        self.process.resize_pending = true;
        self.apply_pty_resize();
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;

    type Tested = Result<(), Box<dyn std::error::Error>>;

    #[tokio::test(flavor = "current_thread")]
    async fn a_fresh_engine_has_the_modes_the_saved_lines_and_a_notice() -> Tested {
        let mut actor = TerminalActor::new(60, 8)?.actor;
        actor.keep_scrollback(phux_terminal_api::KeepScrollback {
            lines: 10,
            save: Rc::new(|_| {}),
            load: Rc::new(|_| b"saved line\r\n".to_vec()),
        });
        actor.feed_for_test(b"unsaved\x1b]2;editor\x07\x1b[?1049h\x1b[?1003h\x1b[?1006h\x1b[>5u");
        actor.publish_input_snapshot();
        let modes = *actor.process.input_snapshot_tx.borrow();
        assert!(actor.revive());
        assert_eq!(*actor.process.input_snapshot_tx.borrow(), modes);
        assert!(actor.revival.alternate.get());
        assert_eq!(
            (actor.cols, actor.rows, actor.last_title.as_str()),
            (60, 8, "editor")
        );
        assert!(actor.growing_at().is_some(), "the program is asked to draw");

        // Another failure right away does not ask the program again.
        actor.grow_back();
        assert!(actor.revive() && actor.growing_at().is_none());

        actor.feed_for_test(b"\x1b[?1049l");
        let snapshot = actor.synthesize_with_scrollback(Some(100))?;
        let text = String::from_utf8([snapshot.scrollback, snapshot.bytes].concat())?;
        assert!(
            text.contains("saved line") && text.contains("engine failed"),
            "{text}"
        );
        assert!(!text.contains("unsaved"));
        Ok(())
    }
}

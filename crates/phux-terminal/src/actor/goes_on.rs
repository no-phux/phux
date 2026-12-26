//! An engine goes on where the one in the process before it was.

use libghostty_vt::{Terminal as GhosttyTerminal, snapshot::Decoder};
use phux_config_core::limits::ScrollbackLimits;
use phux_terminal_api::handoff::EngineState;

use super::{TerminalActor, TerminalActorError, canonical::CanonicalTerminal, warn};
use crate::native_state::CONTINUATION_LIMIT;

/// What every engine is given beside its size, however it came to be.
pub(super) fn prepare(
    terminal: &mut GhosttyTerminal<'static>,
    scrollback: ScrollbackLimits,
) -> Result<(), libghostty_vt::Error> {
    terminal.set_scrollback_max_lines(Some(scrollback.lines as usize))?;
    // Install the byte limit too: libghostty applies whichever bound is
    // hit first, and its constructor default would otherwise decide.
    terminal.set_scrollback_max_bytes(Some(scrollback.bytes as usize))?;
    terminal.set_continuation_max_bytes(CONTINUATION_LIMIT)?;
    phux_vt::kitty_replay::configure_terminal_for_kitty_graphics(terminal)
}

/// All that `terminal` is, for an engine of the same format, or nothing.
pub(super) fn whole(terminal: &GhosttyTerminal<'static>) -> Vec<u8> {
    match terminal.encode_snapshot_alloc(None) {
        Ok(bytes) => bytes.map_or_else(Vec::new, |bytes| bytes.to_vec()),
        Err(err) => {
            warn!(error = %err, "a terminal is carried as a picture only");
            Vec::new()
        }
    }
}

fn read(whole: &[u8]) -> Result<GhosttyTerminal<'static>, libghostty_vt::Error> {
    let mut decoder = Decoder::new_buf(whole)?;
    decoder.set_max_continuation_bytes(CONTINUATION_LIMIT)?;
    decoder.set_retain_continuation(true)?;
    decoder.decode()
}

impl TerminalActor {
    /// Take up `state` before the actor runs.
    ///
    /// A picture has one screen and few of the modes, so it is drawn only when
    /// the engine's own state is not there or in a format that this one can't
    /// read.
    pub(crate) fn go_on_from(&mut self, state: &EngineState, scrollback: ScrollbackLimits) {
        if !state.whole.is_empty() {
            match self.take_up(&state.whole, scrollback) {
                Ok(terminal) => {
                    // What the actor itself knows of the program is read from
                    // this. The engine has it already, so it goes to the one
                    // that is replaced.
                    self.seed_before_run(&state.rest);
                    self.terminal
                        .replace(CanonicalTerminal::Plain(Some(terminal)));
                    if let Some(terminal) = self.terminal.borrow().try_terminal() {
                        self.typed.starts_below(terminal);
                    }
                    self.publish_input_snapshot();
                    return;
                }
                Err(err) => warn!(error = %err, "a terminal goes on from its picture"),
            }
        }
        self.seed_before_run(&state.picture);
        self.seed_before_run(&state.rest);
    }

    fn take_up(
        &self,
        whole: &[u8],
        scrollback: ScrollbackLimits,
    ) -> Result<GhosttyTerminal<'static>, TerminalActorError> {
        let mut terminal = read(whole)?;
        prepare(&mut terminal, scrollback)?;
        Self::install_effects(&mut terminal, &self.size_report, &self.effects)?;
        if let Some(tx) = &self.process.pty_tx {
            let fast = self.process.pty.as_ref().map(|pty| &pty.fast);
            Self::install_pty_writer(&mut terminal, tx, fast.map(std::sync::Arc::downgrade))?;
        }
        Ok(terminal)
    }
}

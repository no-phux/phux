//! An engine goes on where the one in the process before it was.

use libghostty_vt::Terminal as GhosttyTerminal;
use libghostty_vt::snapshot::{FeedDecoder, FeedIncrementalDecoder};
use phux_config_core::limits::ScrollbackLimits;
use phux_terminal_api::handoff::{EngineCopy, EngineState, StoredEngine};
use phux_vt::snapshot::{EncodedSnapshot, SnapshotCaptureLimits};

use super::{TerminalActor, TerminalActorError, canonical::CanonicalTerminal, warn};

/// So much of a sequence that was cut goes over with the rest.
const CONTINUATION_LIMIT: usize = 64 * 1024 * 1024;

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
pub(super) fn whole(terminal: &mut GhosttyTerminal<'static>) -> Option<EngineCopy> {
    // Nothing is sent, so nothing is too much.
    const ALL: SnapshotCaptureLimits = SnapshotCaptureLimits {
        max_bytes: usize::MAX,
        max_record_bytes: u32::MAX as usize,
        max_records: usize::MAX,
        max_rows: usize::MAX,
    };
    let copy = EncodedSnapshot::capture(terminal, ALL).map_err(|why| why.to_string());
    let copy = copy.and_then(|copy| {
        let seen = copy.prefix_records.last().map_or(0, |last| last.end);
        let parts = copy.history.iter().map(|part| part.range.len());
        let parts = std::iter::once(seen).chain(parts).map(u32::try_from);
        let parts = parts.collect::<Result<_, _>>();
        Ok(EngineCopy {
            bytes: copy.bytes,
            parts: parts.map_err(|why| why.to_string())?,
        })
    });
    copy.inspect_err(|why| warn!(%why, "a terminal is carried as a picture"))
        .ok()
}

/// An engine that shows what the one before it showed, and takes in the
/// history of that one a part at a time.
#[derive(Debug)]
pub(crate) struct Filling {
    engine: FeedIncrementalDecoder<'static>,
    left: StoredEngine,
    /// Turns since the last part.
    turns: u8,
}

/// So many turns at most between two parts. One is enough to pack a part, but output can come faster
/// than it is packed, and the file that the parts are in is kept for as long as any are left.
const MOST_TURNS: u8 = 4;

fn unread(why: &std::io::Error) -> TerminalActorError {
    TerminalActorError::Refused(format!("what the terminal was can't be read: {why}"))
}

impl Filling {
    pub(crate) fn begin(mut left: StoredEngine) -> Result<Self, TerminalActorError> {
        let mut engine = FeedDecoder::new(usize::MAX)?;
        engine.set_max_continuation_bytes(CONTINUATION_LIMIT)?;
        engine.set_retain_continuation(true)?;
        // The engine looks at the start of the part after the one it takes in.
        for _ in 0..2 {
            if let Some(part) = left.part().map_err(|why| unread(&why))? {
                engine.feed(&part)?;
            }
        }
        Ok(Self {
            engine: engine.ready()?,
            left,
            turns: 0,
        })
    }

    /// Count one more turn without a part. Whether there were enough of them.
    pub(super) const fn has_waited(&mut self) -> bool {
        self.turns += 1;
        self.turns >= MOST_TURNS
    }

    /// Take in one part. Whether more is left.
    pub(crate) fn step(&mut self) -> Result<bool, TerminalActorError> {
        self.turns = 0;
        if let Some(part) = self.left.part().map_err(|why| unread(&why))? {
            self.engine.feed(&part)?;
        }
        Ok(self.engine.next()?.is_some())
    }

    pub(super) const fn terminal(&self) -> &GhosttyTerminal<'static> {
        self.engine.terminal()
    }

    pub(super) fn terminal_mut(&mut self) -> &mut GhosttyTerminal<'static> {
        self.engine.terminal_mut()
    }

    pub(super) fn into_terminal(self) -> GhosttyTerminal<'static> {
        self.engine.into_terminal()
    }
}

impl TerminalActor {
    /// Take up `state` before the actor runs.
    ///
    /// # Errors
    ///
    /// The engine can't read it. An empty terminal would look as if all was well.
    pub(crate) fn go_on_from(
        &mut self,
        state: &EngineState,
        scrollback: ScrollbackLimits,
    ) -> Result<(), TerminalActorError> {
        let Some(whole) = &state.whole else {
            self.seed_before_run(&state.picture);
            self.seed_before_run(&state.rest);
            return Ok(());
        };
        let filling = self.take_up(whole.clone(), scrollback)?;
        // What the actor itself knows of the program is read from this. The
        // engine has it already, so it goes to the one that is replaced.
        self.seed_before_run(&state.rest);
        self.terminal
            .replace(CanonicalTerminal::Filling(Box::new(filling)));
        self.owe_packing();
        if let Some(terminal) = self.terminal.borrow().try_terminal() {
            self.typed.starts_below(terminal);
        }
        self.publish_input_snapshot();
        Ok(())
    }

    fn take_up(
        &self,
        whole: StoredEngine,
        scrollback: ScrollbackLimits,
    ) -> Result<Filling, TerminalActorError> {
        let mut filling = Filling::begin(whole)?;
        let terminal = filling.terminal_mut();
        prepare(terminal, scrollback)?;
        Self::install_effects(terminal, &self.size_report, &self.effects)?;
        if let Some(tx) = &self.process.pty_tx {
            let fast = self.process.pty.as_ref().map(|pty| &pty.fast);
            Self::install_pty_writer(terminal, tx, fast.map(std::sync::Arc::downgrade))?;
        }
        Ok(filling)
    }
}

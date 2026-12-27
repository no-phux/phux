//! Packs the history of a pane that nobody reads: 50,000 lines take 80 MB, and 3 MB packed.
//!
//! The engine does the packing, a page a step, and opens what is read by itself. All panes share one
//! thread, so their steps take turns: a key waits for one page at most, however many panes are due.

use std::cell::Cell;
use std::time::Duration;

use libghostty_vt::terminal::{CompressionMode, CompressionResult};
use tokio::time::Instant;

use super::{TerminalActor, canonical::CanonicalTerminal};

/// From the first output to packing. Output does not put it off, so a pane that never stops is packed too.
const SETTLE: Duration = Duration::from_secs(2);
/// Between two steps of one pane. A flood of output replaces history faster than this packs it, and is
/// not worth packing.
const PACE: Duration = Duration::from_millis(20);
/// Between two steps of any panes.
const APART: Duration = Duration::from_millis(2);

thread_local! {
    /// When the next turn on this thread is free.
    static FREE: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn turn_after(wait: Duration) -> Instant {
    let due = Instant::now() + wait;
    let turn = FREE.get().map_or(due, |free| free.max(due));
    FREE.set(Some(turn + APART));
    turn
}

/// What a pane has to pack.
#[derive(Clone, Copy, Debug, Default)]
pub(super) enum Packing {
    /// Nothing, so there is no timer.
    #[default]
    Idle,
    /// Something changed, and is left alone until then.
    Settling(Instant),
    /// It is this pane's turn then.
    Turn(Instant),
}

impl TerminalActor {
    /// Output, a resize or another engine may have left history to pack.
    pub(super) fn owe_packing(&mut self) {
        if matches!(self.packing, Packing::Idle) {
            self.packing = Packing::Settling(Instant::now() + SETTLE);
        }
    }

    /// When [`Self::service_packing`] is due.
    pub(super) const fn packing_at(&self) -> Option<Instant> {
        match self.packing {
            Packing::Idle => None,
            Packing::Settling(at) | Packing::Turn(at) => Some(at),
        }
    }

    pub(super) fn service_packing(&mut self) {
        self.packing = match self.packing {
            Packing::Settling(_) => Packing::Turn(turn_after(Duration::ZERO)),
            Packing::Turn(_) if self.pack_a_page() => Packing::Turn(turn_after(PACE)),
            Packing::Idle | Packing::Turn(_) => Packing::Idle,
        };
    }

    /// Whether more is left.
    fn pack_a_page(&self) -> bool {
        let _timer = crate::perf::HISTORY_PACK.timer();
        let mut canonical = self.terminal.borrow_mut();
        let Some(terminal) = canonical.try_terminal_mut() else {
            return false;
        };
        let has_more = match terminal.compress(CompressionMode::Incremental) {
            Ok(result) => result == CompressionResult::Pending,
            Err(error) => {
                tracing::warn!(%error, "history not packed");
                false
            }
        };
        let CanonicalTerminal::Filling(filling) = &mut *canonical else {
            return has_more;
        };
        // What is here is packed before more is taken in: after an upgrade every pane takes in its
        // history at the same time, and open it is many times as large.
        if !has_more || filling.has_waited() {
            canonical.fill_a_part();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use phux_config_core::limits::ScrollbackLimits;
    use phux_terminal_api::handoff::EngineState;

    use super::*;
    use crate::actor::test_support::on_local;
    use crate::actor::tests_lifecycle::leave::stored;

    type Tested<T = ()> = Result<T, Box<dyn std::error::Error>>;

    fn pane(lines: u32) -> Tested<TerminalActor> {
        let mut actor = TerminalActor::new(80, 24)?.actor;
        for line in 0..lines {
            actor.feed_for_test(
                format!("\x1b[3{}mline {line}\x1b[0m 漢字\r\n", line % 8).as_bytes(),
            );
        }
        Ok(actor)
    }

    fn held(actor: &TerminalActor) -> Tested<u64> {
        let canonical = actor.terminal.borrow();
        let terminal = canonical.try_terminal().ok_or("no terminal")?;
        Ok(terminal.memory_usage()?.primary.resident_bytes)
    }

    fn replay(actor: &TerminalActor) -> Tested<Vec<u8>> {
        Ok(actor.synthesize_with_scrollback(Some(u32::MAX))?.scrollback)
    }

    /// The pane as the next server has it at first.
    fn goes_on(old: &TerminalActor) -> Tested<TerminalActor> {
        let copy = (old.terminal.borrow_mut().try_terminal_mut())
            .and_then(crate::actor::goes_on::whole)
            .ok_or("no copy")?;
        let state = EngineState {
            whole: Some(stored(&copy)?),
            ..EngineState::default()
        };
        let mut actor = pane(0)?;
        actor.go_on_from(&state, ScrollbackLimits::default())?;
        Ok(actor)
    }

    fn is_filling(actor: &TerminalActor) -> bool {
        matches!(&*actor.terminal.borrow(), CanonicalTerminal::Filling(_))
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn history_is_packed_once_output_settles_and_reads_the_same() -> Tested {
        on_local!(async {
            let mut actor = pane(9_000)?;
            let (before, text) = (held(&actor)?, replay(&actor)?);
            let mut steps = 0;
            while let Some(at) = actor.packing_at() {
                tokio::time::sleep_until(at).await;
                actor.service_packing();
                steps += 1;
            }
            assert!(steps > 5, "a page a step: {steps}");
            let after = held(&actor)?;
            assert!(after * 4 < before, "{before} to {after}");
            assert_eq!(replay(&actor)?, text);
            assert!(actor.packing_at().is_none(), "no timer at rest");
            Ok(())
        })
        .await
    }

    /// Every pane does this at once after an upgrade, so what one holds on the way counts as often as
    /// there are panes.
    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn history_is_packed_while_it_is_taken_in() -> Tested {
        on_local!(async {
            let old = pane(9_000)?;
            let (open, text) = (held(&old)?, replay(&old)?);
            let mut actor = goes_on(&old)?;
            let mut most = 0;
            while let Some(at) = actor.packing_at() {
                tokio::time::sleep_until(at).await;
                actor.service_packing();
                most = most.max(held(&actor)?);
            }
            assert!(most * 4 < open, "{most} of {open}");
            assert_eq!(replay(&actor)?, text);
            Ok(())
        })
        .await
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_pane_that_never_stops_printing_takes_in_all_of_its_history() -> Tested {
        on_local!(async {
            let mut actor = goes_on(&pane(9_000)?)?;
            let mut turns = 0;
            while is_filling(&actor) && turns < 200 {
                for line in 0..500 {
                    actor.feed_for_test(format!("\x1b[3{}mflood {line}\r\n", line % 8).as_bytes());
                }
                tokio::time::sleep_until(actor.packing_at().ok_or("no turn")?).await;
                actor.service_packing();
                turns += 1;
            }
            assert!(!is_filling(&actor), "after {turns} turns");
            Ok(())
        })
        .await
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn panes_take_turns_and_output_does_not_put_packing_off() -> Tested {
        on_local!(async {
            let mut panes: Vec<_> = (0..5).map(|_| pane(3_000)).collect::<Tested<_>>()?;
            let due = panes[0].packing_at();
            tokio::time::advance(SETTLE).await;
            panes[0].feed_for_test(b"more\r\n");
            assert_eq!(panes[0].packing_at(), due);
            for pane in &mut panes {
                pane.service_packing();
            }
            let turns: Vec<_> = panes.iter().filter_map(TerminalActor::packing_at).collect();
            assert_eq!(turns.len(), panes.len());
            assert!(
                turns.windows(2).all(|two| two[1] - two[0] >= APART),
                "{turns:?}"
            );
            Ok(())
        })
        .await
    }
}

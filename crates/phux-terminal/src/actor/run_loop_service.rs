//! Bounded service opportunities between ingress bursts. The ordinary select
//! arms still park/wake the idle actor; this walk never awaits or drains a queue.
//! Rotation prevents a busy snapshot client from starving timers, while the
//! outer select retains cancellation/input/resize precedence.

use futures_util::FutureExt;

use super::{RunLoopState, TerminalActor, sleep_until};

const SERVICE_SLOTS: usize = 12;

#[derive(Default)]
pub(super) struct ServiceRotation {
    /// Ingress owes a service opportunity before its next turn.
    pub(super) due: bool,
    /// First slot inspected on the next opportunity.
    next: usize,
}

impl TerminalActor {
    pub(super) fn service_pending_turn(&mut self, state: &mut RunLoopState) {
        state.service.due = false;
        for offset in 0..SERVICE_SLOTS {
            let slot = (state.service.next + offset) % SERVICE_SLOTS;
            let served = if slot < 7 {
                self.try_request(slot)
            } else {
                self.try_timer(slot, state)
            };
            if served {
                state.service.next = (slot + 1) % SERVICE_SLOTS;
                return;
            }
        }
    }

    fn try_request(&mut self, slot: usize) -> bool {
        match slot {
            0 => self
                .snapshot_rx
                .try_recv()
                .map(|r| self.reply_bounded_snapshot(r))
                .is_ok(),
            1 => self
                .set_default_colors_rx
                .try_recv()
                .map(|r| self.install_client_default_colors(r))
                .is_ok(),
            2 => {
                let screen = self.screen_rx.try_recv();
                let served = screen.map(|r| self.reply_screen_state(r)).is_ok();
                served || {
                    let text = self.text_rx.try_recv();
                    text.map(|r| self.reply_text_block(r)).is_ok()
                }
            }
            3 => self.upgrade_rx.try_recv().map(|r| self.leave(r)).is_ok(),
            4 => self
                .process_rx
                .try_recv()
                .map(|r| self.reply_process_facet(r))
                .is_ok(),
            5 => self
                .control_rx
                .try_recv()
                .map(|r| self.handle_control_request(r))
                .is_ok(),
            6 => self
                .agent_parent_rx
                .try_recv()
                .map(|r| self.handle_agent_parent_request(r))
                .is_ok(),
            _ => unreachable!("request slot"),
        }
    }

    fn try_timer(&mut self, slot: usize, state: &mut RunLoopState) -> bool {
        match slot {
            7 => sleep_until(self.resized_at)
                .now_or_never()
                .map(|()| self.tell_resized())
                .is_some(),
            8 if self.in_output_burst => state
                .idle_tick
                .tick()
                .now_or_never()
                .map(|_| self.maybe_emit_idle())
                .is_some(),
            9 if self.agent_detect.is_some() => state
                .detect_tick
                .tick()
                .now_or_never()
                .map(|scheduled| self.service_detect_tick(scheduled, state))
                .is_some(),
            10 if self.keep_owed() => state
                .keep_tick
                .tick()
                .now_or_never()
                .map(|_| self.service_keep())
                .is_some(),
            11 => sleep_until(self.packing_at())
                .now_or_never()
                .map(|()| self.service_packing())
                .is_some(),
            _ => false,
        }
    }
}

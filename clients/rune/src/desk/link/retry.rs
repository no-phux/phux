//! Window-level retry scheduling; transport reconnect remains runtime-owned.

use super::{BANNER_AFTER, Desk, ENSURE_AFTER, ENSURE_EVERY, Instant, now};
use phux_client_runtime::control::Status;
use rune::Tx;
use std::time::Duration;

/// The longest wait between automatic attempts on an ended connection.
const RETRY_CEILING: Duration = Duration::from_secs(30);
/// While a phone app is in front, the link is redialed at least this often
/// for the first [`HURRY_FOR`] of an outage, whatever the runtime's ladder
/// has widened to: a restarted server answers within a second of
/// listening, not at the ladder's next 8 s step.
const HURRY_EVERY: Duration = Duration::from_secs(1);
const HURRY_FOR: Duration = Duration::from_secs(30);
/// The one wake that polls again while a phone is hurrying an outage.
const HURRY_WAKE: rune::WakeKey = rune::WakeKey::new(0x6875_7272_795f_7068);
/// The wait before automatic attempt `tries`: 2 s doubling to the ceiling.
fn backoff(tries: u32) -> Duration {
    Duration::from_secs(2u64.saturating_mul(1u64 << tries.min(8))).min(RETRY_CEILING)
}
impl Desk {
    /// Once per poll: keep trying while the connection is down. True when
    /// the window should redraw.
    pub(in crate::desk) fn tend_link(&mut self, tx: &mut Tx) -> bool {
        if self.quick_idle() {
            return false;
        }
        // The view of 1.x has nothing to connect while protocol 2 is shown.
        let link = !self.shows_two() && self.tend_link_state(tx);
        // Also tended mid-poll (`animate_arrivals`): what changed there
        // redraws here.
        self.tend_stage(tx);
        link | std::mem::take(&mut self.link.stage.dirty)
    }

    fn tend_link_state(&mut self, tx: &mut Tx) -> bool {
        if self.link_is_up() {
            let was_down = self.link.down_since.is_some();
            self.link.up();
            return was_down | self.restore_on_return();
        }
        let now = now(&self.link);
        if self.link.down_since.is_none() {
            self.link.down_since = Some(now);
            tx.wake_after(BANNER_AFTER);
        }
        // The banner has nothing else to redraw it.
        let due = self.link.is_down_for(BANNER_AFTER);
        let warn = due && !std::mem::replace(&mut self.link.warned, due);
        let dead = self
            .connection
            .client
            .as_ref()
            .is_none_or(|c| c.status().is_terminal());
        if self.link.finding {
            warn
        } else if dead {
            warn | self.tend_dead(now, tx)
        } else {
            self.tend_dialing();
            self.hurry_phone(tx);
            warn
        }
    }

    /// A phone in front, early in an outage: cut the backoff short about
    /// once a second. A redial in flight carries on; the next wait is
    /// skipped.
    pub(super) fn hurry_phone(&mut self, tx: &mut Tx) {
        let Some(client) = &self.connection.client else {
            return;
        };
        if self.phone.is_none() || !self.focused || self.link.is_down_for(HURRY_FOR) {
            return;
        }
        let now = now(&self.link);
        let target = if let Some(at) = self.link.hurried
            && now.saturating_duration_since(at) < HURRY_EVERY
        {
            at + HURRY_EVERY
        } else {
            client.nudge();
            self.link.hurried = Some(now);
            now + HURRY_EVERY
        };
        // Keyed and anchored to the next hurry: animation frames move one
        // deadline rather than adding a frame's worth of timers, and the
        // wake cannot slide a second from every poll and starve.
        tx.wake_after_key(HURRY_WAKE, target.saturating_duration_since(now));
    }

    /// Whether this failed client is a fresh replacement that answered
    /// `HELLO_OK` before its first attach. That is the one case where a
    /// prompt retry beats the widened ladder; a server that only ever
    /// answers HELLO stays on it because the recovery is spent once.
    fn hello_recovery_due(&self) -> bool {
        !self.link.hello_recovery_used
            && self.connection.status == Status::Failed
            && self.connection.client.as_ref().is_some_and(|client| {
                client.status() == Status::Failed
                    && client.last_error().is_none_or(|error| {
                        !phux_client_runtime::reconnect::is_fatal_refusal_detail(&error)
                    })
                    && client.with_control(|control| {
                        !control.attached_once() && control.server().is_some()
                    })
            })
    }

    /// An ended connection: a new one on a widening schedule.
    pub(super) fn tend_dead(&mut self, now: Instant, tx: &mut Tx) -> bool {
        if self.stuck() {
            return false;
        }
        // The live client can die between the poll's observation and this
        // pass. Scheduling from the stale pair would lock in the widened
        // wait before the observation that proves HELLO progress (or a
        // refusal) lands; wait for the next poll's authoritative copy.
        if self.connection.client.is_some() && !self.connection.status.is_terminal() {
            return false;
        }
        let Some(at) = self.link.retry_at else {
            if self.hello_recovery_due() {
                self.link.tries = 0;
                self.link.hello_recovery_used = true;
            }
            let wait = backoff(self.link.tries);
            self.link.retry_at = Some(now + wait);
            tx.wake_after(wait);
            return false;
        };
        if now < at {
            return false;
        }
        self.link.retry_at = None;
        self.link.tries += 1;
        self.attempt();
        true
    }

    /// A live client walking its ladder, whose every step wakes this: a
    /// local server may need starting.
    pub(super) fn tend_dialing(&mut self) {
        let local = self.machines.current.is_none() && self.launch.can_ensure();
        let since = self
            .link
            .last_ensure
            .map(|at| now(&self.link).saturating_duration_since(at));
        let due = since.is_none_or(|since| since >= ENSURE_EVERY);
        if local && due && self.link.is_down_for(ENSURE_AFTER) {
            self.find_server();
        }
    }
}

#[cfg(test)]
mod tests;

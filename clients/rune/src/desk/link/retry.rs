//! Window-level retry scheduling; transport reconnect remains runtime-owned.

use super::{BANNER_AFTER, Desk, ENSURE_AFTER, ENSURE_EVERY, Instant};
use rune::Tx;
use std::time::Duration;

/// The longest wait between automatic attempts on an ended connection.
const RETRY_CEILING: Duration = Duration::from_secs(30);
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
        if self.link_is_up() {
            let was_down = self.link.down_since.is_some();
            self.link.up();
            return was_down;
        }
        let now = Instant::now();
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
            warn
        }
    }

    /// An ended connection: a new one on a widening schedule.
    pub(super) fn tend_dead(&mut self, now: Instant, tx: &mut Tx) -> bool {
        if self.stuck() {
            return false;
        }
        let Some(at) = self.link.retry_at else {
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
        let since = self.link.last_ensure.map(|at| at.elapsed());
        let due = since.is_none_or(|since| since >= ENSURE_EVERY);
        if local && due && self.link.is_down_for(ENSURE_AFTER) {
            self.find_server();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retries_widen_to_a_ceiling() {
        assert_eq!(backoff(0), Duration::from_secs(2));
        assert_eq!(backoff(1), Duration::from_secs(4));
        assert_eq!(backoff(3), Duration::from_secs(16));
        assert_eq!(backoff(9), RETRY_CEILING);
        assert_eq!(backoff(u32::MAX), RETRY_CEILING);
    }

    #[test]
    fn reconnect_feedback_lands_and_clears_without_moving_the_terminal() {
        use crate::test_support::{drive, live, terminal::Replica};
        use phux_client_runtime::control::Status;

        for (phone, size) in [(false, (1100.0, 720.0)), (true, (393.0, 852.0))] {
            for reduced in [false, true] {
                let replica = Replica::new(80, 24, 1);
                let mut desk = replica.window().with_phone(phone);
                replica.show(&mut desk);
                let mut rt = live::live(desk, size, rune::Env::new(true, 1.0));
                rt.set_system_reduced_motion(reduced);
                drive::settle_layout(&mut rt);
                let key = crate::ui::element_keys::pane_card(&replica.terminal);
                let pane = drive::rect(&rt, &key);
                rt.update(|d, tx| {
                    d.connection.status = Status::Connecting;
                    d.tend_link(tx);
                });
                rt.frame(drive::TICK);
                assert!(rt.find("reconnect-banner").is_none());

                rt.update(|d, tx| {
                    d.link.down_for(BANNER_AFTER);
                    assert!(d.tend_link(tx));
                });
                rt.frame(drive::TICK);
                assert_eq!(
                    rt.presented("reconnect-banner").expect("first warning").1,
                    1.0
                );
                assert_eq!(drive::rect(&rt, &key), pane);
                drive::run_frames(&mut rt, 3);
                let opacity = rt.presented("reconnect-banner").expect("shown banner").1;
                assert_eq!(opacity, 1.0, "phone={phone}, reduced={reduced}");
                assert_eq!(drive::rect(&rt, &key), pane);
                drive::settle_animations(&mut rt);

                rt.update(|d, tx| {
                    d.connection.status = Status::Attached;
                    assert!(d.tend_link(tx));
                });
                rt.frame(drive::TICK);
                assert!(
                    rt.presented("reconnect-banner").is_none(),
                    "clear when ready"
                );
                assert_eq!(drive::rect(&rt, &key), pane);
                drive::run_frames(&mut rt, 3);
                assert!(rt.presented("reconnect-banner").is_none());
                drive::settle_animations(&mut rt);
                assert!(rt.presented("reconnect-banner").is_none());
                assert_eq!(drive::rect(&rt, &key), pane);
            }
        }
    }
}

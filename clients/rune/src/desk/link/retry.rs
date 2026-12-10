//! Window-level retry scheduling; transport reconnect remains runtime-owned.

use super::{BANNER_AFTER, Desk, ENSURE_AFTER, ENSURE_EVERY, Instant, now};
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
        let link = self.tend_link_state(tx);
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
        if self
            .link
            .hurried
            .is_none_or(|at| now.saturating_duration_since(at) >= HURRY_EVERY)
        {
            client.nudge();
            self.link.hurried = Some(now);
        }
        tx.wake_after(HURRY_EVERY);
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
    fn controlled_clock_retries_a_failed_client_at_the_exact_deadline() {
        use crate::launch::Resolved;
        use phux_client_runtime::Runtime;
        use phux_client_runtime::control::{ControlOptions, Status};
        use std::sync::Arc;

        let mut desk = Desk::with_preferences(
            &Resolved::embedded(None),
            None,
            rune::prefs::Prefs::memory(),
        );
        let failed = Arc::new(Runtime::embedded(ControlOptions::default()));
        failed.with_control(|control| control.fail("connect: no answer"));
        desk.connection.client = Some(Arc::clone(&failed));
        desk.connection.status = Status::Failed;
        // Real time is already an hour beyond this fixture's deadline.
        let epoch = Instant::now()
            .checked_sub(Duration::from_secs(3600))
            .unwrap();
        desk.link.use_clock(epoch);
        let mut tx = Tx::default();
        desk.tend_link(&mut tx);
        assert_eq!(desk.link.retry_at, Some(epoch + backoff(0)));
        assert_eq!(desk.link.tries, 0);

        desk.set_clock(2.0 - 1e-9);
        desk.tend_link(&mut tx);
        assert!(Arc::ptr_eq(
            desk.connection.client.as_ref().unwrap(),
            &failed
        ));
        assert_eq!(desk.link.tries, 0);

        desk.set_clock(2.0);
        desk.tend_link(&mut tx);
        assert!(desk.connection.client.is_none());
        assert_eq!(desk.link.retry_at, None);
        assert_eq!(desk.link.tries, 1);
    }

    #[test]
    fn a_phone_in_front_cuts_the_backoff_short_early_in_an_outage() {
        use crate::test_support::terminal::Replica;
        use phux_client_runtime::control::Status;

        let hurried = |phone: bool, focused: bool, down: Duration| {
            let replica = Replica::new(80, 24, 1);
            let mut desk = replica.window().with_phone(phone);
            desk.focused = focused;
            desk.connection.status = Status::Connecting;
            desk.link.down_for(down);
            desk.tend_link(&mut Tx::default());
            desk.link.hurried.is_some()
        };
        assert!(hurried(true, true, Duration::from_secs(2)));
        assert!(
            !hurried(true, false, Duration::from_secs(2)),
            "in the background"
        );
        assert!(
            !hurried(false, true, Duration::from_secs(2)),
            "a desktop window"
        );
        assert!(
            !hurried(true, true, HURRY_FOR),
            "a long outage keeps the ladder"
        );
    }

    /// The banner rises in and fades out on the window's clock, a
    /// background reconnect's or not, while the terminal under it never
    /// moves: it only dims while it can't update, and comes back.
    #[test]
    fn reconnect_feedback_fades_in_and_out_without_moving_the_terminal() {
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
                let steady = |rt: &rune::Runtime<Desk>| {
                    let (rect, opacity) = rt.presented(&key).expect("the terminal");
                    assert_eq!(rect, pane, "phone={phone}, reduced={reduced}");
                    let least = crate::ui::tokens::OFFLINE_OPACITY - 1e-3;
                    assert!(opacity >= least, "dimmed, never gone: {opacity}");
                };
                rt.update(|d, tx| {
                    d.connection.status = Status::Connecting;
                    d.tend_link(tx);
                });
                rt.frame(drive::TICK);
                assert!(rt.find("reconnect-banner").is_none(), "a blip says nothing");

                rt.update(|d, tx| {
                    d.link.down_for(BANNER_AFTER);
                    assert!(d.tend_link(tx));
                });
                rt.frame(drive::TICK);
                let first = rt.presented("reconnect-feedback").expect("the warning").1;
                assert_eq!(first < 1.0, !reduced, "it fades in: {first}");
                steady(&rt);
                for _ in 0..30 {
                    rt.frame(drive::TICK);
                    steady(&rt);
                }
                let shown = rt.presented("reconnect-feedback").expect("shown").1;
                assert!((shown - 1.0).abs() < 1e-3, "{shown}");

                rt.update(|d, tx| {
                    d.connection.status = Status::Attached;
                    assert!(d.tend_link(tx));
                });
                rt.frame(drive::TICK);
                rt.frame(drive::TICK);
                let going = rt.presented("reconnect-feedback").map_or(0.0, |(_, o)| o);
                assert!(going < 1.0, "it fades out where it is: {going}");
                steady(&rt);
                for _ in 0..30 {
                    rt.frame(drive::TICK);
                    steady(&rt);
                }
                rt.update(|d, tx| {
                    d.tend_link(tx);
                });
                rt.frame(drive::TICK);
                assert!(rt.presented("reconnect-feedback").is_none(), "then gone");
                let (_, back) = rt.presented(&key).expect("the terminal");
                assert!((back - 1.0).abs() < 1e-3, "back at full: {back}");
            }
        }
    }
}

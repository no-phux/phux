//! The signals that end the process while a way to another computer is open.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use phux_resource::proc_query;
use tokio::signal::unix::{Signal, SignalKind, signal};
use tokio::sync::Semaphore;

use crate::commands::ForwardArgs;
use crate::commands::attach::bridge::LAST_FRAMES;

/// Which signals end the process where the way is carried.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ends {
    OnEvery,
    /// The verb itself sees to Ctrl-C.
    NotOnInterrupt,
    /// The verb sees to every signal.
    Never,
}

impl Ends {
    /// The one that goes on ends itself, and the others only ask.
    pub(super) const fn of_forward(args: &ForwardArgs) -> Self {
        if args.action.is_none() {
            Self::NotOnInterrupt
        } else {
            Self::OnEvery
        }
    }

    /// Hear them from now on. A signal that comes before [`Coming::come`] is
    /// kept for it, so begin before there is anything to take away.
    pub(super) fn watch(self) -> Coming {
        let one = |kind: SignalKind, ends: bool| {
            // Under `nohup` it goes on when its terminal is gone.
            if kind == SignalKind::hangup() && proc_query::ignores(kind.as_raw_value()) {
                return None;
            }
            let heard = signal(kind).ok().filter(|_| ends)?;
            Some((heard, 128 + kind.as_raw_value()))
        };
        Coming([
            one(SignalKind::interrupt(), self == Self::OnEvery),
            one(SignalKind::terminate(), self != Self::Never),
            one(SignalKind::hangup(), self != Self::Never),
        ])
    }
}

/// The signals that are heard, and the exit code for each.
pub(crate) struct Coming([Option<(Signal, i32)>; 3]);

/// Whether the verb sees to the signals, and no way ends the process.
static VERB_HEARS: AtomicBool = AtomicBool::new(false);

impl Coming {
    /// For a verb that has something to take back when it is stopped: from now
    /// on it hears every signal itself, also while a way is open. Until then
    /// they just end the process, so begin right before there is something.
    pub(crate) fn to_the_verb() -> Self {
        let coming = Ends::OnEvery.watch();
        VERB_HEARS.store(true, Ordering::SeqCst);
        coming
    }

    /// [`Self::come`], for a way: never once the verb hears them.
    pub(super) async fn end_the_way(mut self) -> i32 {
        let code = self.come().await;
        if VERB_HEARS.load(Ordering::SeqCst) {
            return std::future::pending().await;
        }
        code
    }

    /// Wait for one, and give the exit code that says which.
    pub(crate) async fn come(&mut self) -> i32 {
        let one = async |heard: &mut Option<(Signal, i32)>| {
            let (signals, code) = heard.as_mut()?;
            signals.recv().await.map(|()| *code)
        };
        let [interrupt, terminate, hangup] = &mut self.0;
        tokio::select! {
            Some(code) = one(interrupt) => code,
            Some(code) = one(terminate) => code,
            Some(code) = one(hangup) => code,
            else => std::future::pending().await,
        }
    }
}

/// One of the ways that are carried. A signal ends them all, and the process
/// only after the last has taken its socket away.
pub(super) struct Carried;

static CARRIED: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());
/// Closed once the process leaves, and never given anything.
static LEAVES: Semaphore = Semaphore::const_new(0);

/// Take every way away, for a process that ends or becomes another where
/// nothing is dropped any more. What was sent arrives first.
pub(crate) fn leave() {
    LEAVES.close();
    Carried::wait(LAST_FRAMES + Carried::LONGEST);
}

impl Carried {
    /// How long the others are waited for.
    const LONGEST: Duration = Duration::from_secs(1);

    pub(super) fn begins() -> Self {
        *CARRIED.0.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Self
    }

    /// Until the process leaves.
    pub(super) async fn left() {
        drop(LEAVES.acquire().await);
    }

    pub(super) fn end_all(self) {
        drop(self);
        Self::wait(Self::LONGEST);
    }

    fn wait(longest: Duration) {
        let left = CARRIED.0.lock().unwrap_or_else(PoisonError::into_inner);
        let _left = CARRIED
            .1
            .wait_timeout_while(left, longest, |left| *left > 0);
    }
}

impl Drop for Carried {
    fn drop(&mut self) {
        *CARRIED.0.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        CARRIED.1.notify_all();
    }
}

//! The signals that end the process while a way to another computer is open.

use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use crate::commands::ForwardArgs;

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

    /// Wait for one, and give the exit code that says which.
    pub(super) async fn come(self) -> i32 {
        use tokio::signal::unix::{SignalKind, signal};
        let one = async |kind: SignalKind, ends: bool| match signal(kind) {
            Ok(mut signals) if ends => signals.recv().await.map(|()| 128 + kind.as_raw_value()),
            _ => std::future::pending().await,
        };
        let code = tokio::select! {
            code = one(SignalKind::interrupt(), self == Self::OnEvery) => code,
            code = one(SignalKind::terminate(), self != Self::Never) => code,
            code = one(SignalKind::hangup(), self != Self::Never) => code,
        };
        match code {
            Some(code) => code,
            None => std::future::pending().await,
        }
    }
}

/// One of the ways that are carried. A signal ends them all, and the process
/// only after the last has taken its socket away.
pub(super) struct Carried;

static CARRIED: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

impl Carried {
    /// How long the others are waited for.
    const LONGEST: Duration = Duration::from_secs(1);

    pub(super) fn begins() -> Self {
        *CARRIED.0.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Self
    }

    pub(super) fn end_all(self) {
        drop(self);
        let left = CARRIED.0.lock().unwrap_or_else(PoisonError::into_inner);
        let _left = CARRIED
            .1
            .wait_timeout_while(left, Self::LONGEST, |left| *left > 0);
    }
}

impl Drop for Carried {
    fn drop(&mut self) {
        *CARRIED.0.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        CARRIED.1.notify_all();
    }
}

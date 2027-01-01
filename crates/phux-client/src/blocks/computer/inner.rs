//! What a [`Computer`](super::Computer) shares with what connects it.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use phux_client_runtime::connection::AttemptTrace;
use phux_core::SessionKey;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::FromClient;
use tokio::sync::{Notify, watch};

use super::owed::Settled;
use super::{News, Once, Records, State, Wake, Welcome};

/// See the [module](self).
pub(super) struct Inner {
    shared: Mutex<Shared>,
    asked: Notify,
    looked_for: Notify,
    left: watch::Sender<bool>,
    wake: Wake,
    last: AtomicU32,
}

/// Whoever has the computer. It is dropped with the last of them.
#[derive(Debug)]
pub(super) struct Left(pub(super) Arc<Inner>);

impl Drop for Left {
    fn drop(&mut self) {
        self.0.left.send_replace(true);
    }
}

#[derive(Debug)]
pub(super) struct Shared {
    pub(super) state: State,
    pub(super) records: Records,
    news: Vec<News>,
    asked: Asked,
    /// What the connection is recorded as.
    attempt: Option<AttemptTrace>,
    /// Whether nobody looked since the last wake.
    woken: bool,
}

/// The session that is shown, and one that is only looked at.
pub(super) type Shown = [Option<SessionKey>; 2];

/// What was asked for and is not taken yet.
#[derive(Debug, Default)]
pub(super) struct Asked {
    pub(super) shown: Shown,
    pub(super) once: Vec<(wire::OperationId, Once)>,
    pub(super) say: Vec<FromClient>,
    pub(super) look: bool,
    pub(super) moved: bool,
}

impl std::fmt::Debug for Inner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inner").finish_non_exhaustive()
    }
}

impl Inner {
    pub(super) fn new(wake: Wake) -> Self {
        Self {
            shared: Mutex::new(Shared {
                state: State::Looking { why: None },
                records: Records::default(),
                news: Vec::new(),
                asked: Asked::default(),
                attempt: None,
                woken: false,
            }),
            asked: Notify::new(),
            looked_for: Notify::new(),
            left: watch::Sender::new(false),
            wake,
            last: AtomicU32::new(0),
        }
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn take(&self) -> Vec<News> {
        let mut shared = self.lock();
        shared.woken = false;
        std::mem::take(&mut shared.news)
    }

    pub(super) fn tell(&self, what: impl FnOnce(&mut Asked)) {
        let mut shared = self.lock();
        what(&mut shared.asked);
        let looks = shared.asked.look || shared.asked.moved;
        drop(shared);
        self.asked.notify_one();
        if looks {
            self.looked_for.notify_one();
        }
    }

    pub(super) fn say(&self, message: FromClient) -> bool {
        let mut shared = self.lock();
        let is_here = matches!(shared.state, State::Here(_));
        if is_here {
            shared.asked.say.push(message);
        }
        drop(shared);
        self.asked.notify_one();
        is_here
    }

    /// Write down when that was.
    pub(super) fn record(&self, phase: &'static str) {
        let attempt = self.lock().attempt;
        if let Some(attempt) = attempt {
            attempt.record(phase);
        }
    }

    pub(super) fn number(&self) -> u32 {
        self.last.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Something is asked for.
    pub(super) async fn is_asked(&self) {
        self.asked.notified().await;
    }

    /// Somebody wants it looked for now.
    pub(super) async fn is_looked_for(&self) {
        self.looked_for.notified().await;
    }

    /// Nobody has it any more.
    pub(super) async fn is_left(&self) {
        // The sender is here, so it can't fail.
        let _ = self.left.subscribe().wait_for(|left| *left).await;
    }

    /// It answers. What was to be said on the connection before is of no use
    /// on this one.
    pub(super) fn comes(&self, welcome: Welcome) {
        self.happened(News::Here, |shared| {
            shared.state = State::Here(welcome);
            shared.attempt = AttemptTrace::current();
            shared.asked.say.clear();
        });
    }

    /// How it is now, if that is news.
    pub(super) fn is(&self, state: State) {
        if self.lock().state != state {
            self.happened(News::Away, |shared| shared.state = state);
        }
    }

    /// Everything that was asked for since the last call. Which sessions
    /// are shown stays.
    pub(super) fn asked(&self) -> Asked {
        let mut shared = self.lock();
        let shown = shared.asked.shown;
        let asked = std::mem::take(&mut shared.asked);
        shared.asked.shown = shown;
        asked
    }

    /// What is to be done once and was asked for since the last call.
    pub(super) fn once(&self) -> Vec<(wire::OperationId, Once)> {
        std::mem::take(&mut self.lock().asked.once)
    }

    /// Tell what became of these.
    pub(super) fn settled(&self, over: Vec<Settled>) {
        for (operation, how) in over {
            self.happened(News::Became { operation, how }, |_| {});
        }
    }

    /// Change what is shared and tell of it.
    pub(super) fn happened(&self, news: News, change: impl FnOnce(&mut Shared)) {
        let mut shared = self.lock();
        change(&mut shared);
        shared.news.push(news);
        let wakes = !std::mem::replace(&mut shared.woken, true);
        drop(shared);
        if wakes {
            (self.wake)();
        }
    }
}

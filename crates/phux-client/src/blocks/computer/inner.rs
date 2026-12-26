//! What a [`Computer`](super::Computer) shares with what connects it.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use phux_core::SessionKey;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::FromClient;
use tokio::sync::Notify;

use super::{News, Once, Records, State, Wake};

/// See the [module](self).
pub(super) struct Inner {
    shared: Mutex<Shared>,
    asked: Notify,
    wake: Wake,
    last: AtomicU32,
}

#[derive(Debug)]
pub(super) struct Shared {
    pub(super) state: State,
    pub(super) records: Records,
    news: Vec<News>,
    asked: Asked,
    /// Whether nobody looked since the last wake.
    woken: bool,
}

/// What was asked for and is not taken yet.
#[derive(Debug, Default)]
pub(super) struct Asked {
    pub(super) shown: Option<SessionKey>,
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
                woken: false,
            }),
            asked: Notify::new(),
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
        what(&mut self.lock().asked);
        self.asked.notify_one();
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

    pub(super) fn number(&self) -> u32 {
        self.last.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Everything that was asked for since the last call. Which session is
    /// shown stays.
    pub(super) fn asked(&self) -> Asked {
        let mut shared = self.lock();
        let shown = shared.asked.shown;
        let asked = std::mem::take(&mut shared.asked);
        shared.asked.shown = shown;
        asked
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

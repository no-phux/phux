//! Work off the main thread whose answer comes back as news on a channel.

use std::sync::mpsc::{Receiver, Sender, channel};

use rune::Waker;

use super::Desk;

/// Each window owns the receiver and gives workers a clone of the sender.
pub(super) struct Replies<T> {
    pub(super) sender: Sender<T>,
    pub(super) receiver: Receiver<T>,
}

impl<T> Default for Replies<T> {
    fn default() -> Self {
        let (sender, receiver) = channel();
        Self { sender, receiver }
    }
}

impl<T> Replies<T> {
    /// Collect before applying replies that need the whole window mutably.
    pub(super) fn drain(&self) -> Vec<T> {
        self.receiver.try_iter().collect()
    }
}

impl<T> std::fmt::Debug for Replies<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (&self.sender, &self.receiver).fmt(f)
    }
}

/// Run `job` on its own thread; each answer it sends wakes the window.
pub(super) fn spawn<D: Send + 'static>(
    sender: Sender<D>,
    waker: Option<Waker>,
    job: impl FnOnce(&dyn Fn(D)) + Send + 'static,
) {
    std::thread::spawn(move || {
        let send = |done| {
            let _ = sender.send(done);
            if let Some(waker) = &waker {
                waker();
            }
        };
        job(&send);
    });
}

impl Desk {}

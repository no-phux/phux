//! An in-memory connection: one JSON object a line, both ways.

use tokio::sync::mpsc;

/// Most lines waiting in one direction. Core gives up on a creator whose
/// queue is full.
const QUEUE: usize = 256;

/// One end of a connection. Dropping it is how either side goes away.
#[derive(Debug)]
pub struct Link {
    /// To the other end.
    pub send: mpsc::Sender<String>,
    /// From the other end.
    pub recv: mpsc::Receiver<String>,
}

/// Both ends of a new connection.
#[must_use]
pub fn link() -> (Link, Link) {
    let (to_b, from_a) = mpsc::channel(QUEUE);
    let (to_a, from_b) = mpsc::channel(QUEUE);
    let a = Link {
        send: to_b,
        recv: from_b,
    };
    let b = Link {
        send: to_a,
        recv: from_a,
    };
    (a, b)
}

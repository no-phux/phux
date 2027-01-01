//! A creator that is a program of its own, one JSON object a line.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use phux_core::Stamp;
use phux_core::block::{MAX_OPTIONS_BYTES, MAX_SAVED_BYTES};
use phux_resource::creator::{LineError, MAX_LINE_BYTES, RefusedCode, ToCore, ToCreator};
use tokio::sync::mpsc;

use super::registry::{ConnId, Registry};
use super::{Around, Keep, NotReading, Peer};

/// Most messages waiting for one creator to read.
pub const QUEUED_MESSAGES: usize = 256;

/// Most bytes waiting for one creator to read. One message may be longer when
/// nothing else waits.
pub const QUEUED_BYTES: usize = 8 * 1024 * 1024;

// A start still fits beside half of that: what it carries grows by a third as
// text, and a little for the rest.
const _: () = assert!(
    (MAX_OPTIONS_BYTES + MAX_SAVED_BYTES) / 3 * 4 + 256 * 1024 <= QUEUED_BYTES / 2,
    "a start must fit beside what waits"
);

/// Lines that are no message before the connection is cut. Each one before
/// that is only refused.
pub const BAD_LINES: u32 = 64;

/// Bytes a creator may send before it needs more credit. Never less than the
/// longest line.
pub(super) const CREDIT: u64 = 16 * 1024 * 1024;

const _: () = assert!(CREDIT >= MAX_LINE_BYTES as u64, "the longest line must fit");

/// What a creator may still send.
#[derive(Debug)]
pub(super) struct Credit {
    left: u64,
    /// Bytes taken and not given back yet. Many small ones are given back as
    /// one: a message for each would fill the creator's queue.
    owed: u64,
}

impl Credit {
    pub(super) const fn full() -> Self {
        Self {
            left: CREDIT,
            owed: 0,
        }
    }

    /// Pay for a message. How much was left if that was too little.
    fn pay(&mut self, cost: u64) -> Result<(), u64> {
        self.left = self.left.checked_sub(cost).ok_or(self.left)?;
        Ok(())
    }

    /// Give `cost` back, once it is worth a message.
    pub(super) fn give_back(&mut self, cost: u64) -> Option<u64> {
        let worth = CREDIT / 4;
        self.owed += cost;
        let due = self.owed > 0 && (self.owed >= worth || self.left < worth);
        due.then(|| {
            self.left += self.owed;
            std::mem::take(&mut self.owed)
        })
    }
}

/// The registry's end of a line to a program.
#[derive(Debug)]
pub struct Line {
    send: mpsc::Sender<String>,
    waiting: Arc<AtomicUsize>,
}

/// What waits to be written to the program. Dropping it says that the program
/// is gone.
#[derive(Debug)]
pub struct Outgoing {
    recv: mpsc::Receiver<String>,
    waiting: Arc<AtomicUsize>,
}

impl Line {
    /// A new line, and what whoever writes to the program reads from.
    #[must_use]
    pub fn new() -> (Self, Outgoing) {
        let (send, recv) = mpsc::channel(QUEUED_MESSAGES);
        let waiting = Arc::new(AtomicUsize::new(0));
        let outgoing = Outgoing {
            recv,
            waiting: waiting.clone(),
        };
        (Self { send, waiting }, outgoing)
    }
}

impl Outgoing {
    /// The next line, without its end. `None` once the registry has let the
    /// connection go and everything it said was read.
    pub async fn next(&mut self) -> Option<String> {
        let line = self.recv.recv().await?;
        self.waiting.fetch_sub(line.len(), Ordering::Relaxed);
        Some(line)
    }
}

impl Peer for Line {
    fn say(&self, message: ToCreator) -> Result<(), NotReading> {
        // Nothing the server says is longer than a line may be.
        let line = message.to_line().map_err(|_| NotReading)?;
        let size = line.len();
        let waiting = self.waiting.fetch_add(size, Ordering::Relaxed);
        let fits = waiting == 0 || waiting + size <= QUEUED_BYTES;
        if fits && self.send.try_send(line).is_ok() {
            return Ok(());
        }
        self.waiting.fetch_sub(size, Ordering::Relaxed);
        Err(NotReading)
    }

    fn room(&self) -> usize {
        if self.waiting.load(Ordering::Relaxed) > QUEUED_BYTES / 2 {
            return 0;
        }
        self.send.capacity().saturating_sub(QUEUED_MESSAGES / 2)
    }
}

impl<K: Keep, A: Around> Registry<K, A> {
    /// Take one line from a program, without its end.
    pub fn hear_line(&mut self, id: ConnId, line: &str, now: Stamp) {
        self.hear_text(id, line, line.len() as u64, now);
    }

    /// Take one line that was not UTF-8. Its bytes still cost their full size.
    pub fn hear_bad_line(&mut self, id: ConnId, bytes: usize, now: Stamp) {
        self.hear_text(id, "{", bytes as u64, now);
    }

    fn hear_text(&mut self, id: ConnId, line: &str, cost: u64, now: Stamp) {
        let Some(conn) = self.conns.get_mut(&id) else {
            return;
        };
        // Everything after the first message costs its whole length, before
        // anyone looks at it.
        let is_paid = conn.registered.is_some() || !conn.inbox.is_empty();
        let credit = conn.credit.as_mut().filter(|_| is_paid);
        if let Some(Err(left)) = credit.map(|credit| credit.pay(cost)) {
            let why = format!("sent {cost} bytes with {left} of credit");
            return self.turn_away(id, RefusedCode::Credit, vec![why]);
        }
        let cost = if is_paid { cost } else { 0 };
        match ToCore::from_line(line) {
            Ok(read) => self.hear(id, read.message, cost, now),
            Err(LineError::Unsupported { what, .. }) => {
                self.say(id, ToCreator::Unsupported { what });
                self.give_back(id, cost);
            }
            Err(error) => {
                conn.bad_lines += 1;
                if conn.bad_lines >= BAD_LINES {
                    let why = format!("{BAD_LINES} lines were no message; the last: {error}");
                    return self.turn_away(id, RefusedCode::Other, vec![why]);
                }
                self.say(id, not_a_message(&error));
                self.give_back(id, cost);
            }
        }
    }

    pub(super) fn give_back(&mut self, id: ConnId, cost: u64) {
        let credit = self
            .conns
            .get_mut(&id)
            .and_then(|conn| conn.credit.as_mut());
        if let Some(bytes) = credit.and_then(|credit| credit.give_back(cost)) {
            self.say(id, ToCreator::Credit { bytes });
        }
    }
}

fn not_a_message(error: &LineError) -> ToCreator {
    ToCreator::Refused {
        what: String::new(),
        why: format!("a line: {error}"),
        block: None,
        run: None,
        external: None,
        request: None,
    }
}

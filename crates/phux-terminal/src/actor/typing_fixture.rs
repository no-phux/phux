//! One pane's half of the typing path without its threads.
//!
//! A real actor and a real inline-write gate over a PTY that swallows bytes.
//! The caller runs
//! each stage itself, so a key costs the same instructions, allocations and
//! locks every time, and the handoffs between threads can be counted.
//!
//! `phux-server`'s `key_path` drives the server's half against it.

use std::io::Write;
use std::os::fd::OwnedFd;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};
use phux_resource::ResourceHandle;
use portable_pty::{Child, ChildKiller, ExitStatus, MasterPty};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::fast_pty::PtyFastPath;

use super::{
    DEFAULT_SCROLLBACK, EncodedInputRequest, HangupPolicy, PTY_WRITER_QUEUE, PtyEvent, PtyOwned,
    TerminalActor, park, pty_adopt,
};

fn press(key: PhysicalKey, mods: ModSet, text: Option<&str>, plain: char) -> KeyEvent {
    KeyEvent {
        action: KeyAction::Press,
        key,
        mods,
        consumed_mods: ModSet::empty(),
        composing: false,
        text: text.map(str::to_owned),
        unshifted_codepoint: Some(u32::from(plain)),
    }
}

/// `a`: written inline, unless the program changed the keyboard protocol.
#[must_use]
pub fn letter() -> KeyEvent {
    press(PhysicalKey::A, ModSet::empty(), Some("a"), 'a')
}

/// Enter: always queued.
#[must_use]
pub fn enter() -> KeyEvent {
    press(PhysicalKey::Enter, ModSet::empty(), None, '\r')
}

/// Ctrl-W: always queued.
#[must_use]
pub fn ctrl_w() -> KeyEvent {
    press(PhysicalKey::W, ModSet::CTRL, None, 'w')
}

/// What a program prints to turn on the Kitty keyboard protocol.
pub const KITTY_KEYS_ON: &[u8] = b"\x1b[>1u";

/// A pane whose stages the caller runs.
#[derive(Debug)]
pub struct TypingPane {
    actor: TerminalActor,
    handle: ResourceHandle,
    token: CancellationToken,
    fast: Arc<PtyFastPath>,
    writer_rx: mpsc::Receiver<EncodedInputRequest>,
    written: Arc<AtomicU64>,
}

/// Counts what reaches the PTY.
struct Sink(Arc<AtomicU64>);

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.fetch_add(bytes.len() as u64, Relaxed);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A child that never was and never ends.
#[derive(Debug)]
struct NoChild;

impl ChildKiller for NoChild {
    fn kill(&mut self) -> std::io::Result<()> {
        Ok(())
    }
    fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> {
        Box::new(Self)
    }
}

impl Child for NoChild {
    fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
        Ok(None)
    }
    fn wait(&mut self) -> std::io::Result<ExitStatus> {
        Ok(ExitStatus::with_exit_code(0))
    }
    fn process_id(&self) -> Option<u32> {
        None
    }
}

/// The parts [`TerminalActor::build`] takes in place of a spawned PTY.
pub(super) struct StubPty {
    pub(super) output: mpsc::Receiver<PtyEvent>,
    pub(super) input: mpsc::Sender<EncodedInputRequest>,
    pub(super) owned: PtyOwned,
}

impl TypingPane {
    /// An 80 by 24 pane with nothing on it.
    ///
    /// # Errors
    ///
    /// When `/dev/null` or the terminal engine is unavailable.
    pub fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let written = Arc::new(AtomicU64::new(0));
        let (input, writer_rx) = mpsc::channel(PTY_WRITER_QUEUE);
        // Never read: the caller hands output to `Self::output`.
        let (_, output) = mpsc::channel(1);
        let null = OwnedFd::from(std::fs::File::open("/dev/null")?);
        let master: Arc<Mutex<Box<dyn MasterPty + Send>>> =
            Arc::new(Mutex::new(Box::new(pty_adopt::AdoptedMaster::new(null))));
        let fast = PtyFastPath::new(
            input.clone(),
            Arc::clone(&master),
            Box::new(Sink(Arc::clone(&written))),
        );
        let owned = PtyOwned {
            master,
            child: Box::new(NoChild),
            reader: park::PtyReader::absent(),
            drain_budget: std::time::Duration::ZERO,
            writer_thread: None,
            fast: Arc::clone(&fast),
        };
        let bundle = TerminalActor::build(
            80,
            24,
            super::actor_types::PtySource::Stub(Box::new(StubPty {
                output,
                input,
                owned,
            })),
            DEFAULT_SCROLLBACK,
            CancellationToken::new(),
            None,
            HangupPolicy::default(),
        )?;
        Ok(Self {
            actor: bundle.actor,
            handle: bundle.handle,
            token: bundle.token,
            fast,
            writer_rx,
            written,
        })
    }

    /// What the server registers for this pane.
    #[must_use]
    pub fn handle(&self) -> ResourceHandle {
        self.handle.clone()
    }

    /// The pane's cancellation token.
    #[must_use]
    pub fn token(&self) -> CancellationToken {
        self.token.clone()
    }

    /// Bytes that reached the PTY.
    #[must_use]
    pub fn written(&self) -> u64 {
        self.written.load(Relaxed)
    }

    /// The actor's turn: queue what the input lane sent to the writer.
    /// Returns how many requests it took.
    pub fn run_actor(&mut self) -> usize {
        let mut taken = 0;
        while let Ok(request) = self.actor.process.encoded_input_rx.try_recv() {
            phux_perf::echo_hop::record("actor");
            self.actor.service_encoded_input(request);
            taken += 1;
        }
        taken
    }

    /// The writer thread's turn. Returns how many requests it wrote.
    pub fn run_writer(&mut self) -> usize {
        let mut wrote = 0;
        while let Ok(request) = self.writer_rx.try_recv() {
            let _ = self.fast.serve_queued(request);
            wrote += 1;
        }
        wrote
    }

    /// The program printed `chunk`: parse it and broadcast it.
    ///
    /// # Panics
    ///
    /// When the actor would have had to wait, which one chunk never makes it.
    pub fn output(&mut self, chunk: Bytes) {
        let read_at = std::time::Instant::now();
        let event = PtyEvent::Bytes { chunk, read_at };
        assert!(self.actor.service_pty_event_now(event), "one chunk waited");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TerminalInput;
    use phux_terminal_api::actor::TerminalResource as _;
    use phux_terminal_api::input::DirectWrite;

    /// A plain letter never reaches the actor, so its echo was never timed.
    #[test]
    fn an_inline_key_arms_the_echo_sample() -> Result<(), Box<dyn std::error::Error>> {
        let mut pane = TypingPane::new()?;
        let input = pane.handle().terminal()?.ordered_input.clone();
        let samples = || {
            let perf = (&crate::perf::ECHO_INLINE, &crate::perf::ECHO_SERVER);
            (perf.0.count(), perf.1.count())
        };
        let before = samples();
        let wrote = input.try_inline(&TerminalInput::Key(letter()));
        assert_eq!((wrote, pane.written()), (DirectWrite::Wrote, 1));
        assert_eq!((pane.run_actor(), pane.run_writer()), (0, 0));
        pane.output(Bytes::from_static(b"a"));
        assert_eq!(samples(), (before.0 + 1, before.1));
        pane.output(Bytes::from_static(b"more"));
        assert_eq!(samples(), (before.0 + 1, before.1), "one sample a key");
        Ok(())
    }
}

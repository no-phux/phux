//! What a Terminal hands its app to carry across a graceful upgrade
//!: the PTY to re-adopt and a replay snapshot, as plain data.

use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt as _;
use std::sync::Arc;

use bytes::Bytes;
use tokio::sync::oneshot;

/// Request a Terminal's graceful-upgrade handoff.
///
/// The engine reads no more of the program's output until [`ProcessHandoff::hold`]
/// is dropped, and takes the program back then. It drops `reply` when the
/// program ended meanwhile or does not read what was typed.
#[derive(Debug)]
pub struct UpgradeHandleRequest {
    /// What the next engine goes on from.
    pub wants: Wants,
    /// Reply channel; dropping the receiver is benign.
    pub reply: oneshot::Sender<ProcessHandoff>,
}

/// Drawing a long history and writing it each take a while, so an engine does
/// only one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wants {
    /// [`ProcessHandoff::engine`], and the program stays with this engine.
    /// When it is `copied` and nothing changed since, nothing is written.
    Copy {
        /// The last copy is still there.
        copied: bool,
    },
    /// The same, or the picture when that can't be written, and the program.
    Engine {
        /// The last copy is still there.
        copied: bool,
    },
    /// What any engine can draw. It has one screen and few of the modes.
    Picture,
}

/// One Terminal's upgrade handoff.
///
/// The descriptors to re-adopt plus a replay snapshot. `master_fd`/`child_pid`
/// are `None` without a live process (skipped). The fields name what the
/// upgrade blob persists.
#[derive(Debug)]
pub struct ProcessHandoff {
    /// Owned duplicate of the master fd, taken under the master lock.
    pub master_fd: Option<OwnedFd>,
    /// Child PID on the slave side, re-adopted via `waitpid` after the exec.
    pub child_pid: Option<i32>,
    /// Current width in cells.
    pub cols: u16,
    /// Current height in cells.
    pub rows: u16,
    /// Cell size in pixels, if a client reported one.
    pub cell_px: Option<(u16, u16)>,
    /// The live title the child set, if any. Not the user-set title, which
    /// lives on the registry.
    pub osc_title: Option<String>,
    /// Live cwd, falling back to the last known one.
    pub cwd: Option<String>,
    /// All that the engine is. When this and the picture are empty, it is as
    /// the last copy says.
    pub engine: Option<EngineCopy>,
    /// Replayable viewport snapshot, when there is a picture.
    pub vt_replay_bytes: Vec<u8>,
    /// Replayable history that precedes the viewport, or empty.
    pub scrollback_bytes: Vec<u8>,
    /// The pane's OSC 7577 token, so a report after the upgrade still verifies.
    /// [`Debug`] prints only that a token is present.
    pub program_resume_token: Option<RedactedToken>,
    /// What the program last said of itself, to be said again.
    pub program_status: Vec<u8>,
    /// The start of a sequence or a character whose rest is still to come. It
    /// goes into the next engine after everything else.
    pub unfinished: Vec<u8>,
    /// Dropping it gives the program back to this engine.
    pub hold: TakeBack,
}

/// All that an engine is, both screens and every mode, for one of the same
/// format.
#[derive(Debug, Clone)]
pub struct EngineCopy {
    /// Its parts, one after the other.
    pub bytes: Bytes,
    /// How long they are. The first is what is seen, and enough to go on; the
    /// others are the history, the newest first.
    pub parts: Vec<u32>,
}

/// An [`EngineCopy`] in an open file, read a part at a time.
#[derive(Debug, Clone)]
pub struct StoredEngine {
    /// Others may be in there too.
    pub file: Arc<File>,
    /// Where the next part begins.
    pub at: u64,
    /// How long the parts are that were not read yet.
    pub parts: std::vec::IntoIter<u32>,
}

impl StoredEngine {
    /// The next part, or `None` after the last one.
    ///
    /// # Errors
    ///
    /// The file can't be read, or ends before.
    pub fn part(&mut self) -> io::Result<Option<Vec<u8>>> {
        let Some(&len) = self.parts.as_slice().first() else {
            return Ok(None);
        };
        let mut part = vec![0; len as usize];
        self.file.read_exact_at(&mut part, self.at)?;
        self.at += u64::from(len);
        self.parts.next();
        Ok(Some(part))
    }
}

/// What an engine goes on from.
#[derive(Debug, Default)]
pub struct EngineState {
    /// [`ProcessHandoff::engine`].
    pub whole: Option<StoredEngine>,
    /// What draws the terminal, when there is no `whole`.
    pub picture: Vec<u8>,
    /// What the program said last, and the start of what it says next.
    pub rest: Vec<u8>,
}

impl EngineState {
    /// Only what draws it.
    #[must_use]
    pub fn drawn(picture: Vec<u8>) -> Self {
        Self {
            picture,
            ..Self::default()
        }
    }
}

/// Held while a program is handed over.
#[derive(Debug)]
pub struct TakeBack(#[expect(dead_code, reason = "only its drop is heard")] oneshot::Sender<Never>);

/// Nothing is ever said but that the hold is gone.
#[derive(Debug)]
enum Never {}

/// The engine's end of a [`TakeBack`].
#[derive(Debug)]
pub struct TakenBack(oneshot::Receiver<Never>);

impl TakeBack {
    /// One, and what hears when it is dropped.
    #[must_use]
    pub fn new() -> (Self, TakenBack) {
        let (hold, back) = oneshot::channel();
        (Self(hold), TakenBack(back))
    }
}

impl TakenBack {
    /// Until the hold is dropped. A call that is dropped loses nothing.
    pub async fn wait(&mut self) {
        let _ = (&mut self.0).await;
    }
}

/// A token that debug output never shows. Serialized only inside the upgrade blob.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct RedactedToken(String);

impl RedactedToken {
    /// Wrap `token`.
    #[must_use]
    pub fn new(token: impl Into<String>) -> Self {
        Self(token.into())
    }

    /// Borrow the token. Callers must not log it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for RedactedToken {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("RedactedToken([redacted])")
    }
}

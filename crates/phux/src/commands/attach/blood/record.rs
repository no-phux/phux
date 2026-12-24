//! `--rec` for the Blood client. The client writes into a pipe, and what comes
//! out goes on to the terminal and to the recorder of the built-in UI.
//!
//! The recorder has a thread of its own, so that a slow disk does not hold up
//! the screen. When it falls too far behind, or cannot write, the recording
//! ends there and the attach goes on.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use phux_client::attach::AttachError;
use phux_record::cast::CastVersion;
use phux_tui::attach::record::SessionRecorder;
use tokio::io::{AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::process::ChildStdout;

/// The most output that waits for the disk.
const MOST_WAITING: usize = 64 << 20;
/// How often a quiet recorder looks for marks and a new terminal size.
const LOOK: Duration = Duration::from_millis(100);
/// How long an ended client's pipe may stay open without a byte in it, which
/// a program it left behind could do.
const QUIET: Duration = Duration::from_secs(1);

type Chunk = (Instant, Vec<u8>);

/// Where the client's output is handed to the recorder.
pub(super) struct Tap {
    to: Option<Sender<Chunk>>,
    waiting: Arc<AtomicUsize>,
    most: usize,
    /// Set when the recorder is given up on.
    behind: Arc<AtomicBool>,
}

/// The recorder at work. Finish it after its [`Tap`] is gone.
pub(super) struct Recording(JoinHandle<Option<String>>);

/// Starts a recording at `path`, or says why there can be none.
pub(super) fn start(path: &Path) -> Result<(Tap, Recording), AttachError> {
    start_with(path, MOST_WAITING)
}

fn start_with(path: &Path, most: usize) -> Result<(Tap, Recording), AttachError> {
    let (to, from) = channel();
    let (opened, opens) = channel();
    let waiting = Arc::new(AtomicUsize::new(0));
    let behind = Arc::new(AtomicBool::new(false));
    let (path, left, late) = (path.to_owned(), waiting.clone(), behind.clone());
    let thread = std::thread::Builder::new()
        .name("phux-rec".to_owned())
        .spawn(move || {
            // The interoperable version, as in the built-in UI's `--rec`.
            match SessionRecorder::create(&path, None, CastVersion::V2) {
                Ok(recorder) => {
                    let _ = opened.send(Ok(()));
                    record(recorder, &from, &left, &late)
                }
                Err(error) => {
                    let _ = opened.send(Err(error));
                    None
                }
            }
        })?;
    opens
        .recv()
        .unwrap_or_else(|_| Err(std::io::Error::other("the recorder did not start").into()))?;
    let tap = Tap {
        to: Some(to),
        waiting,
        most,
        behind,
    };
    Ok((tap, Recording(thread)))
}

fn record(
    mut recorder: SessionRecorder,
    from: &Receiver<Chunk>,
    waiting: &AtomicUsize,
    behind: &AtomicBool,
) -> Option<String> {
    let mut next = None;
    loop {
        match next.take().map_or_else(|| from.recv_timeout(LOOK), Ok) {
            Ok((at, bytes)) => {
                recorder.poll_resize();
                recorder.record_at(at, &bytes);
                waiting.fetch_sub(bytes.len(), Ordering::Relaxed);
                match from.try_recv() {
                    Ok(chunk) => next = Some(chunk),
                    // A mark is timed when it is found: not before what waits.
                    Err(TryRecvError::Empty | TryRecvError::Disconnected) => recorder.poll_marks(),
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                recorder.poll_resize();
                recorder.poll_marks();
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    recorder.poll_marks();
    let closed = recorder.finish_in_place();
    if behind.load(Ordering::Relaxed) {
        return Some("the disk was too slow".to_owned());
    }
    (recorder.failure().map(ToOwned::to_owned)).or_else(|| closed.err().map(|e| e.to_string()))
}

impl Recording {
    /// Waits until all of it is written. Answers why it is not complete.
    pub(super) fn finish(self) -> Option<String> {
        self.0
            .join()
            .unwrap_or_else(|_| Some("the recorder crashed".to_owned()))
    }
}

impl Tap {
    /// Never waits.
    fn output(&mut self, bytes: &[u8]) {
        let Some(to) = &self.to else { return };
        let waiting = self.waiting.fetch_add(bytes.len(), Ordering::Relaxed);
        if waiting.saturating_add(bytes.len()) > self.most {
            self.behind.store(true, Ordering::Relaxed);
            self.to = None;
        } else if to.send((Instant::now(), bytes.to_vec())).is_err() {
            self.to = None;
        }
    }
}

/// The client's output on its way to the terminal and the recorder.
pub(super) struct Relay {
    task: tokio::task::JoinHandle<()>,
    reading: Arc<AtomicBool>,
}

impl Relay {
    pub(super) fn start(from: ChildStdout, tap: Tap) -> Self {
        Self::to(tokio::io::stdout(), from, tap)
    }

    fn to(terminal: impl AsyncWrite + Send + Unpin + 'static, from: ChildStdout, tap: Tap) -> Self {
        let reading = Arc::new(AtomicBool::new(false));
        let task = tokio::spawn(relay(from, terminal, tap, reading.clone()));
        Self { task, reading }
    }

    /// Waits for what a client that has ended still had in the pipe.
    pub(super) async fn rest(mut self) {
        while tokio::time::timeout(QUIET, &mut self.task).await.is_err() {
            if self.reading.load(Ordering::Relaxed) {
                self.task.abort();
            }
        }
    }
}

async fn relay(
    mut from: ChildStdout,
    mut terminal: impl AsyncWrite + Unpin,
    mut tap: Tap,
    reading: Arc<AtomicBool>,
) {
    let mut bytes = vec![0; 64 << 10];
    loop {
        reading.store(true, Ordering::Relaxed);
        let Ok(count @ 1..) = from.read(&mut bytes).await else {
            return;
        };
        reading.store(false, Ordering::Relaxed);
        // The client learns that the terminal is gone when its pipe closes.
        if terminal.write_all(&bytes[..count]).await.is_err() || terminal.flush().await.is_err() {
            return;
        }
        tap.output(&bytes[..count]);
    }
}

#[cfg(test)]
mod tests {
    use std::io::BufRead as _;
    use std::time::{Duration, Instant};

    use phux_record::cast::read_cast;
    use tokio::io::AsyncReadExt as _;

    use super::{Recording, Relay, start, start_with};

    #[test]
    fn a_recording_holds_what_was_put_out() {
        let dir = tempfile::tempdir().expect("directory");
        let path = dir.path().join("a.cast");
        let (mut tap, recording) = start(&path).expect("start");
        for word in ["one ", "two"] {
            tap.output(word.as_bytes());
        }
        drop(tap);
        assert_eq!(recording.finish(), None);
        let file = std::fs::File::open(&path).expect("open");
        let (_, events) = read_cast(std::io::BufReader::new(file)).expect("a cast");
        let text: String = events.iter().map(|event| event.data.as_str()).collect();
        assert_eq!(text, "one two");
    }

    #[test]
    fn a_place_that_cannot_be_written_is_refused_at_the_start() {
        let dir = tempfile::tempdir().expect("directory");
        assert!(start(&dir.path().join("none/a.cast")).is_err());
    }

    #[test]
    fn a_write_that_fails_ends_the_recording_and_not_the_output() {
        let dir = tempfile::tempdir().expect("directory");
        let path = pipe_in(dir.path());
        // It takes the header, and nothing after it.
        let from = path.clone();
        let reader = std::thread::spawn(move || {
            let pipe = std::fs::File::open(from).expect("open");
            let mut header = String::new();
            std::io::BufReader::new(pipe).read_line(&mut header)
        });
        let (mut tap, recording) = start(&path).expect("start");
        reader.join().expect("reader").expect("a header");
        for _ in 0..100 {
            tap.output(&[b'a'; 4096]);
        }
        drop(tap);
        let why = recording.finish().expect("a reason");
        assert!(why.contains("Broken pipe"), "{why}");
    }

    /// Runs `script` as the client, on a terminal that takes 64 bytes at a
    /// time, and waits for its end before the rest is read.
    async fn relayed(script: &str) -> (Vec<u8>, Duration, Recording) {
        let dir = tempfile::tempdir().expect("directory");
        let (tap, recording) = start(&dir.path().join("a.cast")).expect("start");
        let mut client = tokio::process::Command::new("/bin/sh")
            .args(["-c", script])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("run sh");
        let (terminal, mut screen) = tokio::io::duplex(64);
        let relay = Relay::to(terminal, client.stdout.take().expect("pipe"), tap);
        let shown = tokio::spawn(async move {
            let mut all = Vec::new();
            screen.read_to_end(&mut all).await.expect("read");
            all
        });
        client.wait().await.expect("wait");
        let ended = Instant::now();
        relay.rest().await;
        (shown.await.expect("screen"), ended.elapsed(), recording)
    }

    #[tokio::test]
    async fn what_an_ended_client_left_in_the_pipe_is_shown() {
        let script = "head -c 60000 /dev/zero | tr '\\0' a; printf '[end]'";
        let (shown, _, recording) = relayed(script).await;
        assert_eq!(shown.len(), 60005);
        assert!(shown.ends_with(b"[end]"));
        assert_eq!(recording.finish(), None);
    }

    #[tokio::test]
    async fn a_program_the_client_left_behind_is_not_waited_for() {
        let (shown, took, _) = relayed("sleep 20 & echo bye").await;
        assert_eq!(shown, b"bye\n");
        assert!(took < Duration::from_secs(10), "{took:?}");
    }

    fn pipe_in(dir: &std::path::Path) -> std::path::PathBuf {
        let path = dir.join("pipe");
        let made = std::process::Command::new("mkfifo").arg(&path).status();
        assert!(made.expect("run mkfifo").success());
        path
    }

    #[test]
    fn a_disk_that_does_not_keep_up_holds_nothing_up() {
        let dir = tempfile::tempdir().expect("directory");
        let path = pipe_in(dir.path());
        // It is opened, and not read until the output is over.
        let from = path.clone();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let reader = std::thread::spawn(move || {
            let mut pipe = std::fs::File::open(from).expect("open");
            let _ = wait.recv();
            std::io::copy(&mut pipe, &mut std::io::sink())
        });
        let (mut tap, recording) = start_with(&path, 1 << 20).expect("start");
        let began = Instant::now();
        for _ in 0..1000 {
            tap.output(&[b'a'; 4096]);
        }
        assert!(began.elapsed() < Duration::from_secs(5), "it waited");
        assert!(tap.to.is_none(), "it kept all of it in memory");
        drop(tap);
        let _ = go.send(());
        assert_eq!(recording.finish().as_deref(), Some("the disk was too slow"));
        reader.join().expect("reader").expect("read");
    }
}

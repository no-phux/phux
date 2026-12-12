//! Private file-backed stdin and nonblocking output sockets: no pipe
//! deadlocks, and closing a capture stops descendant writers at the sink.

use std::fs::File;
use std::io::{ErrorKind, Read, Seek, Write};
use std::os::{fd::OwnedFd, unix::net::UnixStream};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const MAX_OUTPUT: usize = 2 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(3);

pub(super) fn render(argv: &[String], source: &str, width: u16) -> Result<String, String> {
    run(argv, source, width, TIMEOUT).map_err(|error| format!("{error} · showing source"))
}

fn run(argv: &[String], source: &str, width: u16, timeout: Duration) -> Result<String, String> {
    let (mut command, mut streams) = prepare(argv, source, width)?;
    let mut child = command
        .spawn()
        .map_err(|e| format!("Couldn't start viewer: {e}"))?;
    // Command retains its configured handles across spawn. Only the child
    // should retain output writers.
    drop(command);
    let status = supervise(&mut child, &mut streams, timeout);
    // Only the exact process we spawned, and always reap it.
    if status.is_err() {
        let _ = child.kill();
    }
    let reaped = child.wait().map_err(io_error);
    status?;
    let reaped = reaped?;
    if !reaped.success() {
        let detail: String = streams.errors.text()?.chars().take(240).collect();
        return Err(format!("Viewer {reaped}: {}", detail.trim()));
    }
    streams.output.text()
}

fn prepare(argv: &[String], source: &str, width: u16) -> Result<(Command, Streams), String> {
    let input = input_file(source)?;
    let (output, out_writer) = Capture::pair()?;
    let (errors, err_writer) = Capture::pair()?;
    let mut command = command(argv, width)?;
    command
        .stdin(Stdio::from(input))
        .stdout(Stdio::from(OwnedFd::from(out_writer)))
        .stderr(Stdio::from(OwnedFd::from(err_writer)));
    Ok((command, Streams { output, errors }))
}

fn input_file(source: &str) -> Result<File, String> {
    let mut input = tempfile::tempfile().map_err(io_error)?;
    input.write_all(source.as_bytes()).map_err(io_error)?;
    input.rewind().map_err(io_error)?;
    Ok(input)
}

#[expect(
    clippy::literal_string_with_formatting_args,
    reason = "`{width}` is the viewer argv placeholder, not a format argument"
)]
fn command(argv: &[String], width: u16) -> Result<Command, String> {
    let (executable, rest) = argv
        .split_first()
        .filter(|(exe, _)| !exe.is_empty())
        .ok_or("Viewer command is empty")?;
    let width = width.to_string();
    let mut command = Command::new(executable);
    command
        .args(rest.iter().map(|arg| arg.replace("{width}", &width)))
        .env("COLUMNS", &width);
    // A renderer has no need for the enclosing agent's server credentials.
    for (key, _) in
        std::env::vars_os().filter(|(key, _)| key.to_string_lossy().starts_with("PHUX_"))
    {
        command.env_remove(key);
    }
    Ok(command)
}

struct Streams {
    output: Capture,
    errors: Capture,
}

impl Streams {
    fn drain(&mut self) -> Result<(), String> {
        self.output.drain()?;
        self.errors.drain()
    }
}

struct Capture {
    reader: UnixStream,
    bytes: Vec<u8>,
}

impl Drop for Capture {
    fn drop(&mut self) {
        // Signal the peer before the descriptor closes, so a child's
        // descendant writer sees BrokenPipe at the sink. Linux's SHUT_RDWR
        // sets SEND_SHUTDOWN on the peer at once, even while a concurrent
        // spawn transiently holds a duplicate descriptor (before CLOEXEC).
        // On Darwin/XNU SHUT_RDWR also ends the reader's read direction,
        // which can flush the peer's buffered output while a duplicate
        // reference still exists. Shutting down only the reader's send side
        // leaves that output and backpressure in place until the last
        // reference closes, which disconnects the peer with EPIPE.
        #[cfg(target_vendor = "apple")]
        let how = std::net::Shutdown::Write;
        #[cfg(not(target_vendor = "apple"))]
        let how = std::net::Shutdown::Both;
        let _ = self.reader.shutdown(how);
    }
}

impl Capture {
    fn pair() -> Result<(Self, UnixStream), String> {
        let (reader, writer) = UnixStream::pair().map_err(io_error)?;
        reader.set_nonblocking(true).map_err(io_error)?;
        Ok((
            Self {
                reader,
                bytes: Vec::new(),
            },
            writer,
        ))
    }

    fn drain(&mut self) -> Result<(), String> {
        let mut buffer = [0; 8192];
        loop {
            match self.reader.read(&mut buffer) {
                Ok(0) => return Ok(()),
                Ok(n) => {
                    if self.bytes.len() + n > MAX_OUTPUT {
                        return Err("Viewer output exceeded 2 MiB".into());
                    }
                    self.bytes.extend_from_slice(&buffer[..n]);
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(()),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(io_error(error)),
            }
        }
    }

    fn text(mut self) -> Result<String, String> {
        let text = String::from_utf8(std::mem::take(&mut self.bytes))
            .map_err(|_| "Viewer output is not UTF-8")?;
        Ok(text
            .chars()
            .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
            .collect())
    }
}

fn supervise(child: &mut Child, streams: &mut Streams, timeout: Duration) -> Result<(), String> {
    let started = Instant::now();
    loop {
        streams.drain()?;
        if child.try_wait().map_err(io_error)?.is_some() {
            // Include the child's final bytes, but never wait for descendants.
            return streams.drain();
        }
        if started.elapsed() >= timeout {
            return Err("Viewer timed out after its deadline".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "`map_err` hands over the error by value"
)]
fn io_error(error: std::io::Error) -> String {
    format!("Viewer I/O failed: {error}")
}

#[cfg(test)]
pub(super) fn test_run(
    argv: &[String],
    source: &str,
    width: u16,
    timeout: Duration,
) -> Result<String, String> {
    run(argv, source, width, timeout)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fill the writer's kernel socket buffer, non-blocking, so the next
    /// write can only block or fail. Bounded well under the cap `MAX_OUTPUT`
    /// guards in the reader.
    fn fill_socket_buffer(writer: &mut UnixStream) {
        writer.set_nonblocking(true).unwrap();
        let chunk = [b'x'; 8192];
        let mut filled = 0usize;
        loop {
            let slice: &[u8] = if filled == 0 { &chunk } else { b"x" };
            match writer.write(slice) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) => panic!("filling the socket: {error}"),
            }
            assert!(filled < 8 * 1024 * 1024, "the socket buffer never filled");
        }
        assert!(filled > 0, "the socket buffer filled");
        writer.set_nonblocking(false).unwrap();
    }

    #[test]
    fn closing_a_full_capture_stops_an_independent_writer() {
        let (mut capture, mut writer) = Capture::pair().unwrap();
        // Feed and drain one chunk at a time so neither endpoint depends on
        // another thread being scheduled before the capture reaches its cap.
        let chunk = [b'x'; 8192];
        for _ in 0..(MAX_OUTPUT / chunk.len()) {
            writer.write_all(&chunk).unwrap();
            capture.drain().unwrap();
        }
        assert_eq!(capture.bytes.len(), MAX_OUTPUT);
        writer.write_all(b"x").unwrap();
        assert_eq!(capture.drain().unwrap_err(), "Viewer output exceeded 2 MiB");
        assert_eq!(capture.bytes.len(), MAX_OUTPUT);
        // Fill what the drained reader left room for, then close: the writer
        // must hear BrokenPipe, never a silent success.
        writer.set_write_timeout(Some(TIMEOUT)).unwrap();
        fill_socket_buffer(&mut writer);
        drop(capture);
        assert_eq!(
            writer.write_all(b"x").unwrap_err().kind(),
            ErrorKind::BrokenPipe
        );
    }

    /// A child's transient duplicate of the reader fd must not turn the
    /// capture's shutdown into a silent discard. Drop before filling, like
    /// the post-drain production state; pre-filling would mask the peer's
    /// flush and make the old shutdown look identical.
    #[test]
    fn closing_a_capture_with_an_inherited_reader_fd_still_stops_the_writer() {
        let (capture, mut writer) = Capture::pair().unwrap();
        let inherited = capture.reader.try_clone().unwrap();
        drop(capture);
        writer.set_nonblocking(true).unwrap();
        let chunk = [b'x'; 8192];
        let mut written = 0usize;
        let mut stopped = None;
        for _ in 0..128 {
            match writer.write(&chunk) {
                Ok(0) => {
                    stopped = Some(ErrorKind::WriteZero);
                    break;
                }
                Ok(n) => written += n,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => {
                    stopped = Some(error.kind());
                    break;
                }
            }
        }
        assert!(
            written < 1024 * 1024,
            "the capture's shutdown silently discarded {written} B"
        );
        let stopped = stopped.expect("the writer never stopped accepting bytes");
        #[cfg(target_vendor = "apple")]
        {
            assert_eq!(stopped, ErrorKind::WouldBlock, "backpressure holds");
            // `Shutdown::Write` also tells the peer its read side ended;
            // no shutdown at all would leave this `WouldBlock`.
            let mut byte = [0u8; 1];
            assert_eq!(writer.read(&mut byte).unwrap(), 0, "the peer reads EOF");
        }
        #[cfg(not(target_vendor = "apple"))]
        assert_eq!(
            stopped,
            ErrorKind::BrokenPipe,
            "shutdown(Both) signals the peer at once"
        );
        writer.set_write_timeout(Some(TIMEOUT)).unwrap();
        writer.set_nonblocking(false).unwrap();
        drop(inherited);
        assert_eq!(
            writer.write_all(b"x").unwrap_err().kind(),
            ErrorKind::BrokenPipe,
            "the last reader reference closing stops the writer"
        );
    }

    /// Negative control: a live capture never reports `BrokenPipe`, only a
    /// full buffer blocking or timing out; dropping it does.
    #[test]
    fn an_undropped_capture_never_reports_broken_pipe() {
        let (capture, mut writer) = Capture::pair().unwrap();
        fill_socket_buffer(&mut writer);
        writer
            .set_write_timeout(Some(Duration::from_millis(25)))
            .unwrap();
        let blocked = writer.write_all(b"x").unwrap_err();
        assert!(
            matches!(blocked.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut),
            "a live capture backpressures: {blocked}"
        );
        drop(capture);
        assert_eq!(
            writer.write_all(b"x").unwrap_err().kind(),
            ErrorKind::BrokenPipe
        );
    }
}

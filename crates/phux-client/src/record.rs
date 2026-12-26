//! Headless terminal capture: the observer half of session recording
//! (ADR-0060).
//!
//! Subscribes to one Terminal with `ATTACH_RESOURCE`
//! (`docs/protocol.md#commands-events-resources`), a non-resizing
//! observer subscription, and projects the pushed
//! frames into asciicast events. It must never send [`FrameKind::Attach`] or
//! [`FrameKind::ViewportResize`]: from a TTY-less recorder those would shrink
//! the live session to 80x24.
//!
//! The recorder negotiates [`ColorSupport::TrueColor`] so the server does not
//! downsample and the captured bytes are the PTY's verbatim. Timing
//! resolution is the server's output pacing, and a mid-session recording
//! opens on the viewport, not the scrollback.

use std::path::Path;
use std::time::{Duration, Instant};

use phux_protocol::caps::{BootstrapStreamProfile, ClientCapabilities, ColorSupport};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{AgentEvent, Command, CommandResult, FrameKind};
use phux_protocol::{BootstrapId, StreamId};
use phux_record::MarkInbox;
use phux_record::cast::CastEvent;

use crate::attach::AttachError;
use crate::attach::connection::Connection;

mod tape;

pub use tape::Tape;

/// Request id carried by the `ATTACH_RESOURCE` command.
const REQUEST_ATTACH: u32 = 1;
/// Request id carried by the best-effort `DETACH_RESOURCE` teardown.
const REQUEST_DETACH: u32 = 2;
/// Floor on the interval between two `progress` callbacks.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
/// How often a recording looks for marks.
const MARKS_INTERVAL: Duration = Duration::from_millis(100);

/// A finished headless capture, ready to be serialized as an asciicast.
///
/// `cols`/`rows` come from the first `BOOTSTRAP_BEGIN`, and `events` use
/// `phux-record`'s absolute-millisecond timebase with `t = 0` at bootstrap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadlessRecording {
    /// Grid width the recording must be replayed at.
    pub cols: u16,
    /// Grid height the recording must be replayed at.
    pub rows: u16,
    /// Wall-clock start of the capture, as Unix seconds — the asciicast
    /// header's `timestamp` key.
    pub started_unix: u64,
    /// The captured events, in arrival order.
    pub events: Vec<CastEvent>,
}

/// Record `terminal_id` as a pure observer until the pane exits, the server
/// goes away, `max_duration` elapses, or the caller hits Ctrl-C.
///
/// Every stop except a transport or protocol failure returns what was
/// captured: a truncated recording is still playable. `progress` gets the
/// elapsed time and event count, at most every 250 ms. Labels posted with
/// `phux rec mark` meanwhile become `m` events.
///
/// # Errors
///
/// Returns [`AttachError`] when the connect, the handshake, or the
/// subscription fails, when the server pushes an `ERROR` frame mid-stream
/// ([`AttachError::Refused`]), or on a transport failure that is not a clean
/// EOF.
#[allow(
    clippy::significant_drop_tightening,
    reason = "Connection::shutdown consumes the connection at its final use; an explicit drop afterward is impossible"
)]
pub async fn record_terminal(
    socket: &Path,
    terminal_id: ResourceId,
    max_duration: Option<Duration>,
    progress: impl FnMut(Duration, usize),
) -> Result<HeadlessRecording, AttachError> {
    let mut conn =
        Connection::connect_with_hello(socket, recorder_client_name(), recorder_client_caps())
            .await?;
    // Best-effort, as in the TUI's `--rec`: without it there are no marks.
    let marks = MarkInbox::register().ok();
    let outcome = record_on_connection(&mut conn, terminal_id, max_duration, marks, progress).await;
    conn.shutdown().await;
    outcome
}

/// [`record_terminal`] minus the connect and teardown, for the unit tests.
async fn record_on_connection(
    conn: &mut Connection,
    terminal_id: ResourceId,
    max_duration: Option<Duration>,
    marks: Option<MarkInbox>,
    progress: impl FnMut(Duration, usize),
) -> Result<HeadlessRecording, AttachError> {
    // Before the subscription exists there is nothing to tear down.
    let primed = subscribe(conn, &terminal_id).await?;
    let outcome = pump(conn, primed, max_duration, marks, progress).await;
    // Best-effort teardown: DETACH_RESOURCE is idempotent.
    let _ = conn
        .send(&FrameKind::Command {
            request_id: REQUEST_DETACH,
            command: Command::DetachResource {
                terminal_id: terminal_id.clone(),
            },
        })
        .await;
    conn.unbind_terminal(&terminal_id);
    outcome
}

/// Subscribe to the Terminal's content and event streams.
///
/// Returns the frames interleaved ahead of the `COMMAND_RESULT` (the priming
/// bootstrap, which is never re-sent), so the caller must capture them.
async fn subscribe(
    conn: &mut Connection,
    terminal_id: &ResourceId,
) -> Result<Vec<FrameKind>, AttachError> {
    let (result, primed) = conn
        .request(
            REQUEST_ATTACH,
            // A viewer records everything and can type nothing (ADR-0127).
            Command::attach_terminal(terminal_id.clone(), conn.observer_role_policy()),
        )
        .await?
        .into_parts();
    if let CommandResult::Error { message, .. } = result {
        return Err(AttachError::Refused(message));
    }

    conn.bind_terminal(terminal_id).await?;

    conn.send(&FrameKind::SubscribeEvents {
        terminal: Some(terminal_id.clone()),
        after_seq: None,
    })
    .await?;
    Ok(primed)
}

fn recorder_client_name() -> String {
    format!("phux-rec/{}", env!("CARGO_PKG_VERSION"))
}

const fn recorder_client_caps() -> ClientCapabilities {
    ClientCapabilities::new()
        .with_color_support(ColorSupport::TrueColor)
        .with_resource_kinds(phux_protocol::caps::ResourceKindSet::with(&[
            phux_protocol::ids::ResourceKind::Terminal,
        ]))
}

/// Drain the subscription into asciicast events until a stop condition.
async fn pump(
    conn: &mut Connection,
    primed: Vec<FrameKind>,
    max_duration: Option<Duration>,
    mut marks: Option<MarkInbox>,
    mut progress: impl FnMut(Duration, usize),
) -> Result<HeadlessRecording, AttachError> {
    let start = Instant::now();
    let mut state = Capture::new();

    // The priming snapshot predates the timer: it lands at t=0.
    for frame in primed {
        if state.absorb(frame, Duration::ZERO)? {
            return Ok(state.tape.finish());
        }
    }

    // Stop arms are built once: per-iteration futures would restart the
    // timer on every frame.
    let deadline = async move {
        match max_duration {
            Some(limit) => tokio::time::sleep(limit).await,
            // No cap: never resolve, so the select! arm is inert.
            None => std::future::pending::<()>().await,
        }
    };
    tokio::pin!(deadline);
    let interrupt = tokio::signal::ctrl_c();
    tokio::pin!(interrupt);

    let mut look = tokio::time::interval(MARKS_INTERVAL);
    look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    // Tick once up front: a pane that exits at once breaks before the
    // in-loop tick.
    let mut last_progress: Option<Instant> = Some(Instant::now());
    progress(start.elapsed(), state.tape.events());
    loop {
        let frame = tokio::select! {
            () = &mut deadline => break,
            // Ctrl-C (or a failed handler install) is a successful stop.
            _ = &mut interrupt => break,
            _ = look.tick(), if marks.is_some() => {
                state.tape.take_marks(&mut marks, start.elapsed());
                continue;
            }
            frame = conn.recv() => frame,
        };
        let elapsed = start.elapsed();
        match frame {
            Ok(frame) => {
                if state.absorb(frame, elapsed)? {
                    break;
                }
            }
            // A clean EOF: the server or session ended.
            Err(AttachError::Disconnected) => break,
            Err(err) => return Err(err),
        }
        if last_progress.is_none_or(|at| at.elapsed() >= PROGRESS_INTERVAL) {
            last_progress = Some(Instant::now());
            progress(elapsed, state.tape.events());
        }
    }

    state.tape.take_marks(&mut marks, start.elapsed());
    Ok(state.tape.finish())
}

/// The frame-to-event projection behind [`pump`].
struct Capture {
    tape: Tape,
    /// Active synthesized bootstrap and next required chunk sequence.
    bootstrap: Option<(ResourceId, StreamId, BootstrapId, u32)>,
}

impl Capture {
    fn new() -> Self {
        Self {
            tape: Tape::starts_now(),
            bootstrap: None,
        }
    }

    /// Project one server frame into zero or more events.
    ///
    /// Returns `Ok(true)` when the frame ends the recording.
    fn absorb(&mut self, frame: FrameKind, elapsed: Duration) -> Result<bool, AttachError> {
        match frame {
            FrameKind::BootstrapBegin {
                terminal_id,
                stream_id,
                bootstrap_id,
                profile: BootstrapStreamProfile::SynthesizedVtRaw,
                cols,
                rows,
                ..
            } => {
                self.tape.snapshot(cols, rows, &[], elapsed);
                self.bootstrap = Some((terminal_id, stream_id, bootstrap_id, 0));
                Ok(false)
            }
            FrameKind::BootstrapBegin { profile, .. } => Err(AttachError::Protocol(format!(
                "recorder requires synthesized raw VT bootstrap, got {profile:?}"
            ))),
            FrameKind::BootstrapChunk {
                terminal_id,
                stream_id,
                bootstrap_id,
                chunk_seq,
                payload,
            } => {
                let Some((expected_terminal, expected_stream, expected_bootstrap, next_chunk)) =
                    self.bootstrap.as_mut()
                else {
                    return Err(AttachError::Protocol(
                        "bootstrap chunk arrived before begin".to_owned(),
                    ));
                };
                if terminal_id != *expected_terminal
                    || stream_id != *expected_stream
                    || bootstrap_id != *expected_bootstrap
                    || chunk_seq != *next_chunk
                {
                    return Err(AttachError::Protocol(
                        "bootstrap chunk generation or sequence mismatch".to_owned(),
                    ));
                }
                *next_chunk = next_chunk.saturating_add(1);
                self.tape.output(&payload, elapsed);
                Ok(false)
            }
            FrameKind::BootstrapReady {
                terminal_id,
                stream_id,
                bootstrap_id,
                ..
            } => {
                let Some((expected_terminal, expected_stream, expected_bootstrap, _)) =
                    self.bootstrap.take()
                else {
                    return Err(AttachError::Protocol(
                        "bootstrap ready arrived before begin".to_owned(),
                    ));
                };
                if terminal_id != expected_terminal
                    || stream_id != expected_stream
                    || bootstrap_id != expected_bootstrap
                {
                    return Err(AttachError::Protocol(
                        "bootstrap ready generation mismatch".to_owned(),
                    ));
                }
                Ok(false)
            }
            // `seq` is the pump's per-consumer sequence id, not a timebase;
            // arrival order is the only ordering this projection needs.
            FrameKind::ResourceOutput { bytes, .. } => {
                self.tape.output(&bytes, elapsed);
                Ok(false)
            }
            FrameKind::Event {
                event: AgentEvent::ResourceClosed { exit_status },
                ..
            } => {
                self.tape.exit(exit_status, elapsed);
                Ok(true)
            }
            FrameKind::Error { message, .. } => Err(AttachError::Refused(message)),
            // Anything else the server interleaves (BELL, PONG, other agent
            // events) is not part of the byte stream a cast replays.
            _other => Ok(false),
        }
    }
}

#[cfg(test)]
mod tests;

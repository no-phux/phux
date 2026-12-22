//! Translate tmux-style key-specs into routed input events (ADR-0022).
//!
//! Each argument is a named key (`Enter`, `Tab`, `C-c`, `M-x`, ...) or a
//! literal string typed character by character. A literal run immediately
//! before `Enter` is instead one paste followed by the real key, so a
//! paste-aware TUI can tell text from submission. Bytes go through the same
//! [`StdinParser`](crate::attach::input::StdinParser) the interactive client
//! uses, and events ride the side-effect-free `ROUTE_INPUT` command
//! (docs/protocol.md): nothing attaches, subscribes, or resizes the pane. A
//! server with `ACKNOWLEDGED_INPUT` takes the whole list as one
//! `APPLY_INPUT` instead, so another client's input cannot land between two
//! of them.
//!
//! An argument is a key when it is one of these, matched ignoring case:
//!
//! - a `[keybindings]` key name
//!   ([`NAMED_KEYS`](phux_config::keybind::NAMED_KEYS), `F1`..=`F24`) or a
//!   tmux one (`PPage`, `NPage`, `PgUp`, `PgDn`, `IC`, `DC`, `BTab`,
//!   `BSpace`, `Return`);
//! - anything starting `C-`, `M-` or `S-` (stackable), followed by one ASCII
//!   character or a key name.
//!
//! [`check_keys`] refuses an empty argument, which types nothing, and an
//! argument that looks like a key but is none: a
//! modifier prefix without a key after it, `F` and digits outside 1-24, or
//! a word with a capital first letter one edit from a key name of four or
//! more letters starting with the same letter (`PageUpp`, `Entr`). Anything
//! else is text, so lowercase words (`and`, `lift`) always type as written.

use std::path::Path;

use phux_protocol::ResourceId;
use phux_protocol::caps::ServerFeature;
use phux_protocol::ids::InputOperationId;
use phux_protocol::input::InputEvent;
use phux_protocol::input::paste::{PasteEvent, PasteTrust};
use phux_protocol::wire::frame::{Command, CommandResult, ErrorCode};

use crate::agent_prompt::{ApplyVerdict, Refusal, SUBMIT_DEADLINE, backoff_schedule, classify};
use crate::attach::AttachError;
use crate::attach::connection::Connection;

mod document;
mod keys;
pub use document::{PastedDocument, SentDocument};
pub use keys::{KeySpecError, check_keys, events_for};

/// Send `keys` to a pre-resolved `pane` via `ROUTE_INPUT`.
///
/// # Errors
///
/// Connection or `ROUTE_INPUT` failures; an unknown pane is
/// [`AttachError::Refused`].
pub async fn send_to(socket: &Path, pane: ResourceId, keys: &[String]) -> Result<(), AttachError> {
    send_counted(socket, &pane, keys)
        .await
        .map(drop)
        .map_err(|failure| failure.error)
}

/// A [`send_counted`] that stopped partway.
#[derive(Debug)]
pub struct SendFailure {
    /// Input events the server acknowledged before the failure. Zero after a
    /// connect failure or a refusal of the first event (or of the whole
    /// batch): nothing reached the pane. Anything else means part of the keys
    /// did, or may have: a batch whose delivery is unknown counts in full.
    pub delivered: usize,
    /// Why it stopped.
    pub error: AttachError,
}

/// [`send_to`], answering how many input events the server acknowledged, so
/// a caller can tell "nothing sent" from "partly sent".
///
/// # Errors
///
/// A [`SendFailure`] carrying the events delivered before it.
pub async fn send_counted(
    socket: &Path,
    pane: &ResourceId,
    keys: &[String],
) -> Result<usize, SendFailure> {
    let mut conn = Connection::connect(socket)
        .await
        .map_err(|error| SendFailure {
            delivered: 0,
            error,
        })?;
    route_keys_counted(&mut conn, pane, keys).await
}

/// Paste `data` into a pre-resolved `pane` as one [`InputEvent::Paste`] via
/// `ROUTE_INPUT`.
///
/// The server brackets it when the pane has DEC mode 2004 on;
/// an [`PasteTrust::Untrusted`] payload may be dropped by the pane's policy
/// while the command still acks `Ok`.
///
/// # Errors
///
/// Connection or `ROUTE_INPUT` failures; an unknown pane is
/// [`AttachError::Refused`].
pub async fn paste_to(
    socket: &Path,
    pane: ResourceId,
    data: Vec<u8>,
    trust: PasteTrust,
) -> Result<(), AttachError> {
    let mut conn = Connection::connect(socket).await?;
    route_input(
        &mut conn,
        1,
        pane,
        InputEvent::Paste(PasteEvent { trust, data }),
    )
    .await
}

/// `data` as one paste followed by `Enter`.
///
/// The batch `phux agent prompt` and `phux paste --submit` write: `Enter`
/// last, so a partial write can only drop the submission. Empty `data` is
/// `Enter` alone. `Enter` comes
/// from the interactive [`StdinParser`](crate::attach::input::StdinParser),
/// so it matches `phux send-keys … Enter`.
#[must_use]
pub fn submit_events(data: Vec<u8>, trust: PasteTrust) -> Vec<InputEvent> {
    let mut events = Vec::new();
    if !data.is_empty() {
        events.push(InputEvent::Paste(PasteEvent { trust, data }));
    }
    events.extend(crate::attach::input::StdinParser::default().feed(b"\r"));
    events
}

/// [`paste_to`] and then `Enter`, as one `APPLY_INPUT`.
///
/// The pane receives the text and its submission together, and no other
/// client's input can land between them. `Enter` replaces one trailing
/// newline (LF or CRLF). With `quiet` (`(quiet, timeout)`), held as
/// [`paste_when_quiet`]. Never split into separate writes: a server without
/// `ACKNOWLEDGED_INPUT`, a satellite pane, or a payload over the
/// `APPLY_INPUT` caps is refused with nothing sent.
///
/// # Errors
///
/// As [`send_when_quiet`].
pub async fn paste_submit(
    socket: &Path,
    pane: &ResourceId,
    mut data: Vec<u8>,
    trust: PasteTrust,
    quiet: Option<(std::time::Duration, std::time::Duration)>,
) -> Result<QuietSend, SendFailure> {
    if data.ends_with(b"\r\n") {
        data.truncate(data.len() - 2);
    } else if data.last() == Some(&b'\n') {
        data.pop();
    }
    let events = submit_events(data, trust);
    apply_batch(socket, pane, events, quiet).await
}

/// Deliver each built [`InputEvent`] to `pane` over `conn`, in order.
pub(crate) async fn route_keys(
    conn: &mut Connection,
    pane: &ResourceId,
    keys: &[String],
) -> Result<(), AttachError> {
    route_keys_counted(conn, pane, keys)
        .await
        .map(drop)
        .map_err(|failure| failure.error)
}

/// [`route_keys`], counting the events acknowledged. One `APPLY_INPUT`
/// when the server takes it, else one `ROUTE_INPUT` per event.
async fn route_keys_counted(
    conn: &mut Connection,
    pane: &ResourceId,
    keys: &[String],
) -> Result<usize, SendFailure> {
    let events = events_for(keys);
    let total = events.len();
    let acknowledged = conn.negotiated_bootstrap().is_some_and(|negotiated| {
        negotiated
            .server_features
            .contains(ServerFeature::AcknowledgedInput)
    });
    // ponytail: a batch over the APPLY_INPUT caps falls back to per-event
    // ROUTE_INPUT, which another client can interleave; chunk it if that bites.
    if acknowledged
        && phux_client_core::input_replay::validate_apply_input_batch(&events).is_ok()
        && let Some(applied) = apply_whole(conn, pane, events.clone(), None).await
    {
        return applied.map(|()| total).map_err(|error| SendFailure {
            delivered: if matches!(error, Applied::Unknown(_)) {
                total
            } else {
                0
            },
            error: error.into_attach(),
        });
    }
    for (delivered, event) in events.into_iter().enumerate() {
        // Id 1 may have been a preceding GET_STATE on this connection.
        let request_id = u32::try_from(delivered)
            .unwrap_or(u32::MAX - 1)
            .saturating_add(2);
        route_input(conn, request_id, pane.clone(), event)
            .await
            .map_err(|error| SendFailure { delivered, error })?;
    }
    Ok(total)
}

/// How long `--when-quiet` holds input when no `--timeout` is given.
pub const DEFAULT_QUIET_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// How often a [`send_when_quiet`] asks again while someone types.
const QUIET_POLL: std::time::Duration = std::time::Duration::from_millis(200);

/// How a [`send_when_quiet`] ended without failing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuietSend {
    /// Written whole; this many input events.
    Sent(usize),
    /// Someone kept typing until the timeout; nothing was written.
    TimedOut,
    /// The server lacks `QUIET_INPUT`; nothing was sent.
    ServerTooOld,
}

impl QuietSend {
    /// A send that wrote nothing to `pane`, on the `--json` error contract
    /// with its exit status: `server_too_old` (2) or, for anything else,
    /// `timed_out` (124). `delivered` counts what earlier panes of a `#tag`
    /// received.
    #[must_use]
    pub fn refusal(self, pane: &ResourceId, delivered: usize) -> (crate::contract::Refusal, u8) {
        use crate::contract::{Refusal, codes};
        let pane = crate::selector::format_terminal_id(pane);
        let earlier = if delivered == 0 {
            String::new()
        } else {
            format!(" (earlier panes received {delivered} events)")
        };
        if self == Self::ServerTooOld {
            let message = format!(
                "the server cannot hold keys until {pane} is quiet; nothing was sent to it{earlier}"
            );
            let remedy = "upgrade the server, or send without --when-quiet";
            return (Refusal::new(codes::SERVER_TOO_OLD, message, remedy), 2);
        }
        let message = format!(
            "someone kept typing into {pane} until the timeout; nothing was sent to it{earlier}"
        );
        let remedy = "re-run later, or with a longer --timeout";
        (Refusal::new(codes::TIMED_OUT, message, remedy), 124)
    }
}

/// [`send_counted`], held until nobody is typing into `pane`.
///
/// One `APPLY_INPUT` the server writes only once no attached client has
/// typed into `pane` for `quiet` and no typed line is pending, asked again
/// until `timeout`. Never falls back to `ROUTE_INPUT`:
/// a satellite without `QUIET_INPUT`, or a batch over the `APPLY_INPUT`
/// caps, is refused with nothing sent.
///
/// # Errors
///
/// A [`SendFailure`]; `delivered` is the batch's size only when its delivery
/// is unknown.
pub async fn send_when_quiet(
    socket: &Path,
    pane: &ResourceId,
    keys: &[String],
    quiet: std::time::Duration,
    timeout: std::time::Duration,
) -> Result<QuietSend, SendFailure> {
    apply_batch(socket, pane, events_for(keys), Some((quiet, timeout))).await
}

/// [`paste_to`], held until nobody is typing into `pane`, as
/// [`send_when_quiet`]: one paste event, so `Sent(1)`.
///
/// # Errors
///
/// As [`send_when_quiet`].
pub async fn paste_when_quiet(
    socket: &Path,
    pane: &ResourceId,
    data: Vec<u8>,
    trust: PasteTrust,
    quiet: std::time::Duration,
    timeout: std::time::Duration,
) -> Result<QuietSend, SendFailure> {
    let events = vec![InputEvent::Paste(PasteEvent { trust, data })];
    apply_batch(socket, pane, events, Some((quiet, timeout))).await
}

/// `events` as one `APPLY_INPUT`, never split. With `quiet`
/// (`(quiet, timeout)`), asked again while someone types until `timeout`.
async fn apply_batch(
    socket: &Path,
    pane: &ResourceId,
    events: Vec<InputEvent>,
    quiet: Option<(std::time::Duration, std::time::Duration)>,
) -> Result<QuietSend, SendFailure> {
    let refused = |message: &str| SendFailure {
        delivered: 0,
        error: AttachError::Refused(message.to_owned()),
    };
    let mut conn = Connection::connect(socket)
        .await
        .map_err(|error| SendFailure {
            delivered: 0,
            error,
        })?;
    if quiet.is_some()
        && !conn
            .server_features_ext2()
            .contains(phux_protocol::caps::ServerFeatureExt2::QuietInput)
    {
        return Ok(QuietSend::ServerTooOld);
    }
    if quiet.is_none()
        && !conn.negotiated_bootstrap().is_some_and(|negotiated| {
            negotiated
                .server_features
                .contains(ServerFeature::AcknowledgedInput)
        })
    {
        return Err(refused(
            "the server cannot take this input as one write; nothing was sent (upgrade it)",
        ));
    }
    let total = events.len();
    if phux_client_core::input_replay::validate_apply_input_batch(&events).is_err() {
        return Err(refused("too much input for one send; nothing was sent"));
    }
    let quiet_ms = quiet.map(|(quiet, _)| u32::try_from(quiet.as_millis()).unwrap_or(u32::MAX));
    let deadline =
        tokio::time::Instant::now() + quiet.map_or_else(Default::default, |(_, timeout)| timeout);
    loop {
        match apply_whole(&mut conn, pane, events.clone(), quiet_ms).await {
            Some(Ok(())) => return Ok(QuietSend::Sent(total)),
            Some(Err(Applied::NotQuiet)) => {}
            Some(Err(error)) => {
                return Err(SendFailure {
                    delivered: if matches!(error, Applied::Unknown(_)) {
                        total
                    } else {
                        0
                    },
                    error: error.into_attach(),
                });
            }
            None => {
                return Err(refused(
                    "the pane's server cannot take this send; nothing was sent",
                ));
            }
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Ok(QuietSend::TimedOut);
        }
        tokio::time::sleep(QUIET_POLL.min(deadline - now)).await;
    }
}

/// Why one whole-batch `APPLY_INPUT` failed.
enum Applied {
    /// Nothing was written.
    NotWritten(AttachError),
    /// Nothing was written: someone is typing into the pane.
    NotQuiet,
    /// Some, all, or none of the batch may have reached the pane.
    Unknown(String),
}

impl Applied {
    fn into_attach(self) -> AttachError {
        match self {
            Self::NotWritten(error) => error,
            Self::NotQuiet => AttachError::Refused("someone is typing into the pane".to_owned()),
            Self::Unknown(message) => AttachError::Refused(message),
        }
    }
}

/// Write `events` to `pane` as one `APPLY_INPUT`, retried under one
/// operation id while another batch holds the pane. `None` when a satellite
/// cannot take it, which forwards nothing, so the caller may route instead.
async fn apply_whole(
    conn: &mut Connection,
    pane: &ResourceId,
    events: Vec<InputEvent>,
    quiet_ms: Option<u32>,
) -> Option<Result<(), Applied>> {
    let operation_id = InputOperationId::new(uuid::Uuid::new_v4().into_bytes())?;
    let mut delays = backoff_schedule(&operation_id).into_iter();
    loop {
        let command = Command::ApplyInput {
            operation_id,
            terminal_id: pane.clone(),
            events: events.clone(),
            quiet_ms,
        };
        // Id 1 may have been a preceding GET_STATE on this connection; a
        // retry follows a completed round trip, so id 2 is free again.
        let reply = tokio::time::timeout(SUBMIT_DEADLINE, conn.request(2, command)).await;
        let result = match reply {
            Err(_elapsed) => {
                return Some(Err(Applied::Unknown(format!(
                    "no answer to APPLY_INPUT within {}s",
                    SUBMIT_DEADLINE.as_secs()
                ))));
            }
            Ok(Err(AttachError::Disconnected)) => {
                return Some(Err(Applied::Unknown(AttachError::Disconnected.to_string())));
            }
            Ok(Err(error)) => return Some(Err(Applied::NotWritten(error))),
            Ok(Ok(reply)) => reply.into_result_ignoring_interleaved(),
        };
        let CommandResult::Error { code, message } = &result else {
            return Some(match classify(&result) {
                ApplyVerdict::Acked => Ok(()),
                _ => Err(Applied::Unknown(format!(
                    "unexpected APPLY_INPUT answer: {result:?}"
                ))),
            });
        };
        match classify(&result) {
            ApplyVerdict::Refused(Refusal::NotQuiet(_)) => return Some(Err(Applied::NotQuiet)),
            ApplyVerdict::Busy(_) => {
                if let Some(delay) = delays.next() {
                    tokio::time::sleep(delay).await;
                    continue;
                }
            }
            ApplyVerdict::Refused(Refusal::SatelliteTarget { .. })
                if *code == ErrorCode::UnsupportedSatelliteRoute =>
            {
                return None;
            }
            ApplyVerdict::Unknown(_) if *code != ErrorCode::WrongResourceKind => {
                return Some(Err(Applied::Unknown(message.clone())));
            }
            _ => {}
        }
        return Some(Err(Applied::NotWritten(AttachError::refusal(
            *code,
            message.clone(),
        ))));
    }
}

/// One `ROUTE_INPUT`. The interleave is safely ignored: this connection
/// never attaches or subscribes, and the handler pushes nothing before the
/// ack.
async fn route_input(
    conn: &mut Connection,
    request_id: u32,
    terminal_id: ResourceId,
    event: InputEvent,
) -> Result<(), AttachError> {
    match conn
        .request(request_id, Command::RouteInput { terminal_id, event })
        .await?
        .into_result_ignoring_interleaved()
    {
        CommandResult::Ok => Ok(()),
        CommandResult::Error { code, message } => Err(AttachError::refusal(code, message)),
        other => Err(AttachError::Protocol(crate::explain::explain_unexpected(
            "ROUTE_INPUT",
            &other,
        ))),
    }
}

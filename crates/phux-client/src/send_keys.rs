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
use phux_protocol::input::InputEvent;
use phux_protocol::input::paste::{PasteEvent, PasteTrust};
use phux_protocol::wire::frame::{Command, CommandResult};

use crate::attach::AttachError;
use crate::attach::connection::Connection;

mod document;
mod keys;
pub use document::{PastedDocument, SentDocument};
pub use keys::{KeySpecError, check_keys, events_for};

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

/// How long `--when-quiet` holds input when no `--timeout` is given.
pub const DEFAULT_QUIET_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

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

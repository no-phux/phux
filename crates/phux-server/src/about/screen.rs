//! What a terminal shows, as text.

use phux_core::screen::ScreenState;
use phux_protocol::wire::frame::{ErrorCode, GET_SCREEN_FORMAT_SELECTOR_MASK};
use phux_terminal_api::actor::{ScreenReply, ScreenRequest, TerminalHandle};
use tokio::sync::oneshot;

type Refused = (ErrorCode, String);

/// The last way of rendering there is ([`ScreenRequest::format`]).
const LAST_FORMAT: u8 = 2;

/// Refuse a way of rendering that there is not.
pub(crate) fn check_format(format: u8) -> Result<(), Refused> {
    if format & GET_SCREEN_FORMAT_SELECTOR_MASK <= LAST_FORMAT {
        return Ok(());
    }
    let why = format!("unknown GET_SCREEN format: {format}");
    Err((ErrorCode::InvalidCommand, why))
}

/// Ask a terminal for its screen. `ask` puts the way back into the request.
pub(crate) async fn ask(
    terminal: &TerminalHandle,
    verb: &str,
    ask: impl FnOnce(oneshot::Sender<ScreenReply>) -> ScreenRequest,
) -> Result<ScreenReply, Refused> {
    let internal = |why: String| (ErrorCode::InternalError, why);
    let (reply, answer) = oneshot::channel();
    let sent = terminal.screen.send(ask(reply)).await;
    sent.map_err(|_| internal(format!("pane actor unavailable for {verb}")))?;
    let answer = answer.await;
    answer.map_err(|_| internal(format!("pane actor dropped the {verb} reply")))
}

/// The answer as JSON, a [`ScreenState`].
pub(crate) fn json(reply: ScreenReply) -> Result<String, Refused> {
    serde_json::to_string(&projected(reply)?).map_err(|err| {
        (
            ErrorCode::InternalError,
            format!("screen serialization failed: {err}"),
        )
    })
}

/// The screen in the answer, if there is one.
pub(crate) fn projected(reply: ScreenReply) -> Result<ScreenState, Refused> {
    match reply {
        ScreenReply::TooLarge {
            required_bytes,
            budget_bytes,
        } => Err((
            ErrorCode::ResourceExhausted,
            format!(
                "rendered capture would be {required_bytes} bytes, over the \
                 {budget_bytes}-byte budget; retry with a narrower --tail/--scrollback"
            ),
        )),
        ScreenReply::NoAgentStart => Err((
            ErrorCode::Unavailable,
            "this server did not see the pane's agent start (it may have restarted since), \
             so it cannot tell the agent's output from what came before"
                .to_owned(),
        )),
        ScreenReply::Projection(screen) => Ok(*screen),
    }
}

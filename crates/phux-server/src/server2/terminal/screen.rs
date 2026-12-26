//! What a terminal shows as text: the method [`GET_SCREEN`].

use phux_core::block::Opaque;
use phux_protocol::kinds::Verb;
use phux_protocol::v2::terminal::{GET_SCREEN, SCREEN_JSON, ScreenAsked};
use phux_resource::creator::{Call, CallFailed, Effect, MethodSpec, Need, Refused, Repeat};
use phux_terminal_api::actor::{ScreenRequest, TerminalHandle};

use super::named;
use crate::about::screen::{ask, check_format, json};

pub(super) fn method() -> MethodSpec {
    MethodSpec {
        name: named(GET_SCREEN),
        effect: Effect::Read,
        need: Need::of(&[Verb::Observe]),
        drives: false,
        args_schema: None,
        result_schema: None,
        repeat: Repeat::Safe,
        timeout_ms: 10_000,
    }
}

/// Answer [`GET_SCREEN`]. The screen of a program that is gone is there for
/// as long as its block is.
pub(super) async fn answer(terminal: TerminalHandle, call: Call) -> Result<Opaque, CallFailed> {
    let refused = |why: String| CallFailed::from(Refused::new(why));
    if &*call.args.format != SCREEN_JSON {
        return Err(refused(format!("{GET_SCREEN} is asked in {SCREEN_JSON}")));
    }
    let asked = serde_json::from_slice(&call.args.bytes);
    let asked: ScreenAsked = asked.map_err(|why| refused(why.to_string()))?;
    check_format(asked.format).map_err(|(_, why)| refused(why))?;
    let screen = ask(&terminal, GET_SCREEN, |reply| ScreenRequest {
        pane: 0,
        scrollback: asked.scrollback,
        cells: asked.cells,
        format: asked.format,
        reply,
    });
    let screen = screen.await.map_err(|(_, why)| refused(why))?;
    let json = json(screen).map_err(|(_, why)| refused(why))?;
    Ok(Opaque {
        format: SCREEN_JSON.into(),
        bytes: json.into(),
    })
}

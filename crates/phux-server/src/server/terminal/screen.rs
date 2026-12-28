//! What a terminal shows as text: the method [`GET_SCREEN`].

use phux_core::block::Opaque;
use phux_core::screen::{ScreenState, TRUNCATED_ROW_WINDOW};
use phux_protocol::kinds::Verb;
use phux_protocol::v2::terminal::{GET_SCREEN, SCREEN_JSON, ScreenAsked};
use phux_resource::creator::{Call, CallFailed, Effect, MethodSpec, Need, Refused, Repeat};
use phux_terminal_api::actor::{ScreenRequest, TerminalHandle};

use super::named;
use crate::about::screen::{ask, check_format, projected};

pub(super) fn method() -> MethodSpec {
    MethodSpec {
        name: named(GET_SCREEN),
        effect: Effect::Read,
        need: Need::of(&[Verb::Observe]),
        drives: false,
        names: None,
        on_session: false,
        args_schema: None,
        result_schema: None,
        repeat: Repeat::Safe,
        timeout_ms: 10_000,
    }
}

/// Answer [`GET_SCREEN`] from a terminal.
pub(super) async fn answer(terminal: TerminalHandle, call: Call) -> Result<Opaque, CallFailed> {
    let asked = asked(&call)?;
    written(&read(&terminal, &asked).await?)
}

/// The same from the last screen of a program that is gone, as [`last`] took it.
pub(super) fn answer_from(last: &ScreenState, call: &Call) -> Result<Opaque, CallFailed> {
    let asked = asked(call)?;
    if asked.format != 0 {
        let why = "its program is gone, and what it left is only kept as text and cells";
        return Err(refused(why.to_owned()));
    }
    let mut screen = last.clone();
    if !asked.cells {
        screen.cells = None;
    }
    keep_newest(&mut screen, asked.scrollback);
    written(&screen)
}

/// Everything there is to say of a screen but how to render it.
pub(super) async fn last(terminal: &TerminalHandle) -> Option<ScreenState> {
    let all = ScreenAsked {
        scrollback: Some(0),
        cells: true,
        format: 0,
    };
    read(terminal, &all).await.ok()
}

/// Leave only as many of the lines above the screen as are asked for.
fn keep_newest(screen: &mut ScreenState, asked: Option<u32>) {
    let keep = match asked {
        None => 0,
        Some(0) => return,
        Some(lines) => usize::try_from(lines).unwrap_or(usize::MAX),
    };
    let drop = screen.scrollback.len().saturating_sub(keep);
    screen.scrollback.drain(..drop);
    if let Some(wrap) = &mut screen.soft_wrap {
        let drop = u32::try_from(drop).unwrap_or(u32::MAX);
        let kept = wrap
            .scrollback
            .iter()
            .filter_map(|row| row.checked_sub(drop));
        wrap.scrollback = kept.collect();
    }
    if asked.is_some() && drop > 0 {
        screen.truncated = true;
        screen.truncated_reason = Some(TRUNCATED_ROW_WINDOW.to_owned());
    } else if asked.is_none() {
        screen.truncated = false;
        screen.truncated_reason = None;
    }
}

fn refused(why: String) -> CallFailed {
    Refused::new(why).into()
}

fn asked(call: &Call) -> Result<ScreenAsked, CallFailed> {
    if &*call.args.format != SCREEN_JSON {
        return Err(refused(format!("{GET_SCREEN} is asked in {SCREEN_JSON}")));
    }
    let asked = serde_json::from_slice(&call.args.bytes);
    let asked: ScreenAsked = asked.map_err(|why| refused(why.to_string()))?;
    check_format(asked.format).map_err(|(_, why)| refused(why))?;
    Ok(asked)
}

async fn read(terminal: &TerminalHandle, asked: &ScreenAsked) -> Result<ScreenState, CallFailed> {
    let screen = ask(terminal, GET_SCREEN, |reply| ScreenRequest {
        pane: 0,
        scrollback: asked.scrollback,
        cells: asked.cells,
        format: asked.format,
        reply,
    });
    let screen = screen.await.and_then(projected);
    screen.map_err(|(_, why)| refused(why))
}

fn written(screen: &ScreenState) -> Result<Opaque, CallFailed> {
    let json = serde_json::to_vec(screen).map_err(|why| refused(why.to_string()))?;
    Ok(Opaque {
        format: SCREEN_JSON.into(),
        bytes: json.into(),
    })
}

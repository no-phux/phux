//! What a terminal still holds, as text: the method [`TEXT`].

use bytes::Bytes;
use phux_core::block::Opaque;
use phux_protocol::kinds::Verb;
use phux_protocol::v2::host::{JSON, TEXT, TextAsked};
use phux_resource::creator::{Call, CallFailed, Effect, MethodSpec, Need, Refused, Repeat};
use phux_terminal_api::actor::TerminalHandle;

use super::named;
use crate::runtime::search::Reads as _;

pub(super) fn method() -> MethodSpec {
    MethodSpec {
        name: named(TEXT),
        effect: Effect::Read,
        need: Need::of(&[Verb::Observe]),
        drives: false,
        args_schema: None,
        result_schema: None,
        repeat: Repeat::Safe,
        timeout_ms: 1_000,
    }
}

pub(super) async fn read(terminal: TerminalHandle, call: Call) -> Result<Opaque, CallFailed> {
    let ask = serde_json::from_slice::<TextAsked>(&call.args.bytes);
    let ask = ask.map_err(|why| Refused::new(why.to_string()))?;
    let failed = |why: String| CallFailed::Failed { why };
    let read = terminal.text(ask.up, ask.then).await.ok().flatten();
    let read = read.ok_or_else(|| failed("its text can't be read".to_owned()))?;
    let json = serde_json::to_vec(&read).map_err(|why| failed(why.to_string()))?;
    Ok(Opaque {
        format: JSON.into(),
        bytes: Bytes::from(json),
    })
}

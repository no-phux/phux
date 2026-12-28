//! The answer to a program that reads the clipboard: the method [`CLIPBOARD`].

use phux_protocol::input::paste::ClipboardData;
use phux_protocol::kinds::Verb;
use phux_protocol::v2::terminal::{CLIPBOARD, CLIPBOARD_ARGS, ClipboardArgs, MOST_CLIPBOARD};
use phux_resource::creator::{Call, CallFailed, Effect, MethodSpec, Need, Refused, Repeat};

use super::named;

pub(super) fn method() -> MethodSpec {
    MethodSpec {
        name: named(CLIPBOARD),
        effect: Effect::Write,
        need: Need::of(&[Verb::Input]),
        drives: true,
        names: None,
        on_session: false,
        args_schema: None,
        result_schema: None,
        repeat: Repeat::Once,
        timeout_ms: 10_000,
    }
}

/// The text a call answers with.
pub(super) fn read(call: &Call) -> Result<ClipboardData, CallFailed> {
    if call.args.format.as_ref() != CLIPBOARD_ARGS {
        return Err(Refused::new(format!("its arguments are {CLIPBOARD_ARGS}")).into());
    }
    let args = serde_json::from_slice(&call.args.bytes);
    let ClipboardArgs { text } = args.map_err(|why| Refused::new(why.to_string()))?;
    if text.len() > MOST_CLIPBOARD {
        return Err(Refused::new("that is more than 1 MiB").into());
    }
    Ok(ClipboardData(text))
}

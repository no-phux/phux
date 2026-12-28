//! What a terminal still holds, as text: the method [`TEXT`].

use bytes::Bytes;
use phux_core::block::Opaque;
use phux_protocol::kinds::Verb;
use phux_protocol::search::TextBlock;
use phux_protocol::v2::host::{JSON, TEXT, TextAsked};
use phux_resource::creator::{Call, CallFailed, Effect, Local, MethodSpec, Need, Refused, Repeat};
use phux_terminal_api::actor::TerminalHandle;
use serde::{Deserialize, Serialize};

use super::named;
use crate::runtime::search::Reads as _;

pub(super) fn method() -> MethodSpec {
    MethodSpec {
        name: named(TEXT),
        effect: Effect::Read,
        need: Need::of(&[Verb::Observe]),
        drives: false,
        names: None,
        on_session: false,
        args_schema: None,
        result_schema: None,
        repeat: Repeat::Safe,
        timeout_ms: 1_000,
    }
}

/// The last rows, newest first, once the program has ended. A person still sees
/// them, and the engine that had them is gone.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct Kept(Vec<TextBlock>);

impl Kept {
    /// About so many lines of history or bytes at most.
    pub(super) async fn of(terminal: &TerminalHandle, lines: u32, bytes: usize) -> Self {
        let mut all = Vec::new();
        let (mut up, mut then, mut size) = (0, 0, 0);
        while up <= lines
            && size < bytes
            && let Ok(Some(block)) = terminal.text(up, then).await
            && !block.starts.is_empty()
        {
            up = block.up.saturating_add(rows(&block));
            then = block.last;
            size += block.text.len();
            all.push(block);
        }
        Self(all)
    }

    pub(super) fn answer(&self, call: &Call) -> Result<Opaque, CallFailed> {
        said(&self.read(asked(call)?))
    }

    /// The rows that end where `ask` says, as the engine would give them.
    fn read(&self, ask: TextAsked) -> TextBlock {
        let last = self.0.first().map_or(0, |block| block.last);
        let printed = match ask.then {
            0 => 0,
            then => last.wrapping_sub(then),
        };
        let up = ask.up.saturating_add(printed);
        let mut blocks = self.0.iter();
        let block = blocks.find(|block| up < block.up.saturating_add(rows(block)));
        let mut block = block.cloned().unwrap_or_default();
        let below = usize::try_from(up.saturating_sub(block.up)).unwrap_or(usize::MAX);
        let kept = block.starts.len().saturating_sub(below);
        if let Some(end) = block.starts.get(kept) {
            block.text.truncate(*end as usize);
            block.starts.truncate(kept);
        }
        TextBlock { up, last, ..block }
    }
}

fn rows(block: &TextBlock) -> u32 {
    u32::try_from(block.starts.len()).unwrap_or(u32::MAX)
}

pub(super) fn read(terminal: TerminalHandle, call: Call) -> Local<Result<Opaque, CallFailed>> {
    Box::pin(async move {
        let ask = asked(&call)?;
        let read = terminal.text(ask.up, ask.then).await.ok().flatten();
        said(&read.ok_or_else(|| failed("its text can't be read"))?)
    })
}

fn asked(call: &Call) -> Result<TextAsked, Refused> {
    serde_json::from_slice(&call.args.bytes).map_err(|why| Refused::new(why.to_string()))
}

fn said(block: &TextBlock) -> Result<Opaque, CallFailed> {
    let json = serde_json::to_vec(block).map_err(|why| failed(&why.to_string()))?;
    Ok(Opaque {
        format: JSON.into(),
        bytes: Bytes::from(json),
    })
}

fn failed(why: &str) -> CallFailed {
    CallFailed::Failed {
        why: why.to_owned(),
    }
}

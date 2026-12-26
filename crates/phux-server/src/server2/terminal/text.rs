//! What a terminal still holds, as text: the method [`TEXT`].

use std::sync::{Arc, OnceLock};

use bytes::Bytes;
use phux_core::block::Opaque;
use phux_protocol::kinds::Verb;
use phux_protocol::search::TextBlock;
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

/// The rows of the last picture, newest first, once its program has ended. A
/// person still sees them, and the engine that had them is gone.
#[derive(Debug, Default)]
pub(super) struct Kept(Vec<TextBlock>);

impl Kept {
    /// All that a picture with this many lines of history shows.
    pub(super) async fn of(terminal: &TerminalHandle, lines: u32) -> Self {
        let mut all = Vec::new();
        let (mut up, mut then) = (0, 0);
        while up <= lines
            && let Ok(Some(block)) = terminal.text(up, then).await
            && !block.starts.is_empty()
        {
            up = block.up.saturating_add(rows(&block));
            then = block.last;
            all.push(block);
        }
        Self(all)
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

pub(super) async fn read(
    terminal: TerminalHandle,
    kept: Arc<OnceLock<Kept>>,
    call: Call,
) -> Result<Opaque, CallFailed> {
    let ask = serde_json::from_slice::<TextAsked>(&call.args.bytes);
    let ask = ask.map_err(|why| Refused::new(why.to_string()))?;
    let failed = |why: String| CallFailed::Failed { why };
    let read = terminal.text(ask.up, ask.then).await.ok().flatten();
    let read = read.or_else(|| Some(kept.get()?.read(ask)));
    let read = read.ok_or_else(|| failed("its text can't be read".to_owned()))?;
    let json = serde_json::to_vec(&read).map_err(|why| failed(why.to_string()))?;
    Ok(Opaque {
        format: JSON.into(),
        bytes: Bytes::from(json),
    })
}

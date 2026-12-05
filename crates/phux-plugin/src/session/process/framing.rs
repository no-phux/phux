use crate::wire::{
    Effect, EffectReply, EffectRequest, EffectResult, EffectValue, MAX_FRAME_BYTES, MAX_ITEMS,
    MAX_OUTPUT_BYTES,
};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};

/// Partial frames live here, not in a cancellable future. Adapter replies cannot
/// discard bytes read while checking for illegal child pipelining.
pub(super) struct FrameReader<R> {
    reader: R,
    partial: Vec<u8>,
    total: usize,
}

impl<R: AsyncBufRead + Unpin> FrameReader<R> {
    pub(super) const fn new(reader: R) -> Self {
        Self {
            reader,
            partial: Vec::new(),
            total: 0,
        }
    }

    pub(super) const fn has_partial(&self) -> bool {
        !self.partial.is_empty()
    }

    pub(super) async fn next(&mut self) -> Result<Option<Vec<u8>>, String> {
        loop {
            let available = self
                .reader
                .fill_buf()
                .await
                .map_err(|error| error.to_string())?;
            if available.is_empty() {
                if self.partial.is_empty() {
                    return Ok(None);
                }
                return Err("unterminated JSON line".into());
            }
            let newline = available.iter().position(|byte| *byte == b'\n');
            let count = newline.map_or(available.len(), |index| index + 1);
            self.total += count;
            if self.total > MAX_OUTPUT_BYTES || self.partial.len() + count > MAX_FRAME_BYTES + 1 {
                return Err("stdio-v1 output/frame limit exceeded".into());
            }
            self.partial.extend_from_slice(&available[..count]);
            self.reader.consume(count);
            if newline.is_some() {
                self.partial.pop();
                if self.partial.is_empty() {
                    return Err("empty JSON line".into());
                }
                return Ok(Some(std::mem::take(&mut self.partial)));
            }
        }
    }
}

pub(super) async fn write_message(
    writer: &mut (impl AsyncWrite + Unpin),
    message: &crate::wire::HostMessage,
) -> Result<(), String> {
    let mut frame = serde_json::to_vec(message).map_err(|error| error.to_string())?;
    if frame.len() > MAX_FRAME_BYTES {
        return Err("host reply exceeds frame limit".into());
    }
    frame.push(b'\n');
    writer
        .write_all(&frame)
        .await
        .map_err(|error| error.to_string())?;
    writer.flush().await.map_err(|error| error.to_string())
}

pub(super) fn validate_reply(request: &EffectRequest, reply: &EffectReply) -> Result<(), String> {
    if reply.id != request.id {
        return Err("adapter reply correlation ID mismatch".into());
    }
    let EffectResult::Success { value } = &reply.result else {
        return Ok(());
    };
    let valid = match (&request.effect, value) {
        (Effect::Pick { items, .. }, EffectValue::Pick { id }) => {
            items.iter().any(|item| item.id == *id)
        }
        (Effect::ReadPanes, EffectValue::Panes { panes, .. }) => panes.len() <= MAX_ITEMS,
        (Effect::OpenPane { .. }, EffectValue::Opened { handle }) => !handle.is_empty(),
        (Effect::Input { .. }, EffectValue::Input { .. })
        | (Effect::FocusPane { .. }, EffectValue::Focused)
        | (Effect::ResizePane { .. }, EffectValue::Resized)
        | (Effect::ClosePane { .. }, EffectValue::Closed)
        | (Effect::Paste { .. }, EffectValue::Pasted)
        | (Effect::Notify { .. }, EffectValue::Notified) => true,
        _ => false,
    };
    if !valid {
        return Err("adapter success value does not match pending effect".into());
    }
    Ok(())
}

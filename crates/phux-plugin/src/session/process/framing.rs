use crate::wire::{
    Effect, EffectReply, EffectRequest, EffectResult, EffectValue, MAX_FRAME_BYTES, MAX_ITEMS,
    MAX_OUTPUT_BYTES,
};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};

pub(super) async fn read_frame(
    reader: &mut (impl AsyncBufRead + Unpin),
    total: &mut usize,
) -> Result<Option<Vec<u8>>, String> {
    let mut frame = Vec::new();
    loop {
        let available = reader.fill_buf().await.map_err(|error| error.to_string())?;
        if available.is_empty() {
            if frame.is_empty() {
                return Ok(None);
            }
            return Err("unterminated JSON line".into());
        }
        let newline = available.iter().position(|byte| *byte == b'\n');
        let count = newline.map_or(available.len(), |index| index + 1);
        *total += count;
        if *total > MAX_OUTPUT_BYTES || frame.len() + count > MAX_FRAME_BYTES + 1 {
            return Err("stdio-v1 output/frame limit exceeded".into());
        }
        frame.extend_from_slice(&available[..count]);
        reader.consume(count);
        if newline.is_some() {
            frame.pop();
            if frame.is_empty() {
                return Err("empty JSON line".into());
            }
            return Ok(Some(frame));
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
        (Effect::Input { .. }, EffectValue::Input { .. }) => true,
        (Effect::ReadPanes, EffectValue::Panes { panes, .. }) => panes.len() <= MAX_ITEMS,
        (Effect::FocusPane { .. }, EffectValue::Focused) => true,
        (Effect::ResizePane { .. }, EffectValue::Resized) => true,
        (Effect::OpenPane { .. }, EffectValue::Opened { handle }) => !handle.is_empty(),
        (Effect::ClosePane { .. }, EffectValue::Closed) => true,
        (Effect::Paste { .. }, EffectValue::Pasted) => true,
        (Effect::Notify { .. }, EffectValue::Notified) => true,
        _ => false,
    };
    if !valid {
        return Err("adapter success value does not match pending effect".into());
    }
    Ok(())
}

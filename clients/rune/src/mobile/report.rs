//! Qualification evidence the probe reads off a running phone app.

use serde_json::{Value, json};

use super::{State, composer_report};

/// Qualification log: the probe observed `input_ready` and is about to type.
pub fn trace_input_ready(rt: &rune::Runtime<State>) {
    if let Some(client) = rt.state.connection.client.as_ref() {
        client.trace_input_ready();
    }
}

/// Local qualification evidence; no credentials, endpoint or clipboard
/// contents. A real grid, not a placeholder title, must contain the marker.
pub fn report(rt: &rune::Runtime<State>, frames: u64, marker: &str) -> Value {
    let state = &rt.state;
    // A drawn frame can precede the shown terminal's attach (PHUX-834); only
    // the client's own gate says typed input would reach it.
    let input_ready = (state.connection.client.as_ref())
        .zip(state.connection.shown.as_ref())
        .is_some_and(|(c, s)| c.input_ready(&s.resource));
    let grid = state
        .connection
        .client
        .as_ref()
        .zip(state.connection.shown.as_ref())
        .and_then(|(c, s)| c.acquire_view(s.view?));
    let text = grid.as_ref().map_or_default(|frame| {
        let cols = usize::from(frame.cols).max(1);
        frame
            .buffer
            .cells
            .chunks(cols)
            .enumerate()
            .map(|(row, cells)| {
                (0..cells.len())
                    .map(|col| String::from_utf8_lossy(frame.buffer.cell_text(row * cols + col)))
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    });
    let composer = state
        .active_composer()
        .and_then(|owner| state.composer_draft(owner))
        .map(|draft| {
            json!({"pending": draft.sending.is_some(),
                           "draft_empty": draft.edit.text.is_empty()})
        });
    json!({"schema": 1, "frames": frames, "connected": grid.is_some(),
        "input_ready": input_ready, "input_refusals": state.input_refusals,
        "composer": composer,
        "composer_delivery": composer_report::delivery(state),
        "hardware_keyboard": state.native.as_ref().is_some_and(|native| native.hardware_keyboard),
        "keyboard_overlap": state.phone.as_ref().map_or(0.0, |phone| phone.ride.inset()),
        "accessory_present": rt.find("phone-accessory").is_some(),
        "composer_owner_present": state.composer_owner().is_some(),
        "session": state.selected_session_name(), "terminal_id": state.shown_resource().map(ToString::to_string),
        // Frames carry no soft-wrap flag, so a marker that wraps a row also counts.
        "marker_seen": !marker.is_empty() && (text.contains(marker) || text.replace('\n', "").contains(marker)),
        "error": state.connection.error})
}

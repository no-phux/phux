//! Qualification evidence the probe reads off a running phone app.

use std::sync::Arc;

use phux_client_runtime::publication::GridFrame;
use serde_json::{Value, json};

use super::{State, composer_report};

/// Qualification log: the probe observed `input_ready` and is about to type.
pub fn trace_input_ready(rt: &rune::Runtime<State>) {
    #[cfg(feature = "line2")]
    if let Some(server) = rt.state.server() {
        server.computer.trace_input_ready();
        return;
    }
    if let Some(client) = rt.state.connection.client.as_ref() {
        client.trace_input_ready();
    }
}

/// What is on the screen, of either version of the protocol.
struct OnScreen {
    protocol: u8,
    grid: Option<Arc<GridFrame>>,
    /// Whether what is typed now would reach its program. A drawn frame can
    /// precede the shown terminal's attach (PHUX-834).
    input_ready: bool,
    session: Option<String>,
    terminal: Option<String>,
    error: Option<String>,
}

fn on_screen(state: &State) -> OnScreen {
    #[cfg(feature = "line2")]
    if let Some(server) = state.server() {
        return over_server(server);
    }
    let connection = &state.connection;
    let shown = connection.client.as_ref().zip(connection.shown.as_ref());
    OnScreen {
        protocol: 1,
        grid: shown.and_then(|(client, shown)| client.acquire_view(shown.view?)),
        input_ready: shown.is_some_and(|(client, shown)| client.input_ready(&shown.resource)),
        session: state.selected_session_name(),
        terminal: state.shown_resource().map(ToString::to_string),
        error: connection.error.clone(),
    }
}

#[cfg(feature = "line2")]
fn over_server(server: &crate::server::Server) -> OnScreen {
    use phux_client::blocks::State as Link;
    let pane = server.pane.as_ref().filter(|_| server.is_here());
    let grid = pane.and_then(|pane| pane.frame.clone());
    OnScreen {
        protocol: 2,
        input_ready: pane.is_some_and(|pane| pane.run.is_some()),
        session: server.look(|view, _| view.session().name.clone()),
        terminal: grid.as_ref().map(|grid| grid.terminal_id.to_string()),
        grid,
        error: match server.computer.state() {
            Link::Refused(why) => Some(why),
            _ => None,
        },
    }
}

/// Local qualification evidence; no credentials, endpoint or clipboard
/// contents. A real grid, not a placeholder title, must contain the marker.
pub fn report(rt: &rune::Runtime<State>, frames: u64, marker: &str) -> Value {
    let state = &rt.state;
    let OnScreen {
        protocol,
        grid,
        input_ready,
        session,
        terminal,
        error,
    } = on_screen(state);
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
    json!({"schema": 1, "protocol": protocol, "frames": frames, "connected": grid.is_some(),
        "input_ready": input_ready, "input_refusals": state.input_refusals,
        "composer": composer,
        "composer_delivery": composer_report::delivery(state),
        "hardware_keyboard": state.native.as_ref().is_some_and(|native| native.hardware_keyboard),
        "keyboard_overlap": state.phone.ride.inset(),
        "accessory_present": rt.find("phone-accessory").is_some(),
        "composer_owner_present": state.composer_owner().is_some(),
        "session": session, "terminal_id": terminal,
        // Frames carry no soft-wrap flag, so a marker that wraps a row also counts.
        "marker_seen": !marker.is_empty() && (text.contains(marker) || text.replace('\n', "").contains(marker)),
        "error": error})
}

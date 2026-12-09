use super::super::test_support::{COLS, ROWS, remote_with};
use super::*;
use phux_protocol::wire::frame::FrameKind;
fn pane(terminal: u32) -> String {
    id::encode(&ResourceId::local(terminal))
}
#[test]
fn binding_user_submissions_distinguish_journal_raw_and_refusal() {
    use phux_protocol::wire::frame::{Command, CommandResult};
    let offline = RemoteClient::new("unused".into(), COLS, ROWS, None, None);
    assert_eq!(
        offline.apply_user_paste(pane(1), "nothing".into()),
        WireInputSubmission::NotQueued
    );
    assert_eq!(
        offline.send_paste_trusted(pane(1), "nothing".into()),
        WireInputSubmission::NotQueued
    );
    let remote = remote_with(&[(1, b"before".to_vec())]);
    let client = remote.runtime_client().expect("connected");
    let WireInputSubmission::AwaitingReceipt { delivery_id } =
        remote.apply_user_paste(pane(1), "original".into())
    else {
        panic!("small user paste must await its original receipt");
    };
    let request = client
        .take_outbound()
        .iter()
        .find_map(|bytes| match phux_wire_fixtures::decode_one(bytes) {
            FrameKind::Command {
                request_id,
                command: Command::ApplyInput { .. },
            } => Some(request_id),
            _ => None,
        })
        .expect("acknowledged attempt");
    assert!(matches!(
        remote.apply_user_paste(pane(1), "x".repeat(70 * 1024)),
        WireInputSubmission::Refused { .. }
    ));
    assert!(
        client.take_outbound().is_empty(),
        "large raw fallback must not overtake"
    );
    client
        .feed(FrameKind::CommandResult {
            request_id: request,
            result: CommandResult::Ok,
        })
        .expect("delivery receipt");
    assert!(client.take_events().iter().any(|event| matches!(event,
        Event::InputDelivery {
            delivery_id: actual,
            outcome: phux_client_runtime::control::DeliveryOutcome::Delivered,
            ..
        } if *actual == delivery_id
    )));
    assert_eq!(
        remote.apply_user_paste(pane(1), "x".repeat(70 * 1024)),
        WireInputSubmission::QueuedRaw,
    );
    let pastes = client
        .take_outbound()
        .iter()
        .filter(|bytes| {
            matches!(
                phux_wire_fixtures::decode_one(bytes),
                FrameKind::InputPaste { .. }
            )
        })
        .count();
    assert_eq!(pastes, 1, "one atomic raw frame, no delivery claim");
}

/// A tap names a cell; the wire carries the pixel at its middle in the
/// server's default cell size, so the server lands back on that cell.
#[test]
fn a_tap_on_a_cell_reaches_the_server_as_that_cells_pixels() {
    let remote = remote_with(&[(1, Vec::new())]);
    let client = remote.runtime_client().expect("connected");
    let _ = client.take_outbound();
    let _ = remote.send_mouse(
        pane(1),
        MouseAction::Press,
        MouseButton::Left,
        KeyMods::default(),
        26,
        12,
    );
    let sent = client
        .take_outbound()
        .iter()
        .find_map(|bytes| match phux_wire_fixtures::decode_one(bytes) {
            FrameKind::InputMouse { event, .. } => Some((event.x, event.y)),
            _ => None,
        })
        .expect("a mouse frame");
    assert_eq!(sent, (26.5 * 8.0, 12.5 * 16.0));
    assert_eq!(
        ((sent.0 / 8.0).floor(), (sent.1 / 16.0).floor()),
        (26.0, 12.0)
    );
}

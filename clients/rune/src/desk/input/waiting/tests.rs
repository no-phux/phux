use phux_protocol::caps::BootstrapStreamProfile;
use phux_protocol::ids::{BootstrapId, ResourceId, StreamId};
use phux_protocol::wire::frame::{FrameKind, TombstoneReason};

use crate::desk::Desk;
use crate::desk::input::INPUT_PAUSED;
use crate::keys::Typed;
use crate::test_support::{input_fixture, sent};
use phux_client_runtime::Client;

/// Retire the shown terminal's generation as a resize does; returns its
/// stream, next bootstrap and size, for the replacement.
fn resize(client: &Client, terminal: &ResourceId) -> ([u64; 2], [u16; 2]) {
    let published = client.acquire(terminal).expect("a published frame");
    client
        .feed(FrameKind::BootstrapTombstone {
            terminal_id: terminal.clone(),
            stream_id: StreamId::new(published.stream_id).unwrap(),
            bootstrap_id: BootstrapId::new(published.bootstrap_id).unwrap(),
            reason: TombstoneReason::Resize,
            last_valid_seq: published.last_seq,
        })
        .expect("TOMBSTONE");
    (
        [published.stream_id, published.bootstrap_id + 1],
        [published.cols, published.rows],
    )
}

fn replace(client: &Client, terminal: &ResourceId, ids: [u64; 2], size: [u16; 2]) {
    let frames = crate::wire_fixture::bootstrap_frames(
        terminal,
        ids,
        BootstrapStreamProfile::SynthesizedVtRaw,
        size,
        b"",
    );
    for frame in frames {
        client.feed(frame).expect("the replacement");
    }
}

/// The text each sent key carries, in order.
fn typed(client: &Client) -> String {
    sent(client)
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::InputKey { event, .. } => event.text,
            _ => None,
        })
        .collect()
}

fn type_text(desk: &mut Desk, text: &str) {
    desk.send_typed(&Typed::Text(text.to_owned()));
}

fn poll(rt: &mut rune::Runtime<Desk>, clock: f64) {
    rt.update(|desk, tx| {
        desk.poll(clock, tx);
    });
}

fn paused(desk: &Desk) -> bool {
    desk.notice.as_ref().is_some_and(|n| n.text == INPUT_PAUSED)
}

#[test]
fn keys_typed_while_a_resize_swaps_the_terminal_wait_and_go_in_order() {
    let (client, mut rt) = input_fixture();
    rt.frame(0.0);
    let terminal = rt.state.shown_resource().cloned().unwrap();
    let _ = client.take_outbound();
    let (ids, size) = resize(&client, &terminal);
    assert!(!client.input_ready(&terminal));
    rt.update(|desk, _| {
        type_text(desk, "printf ok");
        type_text(desk, "; echo hi");
    });
    assert_eq!(typed(&client), "", "nothing goes to a retired generation");
    assert_eq!(rt.state.input_refusals, 0, "waiting is not refusing");
    assert!(!paused(&rt.state));

    poll(&mut rt, 0.5);
    assert_eq!(typed(&client), "", "still waiting for the replacement");
    replace(&client, &terminal, ids, size);
    poll(&mut rt, 0.6);
    assert_eq!(typed(&client), "printf ok; echo hi", "sent once, in order");
    // A key typed after the wait drained goes straight through.
    rt.update(|desk, _| type_text(desk, "x"));
    assert_eq!(typed(&client), "x");
    assert_eq!(rt.state.input_refusals, 0);
    assert!(!paused(&rt.state));
}

#[test]
fn a_replacement_that_never_comes_refuses_the_waiting_keys_out_loud() {
    let (client, mut rt) = input_fixture();
    rt.frame(0.0);
    let terminal = rt.state.shown_resource().cloned().unwrap();
    let _ = client.take_outbound();
    let _ = resize(&client, &terminal);
    rt.update(|desk, _| {
        desk.clock = 1.0;
        type_text(desk, "lost");
    });
    poll(&mut rt, 2.0);
    assert_eq!(rt.state.input_refusals, 0, "within the wait");
    poll(&mut rt, 4.5);
    assert_eq!(rt.state.input_refusals, 1);
    assert!(paused(&rt.state));
    assert_eq!(typed(&client), "", "refused keys never go out late");
}

#[test]
fn a_paste_during_a_resize_replacement_is_taken_not_called_offline() {
    let (client, mut rt) = input_fixture();
    rt.frame(0.0);
    let terminal = rt.state.shown_resource().cloned().unwrap();
    let _ = client.take_outbound();
    let _ = resize(&client, &terminal);
    assert!(client.input_waits(&terminal));
    let mut pasted = Err("not run");
    rt.update(|desk, _| pasted = desk.deliver_paste(&terminal, "pasted"));
    assert_eq!(pasted, Ok(()));
}

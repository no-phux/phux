use phux_protocol::caps::BootstrapStreamProfile;
use phux_protocol::ids::{BootstrapId, ResourceId, StreamId};
use phux_protocol::wire::frame::{FrameKind, TombstoneReason};

use super::REPLAY_BYTES;
use crate::desk::Desk;
use crate::desk::input::INPUT_PAUSED;
use crate::keys::Typed;
use crate::test_support::{input_fixture, sent};
use phux_client_runtime::Client;

/// Retire the shown terminal's generation as a resize does; returns its
/// stream, next bootstrap and size, for the replacement.
pub(in crate::desk) fn resize(client: &Client, terminal: &ResourceId) -> ([u64; 2], [u16; 2]) {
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

pub(in crate::desk) fn replace(
    client: &Client,
    terminal: &ResourceId,
    ids: [u64; 2],
    size: [u16; 2],
) {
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

fn focus_round_trip(key: Option<&str>) {
    let replica = crate::test_support::terminal::Replica::new(120, 40, 2);
    let client = &replica.client;
    let mut desk = replica.window();
    replica.show(&mut desk);
    let a = &replica.terminal;
    let b = ResourceId::local(2);
    desk.connection
        .others
        .insert(b.clone(), Some(replica.views[1]));
    let _ = client.take_outbound();
    let (ids, size) = resize(client, a);
    type_text(&mut desk, "a");
    assert!(desk.connection.opening.waiting.is_some());
    desk.focus_pane(&b);
    assert_eq!(desk.shown_resource(), Some(&b));
    if let Some(key) = key {
        type_text(&mut desk, key);
    }
    desk.focus_pane(a);
    assert_eq!(desk.shown_resource(), Some(a));
    replace(client, a, ids, size);
    let mut rt = crate::test_support::app(desk, crate::test_support::SIZE, 1.0);
    poll(&mut rt, 0.5);
    poll(&mut rt, 0.6);
    assert!(rt.state.connection.opening.waiting.is_none());
    let keys: Vec<_> = sent(client)
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::InputKey { terminal_id, event } => Some((terminal_id, event.text)),
            _ => None,
        })
        .collect();
    let expected = key.map(|text| (b, Some(text.to_owned())));
    assert_eq!(keys.as_slice(), expected.as_slice());
    assert_eq!(rt.state.input_refusals, 1);
}

#[test]
fn a_new_servers_first_key_does_not_join_the_old_servers_queue() {
    let replica = crate::test_support::terminal::Replica::durable(80, 24, 1);
    let client = &replica.client;
    let mut desk = replica.window();
    replica.show(&mut desk);
    let _ = resize(client, &replica.terminal);
    type_text(&mut desk, "a");
    assert!(desk.connection.opening.waiting.is_some());

    replica.replace_server(2);
    let mut rt = crate::test_support::app(desk, crate::test_support::SIZE, 1.0);
    rt.update(|desk, tx| {
        desk.observe(client, client.take_activity(), tx);
        desk.show(&replica.terminal, "budget");
        assert!(client.input_ready(&replica.terminal));
        assert!(desk.connection.opening.waiting.is_some());
        type_text(desk, "b");
    });
    assert_eq!(typed(client), "b");
    poll(&mut rt, 0.5);
    assert!(typed(client).is_empty());
    assert_eq!(rt.state.input_refusals, 1);
    assert!(rt.state.connection.opening.waiting.is_none());
}

#[test]
fn same_frame_departure_retires_the_old_key_even_without_new_typing() {
    focus_round_trip(None);
}

#[test]
fn same_frame_departure_keeps_the_second_panes_key_on_that_pane() {
    focus_round_trip(Some("b"));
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
fn resize_keeps_paste_between_the_keys_on_the_wire() {
    use phux_protocol::input::InputEvent;
    use phux_protocol::input::paste::PasteTrust;
    use phux_protocol::wire::frame::Command;

    let (client, mut rt) = input_fixture();
    rt.frame(0.0);
    let terminal = rt.state.shown_resource().cloned().unwrap();
    let _ = client.take_outbound();
    let (ids, size) = resize(&client, &terminal);
    rt.update(|desk, _| {
        type_text(desk, "A");
        desk.paste(&terminal, "B");
        type_text(desk, "C");
    });
    let mut frames = sent(&client);
    replace(&client, &terminal, ids, size);
    poll(&mut rt, 0.5);
    poll(&mut rt, 0.6);
    frames.extend(sent(&client));
    let mut order = Vec::new();
    for frame in frames {
        match frame {
            FrameKind::InputKey { terminal_id, event } => {
                assert_eq!(terminal_id, terminal);
                order.push(format!("key {}", event.text.unwrap()));
            }
            FrameKind::Command {
                command:
                    Command::ApplyInput {
                        terminal_id,
                        events,
                        ..
                    },
                ..
            } => {
                assert_eq!(terminal_id, terminal);
                let [InputEvent::Paste(paste)] = events.as_slice() else {
                    panic!("expected one paste");
                };
                assert_eq!(paste.trust, PasteTrust::Trusted);
                order.push(format!(
                    "paste {}",
                    std::str::from_utf8(&paste.data).unwrap()
                ));
            }
            FrameKind::InputPaste { .. } => panic!("expected acknowledged paste"),
            _ => {}
        }
    }
    assert_eq!(order, ["key A", "paste B", "key C"]);
    assert_eq!(rt.state.connection.pastes.len(), 1);
}

#[test]
fn a_covered_same_session_switch_refuses_the_whole_waiting_batch() {
    let replica = crate::test_support::terminal::Replica::pending(120, 40, 2);
    let client = &replica.client;
    let mut desk = replica.window().with_phone(true);
    replica.show(&mut desk);
    let terminal = &replica.terminal;
    let (ids, size) = resize(client, terminal);
    let _ = client.take_outbound();
    type_text(&mut desk, "A");
    desk.paste(terminal, "B");
    type_text(&mut desk, "C");
    desk.connection.wanted = Some((ResourceId::local(2), std::time::Instant::now()));
    desk.phone.as_mut().unwrap().swipe.switch.covered = Some(crate::desk::phone::swipe::Covered {
        name: desk.session_of_terminal(terminal).unwrap(),
        since: desk.clock,
        cue: false,
    });
    assert!(desk.pending_switch().is_some());
    assert!(desk.switch_covers());
    assert!(!desk.switching_session());
    assert!(desk.refuse_paste_while_switching());
    assert!(desk.connection.opening.waiting.is_some());
    replace(client, terminal, ids, size);
    let mut rt = crate::test_support::app(desk, crate::test_support::SIZE, 1.0);
    rt.update(|desk, tx| assert!(desk.tend_waiting(tx)));
    crate::test_support::assert_no_typing(client);
    assert!(rt.state.connection.opening.waiting.is_none());
    assert!(rt.state.connection.pastes.is_empty());
    assert_eq!(rt.state.input_refusals, 1);
}

#[test]
fn a_paste_behind_typing_still_needs_confirmation_for_line_breaks() {
    let (client, mut rt) = input_fixture();
    rt.frame(0.0);
    let terminal = rt.state.shown_resource().cloned().unwrap();
    let _ = client.take_outbound();
    let (ids, size) = resize(&client, &terminal);
    rt.update(|desk, _| {
        type_text(desk, "A");
        desk.paste(&terminal, "B\n");
        assert!(matches!(
            desk.pending,
            Some(crate::desk::Pending::Paste(..))
        ));
    });
    replace(&client, &terminal, ids, size);
    poll(&mut rt, 0.5);
    assert_eq!(typed(&client), "A");
    assert!(rt.state.connection.pastes.is_empty());
}

#[test]
fn a_waiting_paste_cannot_follow_the_view_into_a_new_epoch() {
    let (client, mut rt) = input_fixture();
    rt.frame(0.0);
    let terminal = rt.state.shown_resource().cloned().unwrap();
    let _ = client.take_outbound();
    let (ids, size) = resize(&client, &terminal);
    rt.update(|desk, _| {
        type_text(desk, "A");
        desk.paste(&terminal, "B");
        desk.connection.view_epoch += 1;
    });
    replace(&client, &terminal, ids, size);
    rt.update(|desk, tx| assert!(desk.tend_waiting(tx)));
    assert!(rt.state.connection.pastes.is_empty());
    assert_eq!(typed(&client), "A");
    assert!(crate::test_support::notice(&rt.state).contains("nothing was pasted"));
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

#[test]
fn an_empty_commit_clears_preedit_without_starting_a_wait() {
    let (client, mut rt) = input_fixture();
    rt.frame(0.0);
    let terminal = rt.state.shown_resource().cloned().unwrap();
    let _ = resize(&client, &terminal);
    rt.update(|desk, _| {
        desk.connection.preedit = Some("a".into());
        assert!(desk.ime(&rune::Ime::Commit(String::new())));
        assert!(desk.connection.preedit.is_none());
        assert!(desk.connection.opening.waiting.is_none());
        type_text(desk, "");
        assert!(desk.connection.opening.waiting.is_none());
        assert_eq!(desk.input_refusals, 0);
    });
}

fn check_buffered_commit(first: String, extra: &str, accepted: bool) {
    let (client, mut rt) = input_fixture();
    rt.frame(0.0);
    let terminal = rt.state.shown_resource().cloned().unwrap();
    let _ = client.take_outbound();
    let (ids, size) = resize(&client, &terminal);
    assert!(client.input_waits(&terminal));
    rt.update(|desk, _| {
        assert!(desk.ime(&rune::Ime::Commit(first.clone())));
        if !extra.is_empty() {
            assert!(desk.connection.opening.waiting.is_some());
            assert!(desk.ime(&rune::Ime::Commit(extra.to_owned())));
        }
    });
    assert!(typed(&client).is_empty());
    assert_eq!(rt.state.connection.opening.waiting.is_some(), accepted);
    assert_eq!(rt.state.input_refusals, u64::from(!accepted));
    assert_eq!(paused(&rt.state), !accepted);
    replace(&client, &terminal, ids, size);
    if accepted {
        let mut frames = 0;
        let mut delivered = String::new();
        while rt.state.connection.opening.waiting.is_some() {
            rt.update(|desk, tx| {
                desk.clock = 0.5;
                assert!(desk.tend_waiting(tx));
            });
            let chunk = typed(&client);
            assert!(chunk.len() <= REPLAY_BYTES, "bounded replay per frame");
            delivered.push_str(&chunk);
            frames += 1;
            assert!(frames <= 64, "the queue drains in bounded frames");
        }
        assert!(frames > 1, "a full buffer takes more than one frame");
        assert_eq!(delivered, first + extra);
    } else {
        poll(&mut rt, 0.5);
    }
    assert!(typed(&client).is_empty(), "duplicate delivery");
    assert!(rt.state.connection.opening.waiting.is_none());
    assert_eq!(rt.state.input_refusals, u64::from(!accepted));
}

#[test]
fn buffered_first_ime_4095_bytes() {
    check_buffered_commit("é".repeat(2047) + "a", "", true);
}

#[test]
fn buffered_first_ime_4096_bytes() {
    check_buffered_commit("é".repeat(2048), "", true);
}

#[test]
fn buffered_first_ime_4097_bytes() {
    check_buffered_commit("é".repeat(2048) + "a", "", false);
}

#[test]
fn buffered_split_ime_4096_bytes() {
    check_buffered_commit("é".repeat(2047), "é", true);
}

#[test]
fn buffered_split_ime_4097_bytes() {
    check_buffered_commit("é".repeat(2048), "a", false);
}

mod replay;

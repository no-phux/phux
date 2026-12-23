use phux_client_runtime::Client;
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::FrameKind;

use super::super::{REPLAY_BYTES, REPLAY_EVENTS};
use super::{paused, replace, resize, type_text, typed};
use crate::desk::Desk;
use crate::test_support::{input_fixture, sent};

fn tend(rt: &mut rune::Runtime<Desk>, clock: f64) {
    rt.update(|desk, tx| {
        desk.clock = clock;
        assert!(desk.tend_waiting(tx));
    });
}

/// Replay one frame and return the key text it put on the wire.
fn tend_typed(rt: &mut rune::Runtime<Desk>, client: &Client, clock: f64) -> String {
    tend(rt, clock);
    typed(client)
}

/// Whether the update left a wake for the frame loop to schedule.
fn wakes(rt: &mut rune::Runtime<Desk>) -> bool {
    rt.schedule_pending_wakes();
    rt.wake_deadline().is_some()
}

fn key_texts(client: &Client, terminal: &ResourceId) -> Vec<String> {
    sent(client)
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::InputKey { terminal_id, event } => {
                assert_eq!(&terminal_id, terminal);
                let text = event.text.expect("a key carries text");
                assert!(!text.is_empty(), "no empty typed event");
                Some(text)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_large_delayed_text_replays_a_bounded_chunk_per_frame_in_order() {
    let (client, mut rt) = input_fixture();
    rt.frame(0.0);
    let terminal = rt.state.shown_resource().cloned().unwrap();
    let _ = client.take_outbound();
    let (ids, size) = resize(&client, &terminal);
    let text = "é".repeat(REPLAY_BYTES);
    rt.update(|desk, _| type_text(desk, &text));
    replace(&client, &terminal, ids, size);

    let first = tend_typed(&mut rt, &client, 0.5);
    assert_eq!(first.len(), REPLAY_BYTES, "one bounded chunk per frame");
    assert_eq!(
        first,
        "é".repeat(REPLAY_BYTES / 2),
        "split on a character boundary"
    );
    assert!(rt.state.connection.opening.waiting.is_some());
    assert!(wakes(&mut rt), "the remainder wakes the next frame");

    let mut delivered = first;
    for _ in 0..16 {
        if rt.state.connection.opening.waiting.is_none() {
            break;
        }
        let chunk = tend_typed(&mut rt, &client, 0.5);
        assert!(chunk.len() <= REPLAY_BYTES, "each frame stays bounded");
        delivered.push_str(&chunk);
    }
    assert_eq!(delivered, text, "sent once, in order");
    assert!(rt.state.connection.opening.waiting.is_none());
    assert_eq!(typed(&client), "", "duplicate delivery");
    assert_eq!(rt.state.input_refusals, 0);
}

#[test]
fn a_multibyte_character_wider_than_the_remaining_budget_defers_whole() {
    let (client, mut rt) = input_fixture();
    rt.frame(0.0);
    let terminal = rt.state.shown_resource().cloned().unwrap();
    let _ = client.take_outbound();
    let (ids, size) = resize(&client, &terminal);
    let lead = "A".repeat(REPLAY_BYTES - 2);
    let rest = "😀z";
    rt.update(|desk, _| {
        type_text(desk, &lead);
        type_text(desk, rest);
    });
    replace(&client, &terminal, ids, size);

    rt.update(|desk, tx| {
        desk.clock = 0.5;
        assert!(desk.tend_waiting(tx));
    });
    let first = key_texts(&client, &terminal).concat();
    assert_eq!(first, lead, "the emoji goes whole next frame");
    assert!(rt.state.connection.opening.waiting.is_some());
    assert!(
        wakes(&mut rt),
        "the deferred character wakes the next frame"
    );

    rt.update(|desk, tx| {
        desk.clock = 0.6;
        assert!(desk.tend_waiting(tx));
    });
    let second = key_texts(&client, &terminal).concat();
    assert_eq!(second, rest);
    assert!(rt.state.connection.opening.waiting.is_none());
    assert!(
        key_texts(&client, &terminal).is_empty(),
        "duplicate delivery"
    );
    assert_eq!(rt.state.input_refusals, 0);
}

#[test]
fn many_queued_keys_replay_a_bounded_prefix_each_frame_in_order() {
    let (client, mut rt) = input_fixture();
    rt.frame(0.0);
    let terminal = rt.state.shown_resource().cloned().unwrap();
    let _ = client.take_outbound();
    let (ids, size) = resize(&client, &terminal);
    let extra = 17;
    rt.update(|desk, _| {
        // No per-key local echo wait stands in for this computer's server.
        desk.machines.current = Some("mini".to_owned());
        desk.predictive_echo = Some(false);
        for _ in 0..REPLAY_EVENTS + extra {
            type_text(desk, "k");
        }
    });
    replace(&client, &terminal, ids, size);

    let first = tend_typed(&mut rt, &client, 0.5);
    assert_eq!(first, "k".repeat(REPLAY_EVENTS));
    assert!(rt.state.connection.opening.waiting.is_some());
    assert!(wakes(&mut rt), "the remainder wakes the next frame");

    let rest = tend_typed(&mut rt, &client, 0.6);
    assert_eq!(rest, "k".repeat(extra));
    assert!(rt.state.connection.opening.waiting.is_none());
    assert_eq!(typed(&client), "", "sent once, in order");
    assert_eq!(rt.state.input_refusals, 0);
}

#[test]
fn a_large_queue_keeps_a_paste_between_keys_across_frames() {
    use phux_protocol::input::InputEvent;
    use phux_protocol::input::paste::PasteTrust;
    use phux_protocol::wire::frame::Command;

    let (client, mut rt) = input_fixture();
    rt.frame(0.0);
    let terminal = rt.state.shown_resource().cloned().unwrap();
    let _ = client.take_outbound();
    let (ids, size) = resize(&client, &terminal);
    let lead = "A".repeat(REPLAY_BYTES);
    rt.update(|desk, _| {
        type_text(desk, &lead);
        desk.paste(&terminal, "B");
        type_text(desk, "C");
        type_text(desk, "D");
    });
    replace(&client, &terminal, ids, size);

    tend(&mut rt, 0.5);
    let first = key_texts(&client, &terminal).concat();
    assert_eq!(first, lead);
    assert!(rt.state.connection.opening.waiting.is_some());
    assert!(
        rt.state.connection.pastes.is_empty(),
        "paste waits its turn"
    );
    assert!(wakes(&mut rt), "the remainder wakes the next frame");

    tend(&mut rt, 0.6);
    let mut order = Vec::new();
    for frame in sent(&client) {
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
    assert_eq!(order, ["paste B", "key C", "key D"]);
    assert_eq!(rt.state.connection.pastes.len(), 1);
    assert!(rt.state.connection.opening.waiting.is_none());
}

#[test]
fn a_waiting_paste_in_a_later_chunk_still_needs_its_epoch() {
    let (client, mut rt) = input_fixture();
    rt.frame(0.0);
    let terminal = rt.state.shown_resource().cloned().unwrap();
    let _ = client.take_outbound();
    let (ids, size) = resize(&client, &terminal);
    let lead = "A".repeat(REPLAY_BYTES);
    rt.update(|desk, _| {
        type_text(desk, &lead);
        desk.paste(&terminal, "B");
        type_text(desk, "C");
    });
    replace(&client, &terminal, ids, size);

    assert_eq!(tend_typed(&mut rt, &client, 0.5), lead);
    assert!(rt.state.connection.opening.waiting.is_some());
    rt.update(|desk, tx| {
        desk.clock = 0.6;
        desk.connection.view_epoch += 1;
        assert!(desk.tend_waiting(tx));
    });
    assert_eq!(typed(&client), "C", "typing after the paste still goes");
    assert!(rt.state.connection.pastes.is_empty());
    assert!(crate::test_support::notice(&rt.state).contains("nothing was pasted"));
    assert!(rt.state.connection.opening.waiting.is_none());
}

#[test]
fn moving_the_keyboard_before_the_next_chunk_refuses_the_remainder() {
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
    let lead = "A".repeat(REPLAY_BYTES);
    type_text(&mut desk, &lead);
    type_text(&mut desk, "tail");
    replace(client, a, ids, size);
    let mut rt = crate::test_support::app(desk, crate::test_support::SIZE, 1.0);

    rt.update(|desk, tx| {
        desk.clock = 0.5;
        assert!(desk.tend_waiting(tx));
    });
    assert_eq!(typed(client), lead);
    assert!(rt.state.connection.opening.waiting.is_some());
    rt.update(|desk, _| {
        desk.connection.shown.as_mut().unwrap().resource = b.clone();
        desk.connection.shown.as_mut().unwrap().view = None;
    });
    rt.update(|desk, tx| {
        desk.clock = 0.6;
        assert!(desk.tend_waiting(tx));
    });
    assert!(
        typed(client).is_empty(),
        "the tail never reaches another pane"
    );
    assert!(rt.state.connection.opening.waiting.is_none());
    assert_eq!(rt.state.input_refusals, 1);
    assert!(paused(&rt.state));
}

#[test]
fn a_partially_replayed_queue_still_expires_from_its_first_key() {
    let (client, mut rt) = input_fixture();
    rt.frame(0.0);
    let terminal = rt.state.shown_resource().cloned().unwrap();
    let _ = client.take_outbound();
    let (ids, size) = resize(&client, &terminal);
    let lead = "A".repeat(REPLAY_BYTES);
    rt.update(|desk, _| {
        desk.clock = 1.0;
        type_text(desk, &lead);
        type_text(desk, "late");
    });
    replace(&client, &terminal, ids, size);

    assert_eq!(tend_typed(&mut rt, &client, 1.5), lead);
    assert!(rt.state.connection.opening.waiting.is_some());
    assert!(wakes(&mut rt), "the remainder wakes the next frame");
    rt.update(|desk, tx| {
        desk.clock = 4.1;
        assert!(desk.tend_waiting(tx));
    });
    assert!(typed(&client).is_empty(), "late input is refused, not sent");
    assert!(rt.state.connection.opening.waiting.is_none());
    assert_eq!(rt.state.input_refusals, 1);
    assert!(paused(&rt.state));
}

use phux_protocol::forward::{
    ForwardDirection, ForwardListener, ForwardSpec, MAX_FORWARD_CLIENT_NAME_BYTES,
    MAX_FORWARD_LISTENERS_PER_CONNECTION,
};
use phux_protocol::wire::frame::{AgentEvent, CommandResult, CommandValue, ErrorCode, FrameKind};
use tokio::sync::mpsc;

use super::{announce, list, shorten, stop, withdraw};
use crate::runtime::commands::CommandContext;
use crate::state::{ClientId, Outbound, SharedState};

fn client(state: &SharedState, id: u64, name: &str) -> (CommandContext, mpsc::Receiver<Outbound>) {
    let (out_tx, out_rx) = mpsc::channel(8);
    state.with_mut(|s| s.set_client_name(ClientId(id), name.to_owned()));
    (
        CommandContext::for_test(state, ClientId(id), &out_tx),
        out_rx,
    )
}

fn spec(listen_port: u16) -> ForwardSpec {
    ForwardSpec {
        listen_host: "127.0.0.1".to_owned(),
        listen_port,
        host: "localhost".to_owned(),
        port: 3000,
    }
}

fn announced(ctx: &CommandContext, listen_port: u16) -> ForwardListener {
    match announce(ctx, spec(listen_port)) {
        CommandResult::OkWith(CommandValue::ForwardListener(listener)) => *listener,
        other => panic!("announce failed: {other:?}"),
    }
}

fn listed(state: &SharedState) -> Vec<ForwardListener> {
    match list(state) {
        CommandResult::OkWith(CommandValue::ForwardListeners(listeners)) => listeners,
        other => panic!("list failed: {other:?}"),
    }
}

fn code(result: &CommandResult) -> ErrorCode {
    match result {
        CommandResult::Error { code, .. } => *code,
        other => panic!("expected an error, got {other:?}"),
    }
}

#[test]
fn an_announced_listener_is_listed_with_its_owner_for_every_connection() {
    let state = SharedState::new();
    let (laptop, _) = client(&state, 1, "phux-forward");
    let (phone, _) = client(&state, 2, "rune");
    let first = announced(&laptop, 8080);
    let second = announced(&phone, 9090);
    assert!(second.id > first.id, "ids only grow");
    assert_eq!(first.direction, ForwardDirection::Local);
    assert_eq!(
        (first.client_id, first.client_name.as_str()),
        (1, "phux-forward")
    );
    assert_eq!(first.spec, spec(8080));
    assert!(first.since_ms > 0);
    // The server sees no traffic for a listener a client runs.
    assert_eq!(first.traffic, None);
    assert_eq!(listed(&state), [first, second]);
}

#[test]
fn an_announcement_names_where_it_listens_and_what_it_reaches() {
    let state = SharedState::new();
    let (ctx, _) = client(&state, 1, "c");
    for bad in [
        ForwardSpec {
            listen_host: String::new(),
            ..spec(1)
        },
        ForwardSpec {
            host: String::new(),
            ..spec(1)
        },
        ForwardSpec { port: 0, ..spec(1) },
    ] {
        assert_eq!(code(&announce(&ctx, bad)), ErrorCode::InvalidCommand);
    }
    assert!(listed(&state).is_empty());
}

#[tokio::test]
async fn stopping_a_listener_from_another_connection_tells_its_owner() {
    tokio::task::LocalSet::new()
        .run_until(stopping_tells_the_owner())
        .await;
}

/// The notice waits for room in the owner's mailbox rather than being lost.
#[tokio::test]
async fn a_stop_notice_waits_for_room_in_a_full_mailbox() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let state = SharedState::new();
            let (out_tx, mut owner_events) = mpsc::channel(1);
            let owner = CommandContext::for_test(&state, ClientId(1), &out_tx);
            let (other, _) = client(&state, 2, "c");
            let listener = announced(&owner, 8080);
            out_tx.try_send(Outbound::Frame(FrameKind::Detach)).unwrap();
            assert_eq!(stop(&other, listener.id), CommandResult::Ok);
            assert!(matches!(
                owner_events.recv().await,
                Some(Outbound::Frame(FrameKind::Detach))
            ));
            assert!(matches!(
                owner_events.recv().await,
                Some(Outbound::Frame(FrameKind::Event {
                    event: AgentEvent::ForwardStopped { .. },
                    ..
                }))
            ));
        })
        .await;
}

/// However many listeners an owner loses while its mailbox is full, it has
/// one delivery waiting, and hears of each in order once there is room.
#[tokio::test]
async fn stop_notices_to_one_owner_queue_behind_one_delivery() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let state = SharedState::new();
            let (out_tx, mut owner_events) = mpsc::channel(1);
            let owner = CommandContext::for_test(&state, ClientId(1), &out_tx);
            let (other, _) = client(&state, 2, "c");
            let ids: Vec<u64> = (1..=3).map(|port| announced(&owner, port).id).collect();
            out_tx.try_send(Outbound::Frame(FrameKind::Detach)).unwrap();
            for id in &ids {
                assert_eq!(stop(&other, *id), CommandResult::Ok);
            }
            assert_eq!(super::owed_owners(&state), 1);
            assert!(matches!(
                owner_events.recv().await,
                Some(Outbound::Frame(FrameKind::Detach))
            ));
            for id in &ids {
                match owner_events.recv().await {
                    Some(Outbound::Frame(FrameKind::Event {
                        event: AgentEvent::ForwardStopped { listener },
                        ..
                    })) => assert_eq!(listener, *id),
                    other => panic!("expected forward_stopped, got {other:?}"),
                }
            }
            tokio::task::yield_now().await;
            assert_eq!(super::owed_owners(&state), 0, "nothing is owed any more");
        })
        .await;
}

async fn stopping_tells_the_owner() {
    let state = SharedState::new();
    let (owner, mut owner_events) = client(&state, 1, "phux-forward");
    let (other, mut other_events) = client(&state, 2, "phux-forward");
    let listener = announced(&owner, 8080);
    assert_eq!(stop(&other, listener.id), CommandResult::Ok);
    assert!(listed(&state).is_empty());
    match owner_events.recv().await {
        Some(Outbound::Frame(FrameKind::Event {
            terminal: None,
            event: AgentEvent::ForwardStopped { listener: id },
            stamp: None,
        })) => assert_eq!(id, listener.id),
        other => panic!("expected forward_stopped, got {other:?}"),
    }
    assert!(other_events.try_recv().is_err(), "only the owner is told");
    // Gone, and its id is never reused.
    assert_eq!(code(&stop(&other, listener.id)), ErrorCode::NotFound);
    assert!(announced(&owner, 8080).id > listener.id);
}

#[test]
fn a_connection_holds_a_bounded_number_of_listeners() {
    let state = SharedState::new();
    let (full, _) = client(&state, 1, "c");
    let (other, _) = client(&state, 2, "c");
    for port in 0..MAX_FORWARD_LISTENERS_PER_CONNECTION {
        announced(&full, u16::try_from(port + 1).unwrap());
    }
    assert_eq!(
        code(&announce(&full, spec(1))),
        ErrorCode::ResourceExhausted
    );
    // Another connection is not held to the first one's count.
    announced(&other, 1);
}

#[test]
fn a_connection_that_ends_takes_only_its_own_listeners_with_it() {
    let state = SharedState::new();
    let (leaving, mut leaving_events) = client(&state, 1, "c");
    let (staying, _) = client(&state, 2, "c");
    announced(&leaving, 1);
    announced(&leaving, 2);
    let kept = announced(&staying, 3);
    withdraw(&state, ClientId(1));
    assert_eq!(listed(&state), [kept]);
    // A connection that is gone is sent nothing.
    assert!(leaving_events.try_recv().is_err());
    // Its slots are free again.
    for port in 0..MAX_FORWARD_LISTENERS_PER_CONNECTION {
        announced(&leaving, u16::try_from(port + 1).unwrap());
    }
}

#[test]
fn a_long_client_name_is_shortened_on_a_character_boundary() {
    let state = SharedState::new();
    let name = format!("{}é", "x".repeat(MAX_FORWARD_CLIENT_NAME_BYTES - 1));
    let (ctx, _) = client(&state, 1, &name);
    let listener = announced(&ctx, 1);
    assert_eq!(
        listener.client_name,
        "x".repeat(MAX_FORWARD_CLIENT_NAME_BYTES - 1)
    );
    assert_eq!(shorten("abc", 2), "ab");
    assert_eq!(shorten("é", 1), "");
    assert_eq!(shorten("abc", 9), "abc");
}

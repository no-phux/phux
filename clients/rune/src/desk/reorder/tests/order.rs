//! A dropped session's order shows ahead of the server until the server
//! has it, and gives way to the server's when it never echoes.

use std::time::Duration;

use super::*;

fn shown(desk: &Desk) -> Vec<SessionKey> {
    (desk.ordered_sessions().iter())
        .filter_map(|s| s.key)
        .collect()
}

/// The server's stored order changes to `keys`.
fn echo(client: &Arc<Client>, desk: &mut Desk, keys: &[SessionKey]) {
    client
        .feed(FrameKind::MetadataChanged {
            scope: Scope::Global,
            key: SESSION_ORDER_KEY.to_owned(),
            value: Some(session_order::encode(keys)),
            actor: None,
        })
        .unwrap();
    desk.take_globals(client);
}

/// Connected, watching the order key, with session 2 dropped above 1.
fn dropped() -> (Arc<Client>, Desk) {
    let (client, mut desk) = connected();
    desk.take_globals(&client);
    desk.drag_at(Grab::Session(key(2)), Phase::Up, [50.0, 80.0], false);
    assert_eq!(shown(&desk), vec![key(2), key(1)], "ahead of the server");
    (client, desk)
}

#[test]
fn the_server_s_echo_settles_a_dropped_order() {
    let (client, mut desk) = dropped();
    assert!(desk.connection.reorder.ahead());
    echo(&client, &mut desk, &[key(2), key(1)]);
    assert!(!desk.connection.reorder.ahead(), "the server has it");
    assert_eq!(shown(&desk), vec![key(2), key(1)]);
}

#[test]
fn another_order_heard_first_keeps_the_written_one_waiting() {
    let (client, mut desk) = dropped();
    // Another client's write lands before this one's.
    echo(&client, &mut desk, &[key(1), key(2)]);
    assert!(desk.connection.reorder.ahead());
    assert_eq!(shown(&desk), vec![key(2), key(1)]);
}

#[test]
fn a_write_that_never_echoes_gives_way_to_the_server_s_order() {
    let (client, mut desk) = dropped();
    desk.connection.reorder.age(Duration::from_secs(4));
    assert!(desk.take_globals(&client), "giving up redraws");
    assert!(!desk.connection.reorder.ahead());
    assert_eq!(shown(&desk), vec![key(1), key(2)], "the server's again");
}

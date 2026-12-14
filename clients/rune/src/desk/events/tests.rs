use std::sync::Arc;

use phux_client_runtime::control::Event;
use rune::Tx;

use crate::desk::NoticeKind;

/// A reconnect replays the shown pane's stream itself. When the server
/// refuses that replay, the window must say so rather than keep showing
/// the last frame as if it were live; a pane still waiting asks again.
#[test]
fn a_refused_replay_of_a_shown_pane_says_so() {
    let replica = crate::test_support::terminal::Replica::new(80, 24, 2);
    let client = Arc::clone(&replica.client);
    let mut desk = crate::test_support::window();
    desk.connection.client = Some(Arc::clone(&client));
    desk.connection
        .seed_view_sources(&[1; 16], &replica.sources);
    let refused = |terminal_id| Event::TerminalAttached {
        request_id: 9_999,
        terminal_id,
        error: Some("native limit exceeded".to_owned()),
    };

    let waiting = phux_protocol::ids::ResourceId::local(77);
    assert!(!desk.apply(&client, refused(waiting), &mut Tx::default()));
    assert!(desk.notice.is_none(), "no view, nothing to say");

    assert!(desk.apply(
        &client,
        refused(replica.terminal.clone()),
        &mut Tx::default()
    ));
    let notice = desk.notice.as_ref().map(|n| (n.kind, n.text.clone()));
    assert_eq!(
        notice,
        Some((
            NoticeKind::Error,
            "Couldn't open a pane: native limit exceeded".to_owned()
        ))
    );
    assert!(desk.connection.view_intents[&replica.terminal].refused());
}

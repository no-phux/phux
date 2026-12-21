use std::sync::Arc;

use phux_client_runtime::control::Event;
use rune::Tx;

use crate::desk::NoticeKind;

#[test]
fn covered_pane_keeps_a_bell_across_layout_and_window_focus_changes() {
    use crate::activity::Mark;
    let replica = crate::test_support::terminal::Replica::new(80, 24, 1);
    let mut desk = replica.window();
    replica.show(&mut desk);
    let id = &replica.terminal;
    desk.focused = true;
    desk.settings_open = true;
    desk.apply(
        &replica.client,
        Event::Bell {
            terminal_id: id.clone(),
        },
        &mut Tx::default(),
    );
    assert_eq!(desk.activities.mark(id), Mark::Bell);
    desk.refresh_layout(&replica.client);
    desk.focus_changed(false);
    desk.focus_changed(true);
    desk.report_in_view(&replica.client);
    assert_eq!(desk.activities.mark(id), Mark::Bell);
    desk.settings_open = false;
    desk.report_in_view(&replica.client);
    assert_eq!(desk.activities.mark(id), Mark::None);
}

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

#[test]
fn a_refused_pane_names_itself_and_its_session_falls_back_to_another_pane() {
    use phux_client_runtime::control::PaneDescriptor;
    use phux_protocol::ids::ResourceId;

    let replica = crate::test_support::terminal::Replica::new(80, 24, 1);
    let client = Arc::clone(&replica.client);
    let mut desk = replica.window();
    let bad = ResourceId::local(10);
    let healthy = ResourceId::local(11);
    let panes = vec![
        PaneDescriptor {
            title: Some("chart".to_owned()),
            ..crate::test_support::server::bare_pane(10, 2, "charts")
        },
        PaneDescriptor {
            title: Some("shell".to_owned()),
            ..crate::test_support::server::bare_pane(11, 2, "charts")
        },
    ];
    let sessions = vec![crate::test_support::server::bare_session(2, "charts")];
    desk.connection.topology = Some(crate::desk::topology(sessions, panes));
    desk.connection.view_server = Some(vec![1; 16]);
    desk.connection.view_epoch = 1;
    desk.show(&bad, "charts");
    desk.connection
        .view_intents
        .get_mut(&bad)
        .expect("intent")
        .set_subscribing(42);

    assert!(desk.apply(
        &client,
        Event::TerminalAttached {
            request_id: 42,
            terminal_id: bad.clone(),
            error: Some("native limit exceeded".to_owned()),
        },
        &mut Tx::default(),
    ));
    let notice = desk.notice.as_ref().map(|n| (n.kind, n.text.clone()));
    assert_eq!(
        notice,
        Some((
            NoticeKind::Error,
            "Couldn't open chart: native limit exceeded".to_owned()
        ))
    );
    assert!(desk.connection.view_intents[&bad].refused());
    assert_eq!(
        desk.connection.wanted.as_ref().map(|(id, _)| id),
        Some(&healthy),
        "refusing one pane falls back to another openable pane in the session"
    );
    assert_eq!(
        desk.session_pane(2),
        Some(healthy),
        "re-selecting the session skips the refused pane"
    );
}

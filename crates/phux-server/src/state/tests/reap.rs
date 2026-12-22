//! Moving and reaping panes, and ephemeral-session cleanup.

use super::*;

/// Move `pane` into `to` through a committed `ResourceMove`.
fn move_pane(s: &mut ServerState, pane: ResourceId, to: phux_core::ids::SessionId) {
    let record = s.registry().record(pane).expect("pane").clone();
    let from = s.org().session(&record.session).expect("from").revision;
    let to_key = s.registry().session_key(to).expect("to");
    let to_revision = s.org().session(&to_key).expect("to").revision;
    s.commit(
        phux_core::Op::ResourceMove {
            resource: record.key,
            from: record.session,
            from_expected: from,
            to: to_key,
            to_expected: to_revision,
        },
        &phux_core::Actor::owner(),
    )
    .expect("move commits");
}

#[test]
fn a_move_that_empties_an_ephemeral_source_deletes_it() {
    // ADR-0160: membership moves; the process and its handle survive.
    let mut s = ServerState::new();
    let (sid_a, pid_a) = s
        .create_terminal(
            TerminalTarget::NewSession {
                name: "a",
                lifetime: phux_core::SessionLifetime::Ephemeral,
            },
            phux_core::TerminalLaunch::default(),
            phux_core::ExitPolicy::Remove,
            &phux_core::Actor::owner(),
        )
        .expect("a");
    let (sid_b, _pid_b) = s.seed_session("b");
    let attached = s.clients_mut().new_client_id();
    s.attach_default_caps(attached, "a", mk_tx()).unwrap();

    move_pane(&mut s, pid_a, sid_b);

    assert!(
        s.registry().session(sid_a).is_none(),
        "emptied ephemeral session deleted"
    );
    assert_eq!(
        s.take_killed_sessions(),
        vec![sid_a],
        "its clients are detached"
    );
    assert_eq!(
        s.clients()
            .attached_in_session(sid_a)
            .iter()
            .map(|(client, _)| *client)
            .collect::<Vec<_>>(),
        vec![attached],
        "session-attached clients remain discoverable by stable id after delete"
    );
    assert_eq!(s.registry().session_of(pid_a), Some(sid_b));

    // A persistent source survives empty.
    let (sid_c, pid_c) = s.seed_session("c");
    move_pane(&mut s, pid_c, sid_b);
    assert!(
        s.registry().session(sid_c).is_some(),
        "persistent source kept"
    );
    assert!(s.registry().terminal(pid_c).is_some());
}

#[test]
fn reaping_the_last_pane_of_an_ephemeral_session_deletes_it() {
    let mut s = ServerState::new();
    let (sid, pid) = s
        .create_terminal(
            TerminalTarget::NewSession {
                name: "quick",
                lifetime: phux_core::SessionLifetime::Ephemeral,
            },
            phux_core::TerminalLaunch::default(),
            phux_core::ExitPolicy::Remove,
            &phux_core::Actor::owner(),
        )
        .expect("quick");

    let idle = s.reap_resource(pid);

    assert!(idle, "nothing runs once the only pane is reaped");
    assert!(
        s.registry().session(sid).is_none(),
        "session deleted with it"
    );
    assert!(s.registry().terminal(pid).is_none());
}

#[test]
fn reap_clears_agent_asked_state() {
    let mut s = ServerState::new();
    let (_sid, pid) = s.seed_session("default");
    s.report_agent_asked(
        pid,
        phux_agent_session::asked::AskedSource::Hook,
        phux_agent_session::asked::AskedPayload {
            id: "hook".to_owned(),
            question: "Approve?".to_owned(),
            suggestions: Vec::new(),
            elapsed_seconds: None,
            resource: None,
        },
    );
    assert!(s.current_agent_asked(pid).is_some());

    s.reap_resource(pid);

    assert!(s.current_agent_asked(pid).is_none());
}

#[test]
fn reaping_a_pane_clears_client_bookkeeping_and_disconnect_never_resurrects_wire_id() {
    use phux_protocol::policy::TransportType;
    let mut s = ServerState::new();
    let (_sid, pid) = s.seed_session("work");
    let client = s.clients_mut().new_client_id();
    s.clients_mut()
        .set_peer_identity(client, crate::test_support::peer(TransportType::UnixSocket));
    s.attach_default_caps(client, "work", mk_tx())
        .expect("attach");
    let wire = s.idspace.intern_resource(pid);

    s.note_sized_by(pid, Some(client));
    s.note_explicit_size(client, pid, (100, 30), None);
    s.note_controller(&wire, client);
    s.note_typing(&wire, client, Line::Opens);
    s.set_in_view(client, &wire, true);
    s.clients_mut().mark_viewer(client, &wire, true);

    assert!(s.clients.sized_by.contains_key(&pid));
    assert!(s.clients.controllers.contains_key(&wire));
    assert!(s.clients.typing.contains_key(&wire));
    assert!(
        s.clients.attached[&client]
            .explicit_sizes
            .contains_key(&pid)
    );
    assert!(s.clients.attached[&client].in_view.contains(&wire));
    assert!(s.clients.is_viewer(client, &wire));

    s.reap_resource(pid);

    assert!(!s.clients.sized_by.contains_key(&pid));
    assert!(!s.clients.controllers.contains_key(&wire));
    assert!(!s.clients.typing.contains_key(&wire));
    assert!(
        !s.clients.attached[&client]
            .explicit_sizes
            .contains_key(&pid)
    );
    assert!(!s.clients.attached[&client].in_view.contains(&wire));
    assert!(!s.clients.is_viewer(client, &wire));
    assert!(s.idspace.resource_wire(pid).is_none());

    let next_wire = s.idspace.next_terminal_wire();
    s.forget_connection(client);
    assert!(s.idspace.resource_wire(pid).is_none());
    assert_eq!(s.idspace.next_terminal_wire(), next_wire);

    // Late bookkeeping calls after reap cannot resurrect the wire id or leak entries.
    let other = s.clients_mut().new_client_id();
    s.clients_mut()
        .set_peer_identity(other, crate::test_support::peer(TransportType::UnixSocket));
    s.note_sized_by(pid, Some(other));
    s.note_sized_by(pid, None);
    s.note_controller(&wire, other);
    s.note_typing(&wire, other, Line::Opens);
    assert!(s.idspace.resource_wire(pid).is_none());
    assert_eq!(s.idspace.next_terminal_wire(), next_wire);
    assert!(!s.clients.sized_by.contains_key(&pid));
    assert!(!s.clients.controllers.contains_key(&wire));
    assert!(!s.clients.typing.contains_key(&wire));
}

#[test]
fn disconnecting_after_reaping_a_preserved_pane_keeps_its_finished_handle() {
    let mut s = ServerState::new();
    let (_sid, pid) = s
        .create_terminal(
            TerminalTarget::NewSession {
                name: "placed",
                lifetime: phux_core::SessionLifetime::Persistent,
            },
            phux_core::TerminalLaunch::default(),
            phux_core::ExitPolicy::Retain,
            &phux_core::Actor::owner(),
        )
        .expect("placed");
    let sizer = s.clients_mut().new_client_id();
    s.attach_default_caps(sizer, "placed", mk_tx())
        .expect("attach");
    let wire = s.idspace.intern_resource(pid);
    s.note_sized_by(pid, Some(sizer));

    let _token =
        s.reap_resource_deferring_actor_cancel(pid, phux_core::process::ExitOutcome::UNKNOWN, true);
    assert_eq!(s.idspace.finished_wire(pid), Some(&wire));
    assert!(s.idspace.resource_wire(pid).is_none());

    let next_wire = s.idspace.next_terminal_wire();
    s.forget_connection(sizer);
    assert_eq!(
        s.idspace.finished_wire(pid),
        Some(&wire),
        "disconnecting the sizer must not clear the preserved pane's finished handle",
    );
    assert!(
        s.idspace.resource_wire(pid).is_none(),
        "disconnecting the sizer must not re-intern the retired pane",
    );
    assert_eq!(s.idspace.next_terminal_wire(), next_wire);

    let late = s.clients_mut().new_client_id();
    s.note_sized_by(pid, Some(late));
    s.note_sized_by(pid, None);
    assert_eq!(s.idspace.finished_wire(pid), Some(&wire));
    assert!(s.idspace.resource_wire(pid).is_none());
    assert_eq!(s.idspace.next_terminal_wire(), next_wire);
}

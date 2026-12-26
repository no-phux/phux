//! A session close the server refuses, or holds for approval: the session
//! stays listed and on screen, and the window says why.

use super::undo::{reopen_toast, two_tabs_held_on, undo_commands};
use super::*;
use phux_client_runtime::approvals::{Approval, Requester};
use phux_protocol::wire::frame::{CommandResult, ErrorCode, Refusal};

/// Answer the close among `sent` that ends the session.
pub(super) fn answer_end(
    client: &Client,
    rt: &mut Runtime<Desk>,
    sent: &[(u32, Command)],
    result: &CommandResult,
) {
    let request_id = sent.iter().find_map(|(request, command)| {
        matches!(
            command,
            Command::HoldClose {
                end_session: true,
                ..
            }
        )
        .then_some(*request)
    });
    let Some(request_id) = request_id else {
        panic!("nothing ends the session: {sent:?}");
    };
    let result = result.clone();
    let fed = client.feed(FrameKind::CommandResult { request_id, result });
    assert!(fed.is_ok());
    step(rt);
}

fn refused(message: &str) -> CommandResult {
    CommandResult::error(ErrorCode::PermissionDenied, message)
}

/// Close the session, answered yes at the question; what was sent.
fn close(client: &Client, rt: &mut Runtime<Desk>) -> Vec<(u32, Command)> {
    outbound(client);
    rt.update(|d, _| {
        d.close_session();
        d.confirm_pending();
    });
    step(rt);
    undo_commands(client)
}

fn listed(rt: &Runtime<Desk>) -> bool {
    let topology = rt.state.connection.topology.as_ref();
    topology.is_some_and(|t| t.session_keyed(&session()).is_some())
}

fn said(rt: &Runtime<Desk>) -> Vec<String> {
    let toasts = rt.state.toasts().entries().iter();
    toasts.map(|e| e.options.text.clone()).collect()
}

/// Nothing about the session changed in the window, and nothing claims it.
fn assert_open(rt: &Runtime<Desk>) {
    assert!(listed(rt), "still in the list");
    assert_eq!(focus(rt), Some(id(2)), "still on screen");
    assert!(!rt.state.recently_closed(&id(2)));
    assert!(reopen_toast(rt).is_none(), "nothing to undo");
    let said = said(rt);
    assert!(
        !said.iter().any(|t| t.starts_with("Session closed")),
        "{said:?}"
    );
}

/// A device paired before pairing gave `TERMINATE`: the session stays, and
/// the notice names the command that fixes it.
#[test]
fn a_refused_session_close_puts_nothing_away_and_says_how_to_repair() {
    for phone in [false, true] {
        let (client, mut rt) = two_tabs_held_on(phone);
        let sent = close(&client, &mut rt);
        assert_open(&rt);
        answer_end(&client, &mut rt, &sent, &refused("permission denied"));
        assert_open(&rt);
        let said = said(&rt);
        assert!(
            (said.iter())
                .any(|t| t.contains("not closed") && t.contains("phux workload repair-paired")),
            "phone {phone}: {said:?}"
        );

        // It can be asked again.
        assert_eq!(close(&client, &mut rt).len(), 1, "phone {phone}");
    }
}

/// The last tab's close that ends the session is refused the same way.
#[test]
fn a_refused_last_tab_close_keeps_the_tab() {
    let (client, mut rt) = two_tabs_held_on(false);
    close_second_tab(&client, &mut rt);
    rt.update(|d, _| {
        d.set_keeps_empty_sessions(false);
        d.select_tab(0);
        d.focus_pane(&id(2));
    });
    step(&mut rt);
    outbound(&client);
    rt.update(|d, tx| d.shortcut(crate::keys::Shortcut::CloseTab, tx));
    let sent = undo_commands(&client);
    answer_end(&client, &mut rt, &sent, &refused("permission denied"));
    assert_open(&rt);
}

/// The close as the server's record shows it held for this connection.
fn held(rt: &Runtime<Desk>, method: &str) -> Approval {
    let own = rt.state.connection.view_size.own_client;
    Approval {
        id: "0123456789abcdef0123456789abcdef".to_owned(),
        requester: Requester {
            client: own.map_or(0, phux_protocol::ids::ClientId::get),
            credential_id: None,
            client_name: None,
        },
        method: method.to_owned(),
        signal: None,
        subjects: vec![format!("session:{}", session())],
        says: None,
        sent: None,
        credential: None,
        requested_at_ms: 0,
        expires_at_ms: 0,
    }
}

fn poll(rt: &mut Runtime<Desk>, clock: f64) {
    rt.update(|d, tx| {
        d.poll(clock, tx);
    });
}

const WAITING: &str = "Waiting for approval to close 'work'";

/// Held for approval: the window says it waits, once, and sends nothing more;
/// the session leaves when it is approved, and stays when it is denied.
#[test]
fn a_held_session_close_says_it_waits_until_someone_decides() {
    for phone in [false, true] {
        for approved in [true, false] {
            let (client, mut rt) = two_tabs_held_on(phone);
            let sent = close(&client, &mut rt);
            let other = Approval {
                requester: Requester {
                    client: 99,
                    credential_id: None,
                    client_name: None,
                },
                ..held(&rt, "HOLD_CLOSE")
            };
            rt.update(|d, _| d.inbox.approvals = vec![other]);
            poll(&mut rt, 1.1);
            assert!(!said(&rt).iter().any(|t| t == WAITING), "someone else's");
            let mine = held(&rt, "HOLD_CLOSE");
            rt.update(|d, _| d.inbox.approvals = vec![mine]);
            poll(&mut rt, 1.2);
            assert!(said(&rt).iter().any(|t| t == WAITING), "{:?}", said(&rt));
            assert_open(&rt);
            assert!(close(&client, &mut rt).is_empty(), "asked once");

            let answer = if approved {
                CommandResult::Ok
            } else {
                refused("approval denied")
            };
            answer_end(&client, &mut rt, &sent, &answer);
            assert!(!said(&rt).iter().any(|t| t == WAITING), "no longer waits");
            if approved {
                assert!(!listed(&rt), "held: out of the list");
                assert!(rt.state.recently_closed(&id(2)), "and can be undone");
                assert_eq!(reopen_toast(&rt).is_some(), phone);
            } else {
                assert_open(&rt);
                let said = said(&rt);
                assert!(
                    said.iter().any(|t| t.contains("approval denied")),
                    "{said:?}"
                );
                assert!(
                    !said.iter().any(|t| t.contains("repair-paired")),
                    "{said:?}"
                );
            }
        }
    }
}

/// A connection that can't read approvals still hears that nothing closed,
/// and a new connection does not wait for an answer that can't come.
#[test]
fn an_unanswered_session_close_is_said_and_forgotten_on_reconnect() {
    let (client, mut rt) = two_tabs_held_on(false);
    close(&client, &mut rt);
    poll(&mut rt, 2.0);
    assert!(said(&rt).is_empty(), "{:?}", said(&rt));
    poll(&mut rt, 4.0);
    let quiet = said(&rt);
    assert!(
        quiet
            .iter()
            .any(|t| t.contains("may be waiting for approval")),
        "{quiet:?}"
    );
    assert_open(&rt);
    rt.update(|d, _| assert!(d.forget_endings()));
    assert!(!rt.state.is_ending(session()));
    let lost = said(&rt);
    assert!(
        lost.iter().any(|t| t.contains("may still be open")),
        "{lost:?}"
    );
}

/// With Undo off the close is a `SESSION_KILL`, refused in its own shape.
#[test]
fn a_refused_session_kill_is_said_too() {
    use phux_client_core::org_ops::OrgOutcome;
    let (_client, mut rt) = two_tabs_held_on(false);
    let operation = phux_protocol::ids::OperationId::new([9; 16]);
    let Some(operation) = operation else {
        panic!("a nonzero operation id");
    };
    let verb = phux_protocol::kinds::Verb::Terminate;
    let outcome = OrgOutcome::Refused(Refusal::Unauthorized { verb });
    rt.update(|d, _| {
        d.follow_kill(operation, session());
        assert!(d.ending_outcome(operation, &outcome));
        assert!(!d.ending_outcome(operation, &outcome), "answered once");
    });
    assert_open(&rt);
    let said = said(&rt);
    assert!(said.iter().any(|t| t.contains("repair-paired")), "{said:?}");
}

/// A close the server held, then could not carry out, comes back with what the
/// server says about it: the session is listed again, not just gone.
#[test]
fn a_session_the_server_could_not_close_is_listed_again_with_its_reason() {
    let (client, mut rt) = two_tabs_held_on(false);
    let sent = close(&client, &mut rt);
    answer_end(&client, &mut rt, &sent, &CommandResult::Ok);
    assert!(!listed(&rt), "held, so off the list");
    rt.state.clock += 700.0;
    rt.update(Desk::expire_closed_tabs);
    let message = "session 'work' is still open: a close in it could not be carried out (full)";
    let fed = client.feed(FrameKind::Error {
        request_id: None,
        code: ErrorCode::Unavailable,
        message: message.to_owned(),
    });
    assert!(fed.is_ok());
    step(&mut rt);
    assert!(listed(&rt));
    assert!(
        said(&rt).iter().any(|text| text.contains("still open")),
        "{:?}",
        said(&rt)
    );
}

//! Independent lifecycle-review regression tests:
//! - Same-Arc HELLO from a new server incarnation in `Negotiated` while cached
//!   topology still belongs to the old incarnation (no-Organization).
//! - Terminal client statuses (`Failed` / `Closed`) retiring immediately with
//!   no same-poll re-ask and no stale-UI writes.
//! - Normal same-incarnation transient backing-off reconnect preserving state.

use std::sync::Arc;

use opencode_kit::client::Write;
use opencode_kit::model::Attachment;
use phux_client_runtime::Client;
use phux_client_runtime::Runtime as PhuxRuntime;
use phux_client_runtime::control::{ControlOptions, ControlPlane, SessionRecovery, Status};
use phux_protocol::agent_endpoint::{
    EndpointAnswer, EndpointAuth, EndpointSecret, ProviderEndpoint,
};
use phux_protocol::caps::{ServerCapabilities, ServerFeatureExt2, ServerFeatureExt2Set};
use phux_protocol::ids::{ResourceId, ResourceKind, SessionId, WindowId};
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, FrameKind};
use phux_protocol::wire::info::{
    AgentFacet, ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo,
};
use phux_wire_fixtures::{HelloOk, command_value};
use session_view::TimelineHost as _;
use session_view::composer::ComposerHost;
use session_view::dock::DockHost as _;

use super::*;
use crate::features::opencode::compose;
use crate::wire_fixture::{answer, bootstrap, outbound, request};

fn basic_endpoint(password: &str) -> EndpointAnswer {
    EndpointAnswer::Endpoint(ProviderEndpoint {
        provider: "opencode".to_owned(),
        url: "http://127.0.0.1:9".to_owned(),
        port: 9,
        auth: EndpointAuth::Basic {
            username: "opencode".to_owned(),
            password: EndpointSecret::new(password.to_owned()),
        },
    })
}

fn connect_credential(replica: &Replica, rt: &mut Runtime<Desk>, password: &str) {
    let request = asked(replica)[0];
    let value = CommandValue::AgentEndpoint(Box::new(basic_endpoint(password)));
    replica.client.feed(command_value(request, value)).unwrap();
    until(rt, |d| d.features.opencode.live.holds_credential());
}

fn endpoint_caps() -> ServerCapabilities {
    ServerCapabilities::new().with_features_ext2(ServerFeatureExt2Set::with(&[
        ServerFeatureExt2::AgentSessionEndpoint,
    ]))
}

/// What an incarnation lists: its terminal, and optionally the OpenCode agent
/// session bound to it.
fn incarnation_snapshot(term: &ResourceId, include_agent: bool) -> SessionSnapshot {
    let window = WindowId::new(1);
    let session = SessionId::new(1);
    let mut resources =
        vec![ResourceInfo::new(term.clone(), window, 120, 40).with_session(Some(session))];
    if include_agent {
        let facet = AgentFacet::new("opencode", "working").with_native_id(Some(NATIVE.to_owned()));
        resources.push(
            ResourceInfo::resource(agent(), ResourceKind::AgentSession)
                .with_session(Some(session))
                .with_title(Some("Embed the timeline".into()))
                .with_parent(Some(term.clone()))
                .with_agent(Some(facet)),
        );
    }
    SessionSnapshot::new(session, window, term.clone())
        .with_sessions(vec![SessionInfo::new(session, "work")])
        .with_windows(vec![
            WindowInfo::new(window, session, "shell").with_active_resource(Some(term.clone())),
        ])
        .with_resources(resources)
}

/// Drive incarnation 1's HELLO, `GetState`, attach, and bootstrap, returning the
/// settled window.
fn connect_incarnation_one(client: &Arc<Client>, mut desk: Desk) -> Runtime<Desk> {
    let terminal = ResourceId::local(1);
    desk.attach_undialed(client.clone());
    client.with_control(ControlPlane::connection_opened);
    let _ = client.take_outbound();
    client
        .feed(HelloOk::new(vec![1; 16], endpoint_caps()).build())
        .expect("hello 1");
    let get_state = request(&outbound(client), |c| matches!(c, Command::GetState { .. }))
        .expect("initial GetState");
    answer(
        client,
        get_state,
        CommandValue::State(incarnation_snapshot(&terminal, true)),
    );
    let mut rt =
        crate::test_support::runtime(desk, crate::ui::view, SIZE, rune::Env::new(true, SCALE));
    rt.on_key = Some(Desk::key);
    settle(&mut rt);
    let attach = request(
        &outbound(client),
        |c| matches!(c, Command::AttachResource { terminal_id, .. } if terminal_id == &terminal),
    )
    .expect("attach terminal 1");
    client
        .feed(FrameKind::CommandResult {
            request_id: attach,
            result: CommandResult::Ok,
        })
        .expect("attach ok 1");
    bootstrap(client, &terminal, [1, 1], [120, 40], b"incarnation 1\r\n");
    settle(&mut rt);
    rt
}

/// Open the agent, connect its credential, and leave a same-host draft plus a
/// stale queued answer behind.
fn open_agent_on_incarnation_one(client: &Arc<Client>, rt: &mut Runtime<Desk>) {
    rt.update(|d, _| {
        let fixture = session_view::fixture::transcript(1_700_000_000_000, false);
        d.features
            .opencode
            .merge(NATIVE.to_owned(), fixture.messages);
        d.show(&agent(), "work");
    });
    settle(rt);
    let ask = request(&outbound(client), |c| {
        matches!(c, Command::AgentSessionEndpoint { .. })
    })
    .expect("endpoint ask on incarnation 1");
    answer(
        client,
        ask,
        CommandValue::AgentEndpoint(Box::new(basic_endpoint("incarnation-1-secret"))),
    );
    until(rt, |d| d.features.opencode.live.holds_credential());
    rt.update(|d, _| {
        *d.composer_edit_mut() = rune::TextEdit::new("Same-host unsent draft");
        let stale = d.features.opencode.live.answerer(agent(), 999);
        stale(Ok(basic_endpoint("stale-v1-queued")));
    });
    let _ = client.take_outbound();
}

/// Negotiate incarnation 2 on the same client, returning its pending `GetState`.
fn negotiate_incarnation_two(client: &Arc<Client>) -> u32 {
    client.with_control(ControlPlane::connection_opened);
    let _ = client.take_outbound();
    client
        .feed(HelloOk::new(vec![2; 16], endpoint_caps()).build())
        .expect("hello for incarnation 2");
    assert_eq!(client.status(), Status::Negotiated);
    request(&outbound(client), |c| matches!(c, Command::GetState { .. }))
        .expect("incarnation 2 GetState")
}

/// Land incarnation 2 on `terminal`: `GetState` answer, attach, bootstrap.
fn land_incarnation_two(
    client: &Arc<Client>,
    rt: &mut Runtime<Desk>,
    get_state: u32,
    terminal: &ResourceId,
) {
    answer(
        client,
        get_state,
        CommandValue::State(incarnation_snapshot(terminal, false)),
    );
    settle(rt);
    let attach = request(
        &outbound(client),
        |c| matches!(c, Command::AttachResource { terminal_id, .. } if terminal_id == terminal),
    )
    .expect("attach terminal 2 on incarnation 2");
    client
        .feed(FrameKind::CommandResult {
            request_id: attach,
            result: CommandResult::Ok,
        })
        .expect("attach ok 2");
    bootstrap(
        client,
        terminal,
        [10, 10],
        [120, 40],
        b"incarnation 2 shell\r\n",
    );
    settle(rt);
}

#[test]
fn same_arc_hello_from_new_incarnation_in_negotiated_never_asks_or_recycles_numeric_ids() {
    // Production Rune client options: `attach: None` + `CallerValidated`, on a
    // no-Organization server that advertises `AGENT_SESSION_ENDPOINT`.
    let client = Arc::new(PhuxRuntime::embedded(ControlOptions {
        attach: None,
        session_recovery: SessionRecovery::CallerValidated,
        ..ControlOptions::default()
    }));
    let mut desk = crate::test_support::window();
    desk.labs.flags.insert(OPENCODE_TIMELINE.to_owned(), true);
    let mut rt = connect_incarnation_one(&client, desk);
    open_agent_on_incarnation_one(&client, &mut rt);

    // Incarnation 2: ONLY connection_opened + HELLO_OK([2; 16]). Status is
    // Negotiated; Desk's cached topology still holds incarnation 1's @40/@1.
    let get_state_2 = negotiate_incarnation_two(&client);

    // Before poll, stale UI must already refuse writes because live server != view_server.
    assert!(
        !compose::writable(&rt.state, &agent()),
        "stale view_server must fail closed before poll"
    );

    settle(&mut rt);

    let negotiated_asks: Vec<_> = outbound(&client)
        .into_iter()
        .filter(|f| {
            matches!(
                f,
                FrameKind::Command {
                    command: Command::AgentSessionEndpoint { .. },
                    ..
                }
            )
        })
        .collect();
    assert!(
        negotiated_asks.is_empty(),
        "must NEVER issue AGENT_SESSION_ENDPOINT in Negotiated against stale topology"
    );
    assert!(
        rt.state.shown_resource().is_none(),
        "old viewless selection must be retired without auto-selecting recycled numeric @1: {:?}",
        rt.state.shown_resource()
    );
    assert!(
        rt.state.connection.wanted.is_none(),
        "changed incarnation must never auto-select old numeric parent id: {:?}",
        rt.state.connection.wanted
    );
    assert!(!rt.state.features.opencode.live.holds_credential());
    assert!(rt.state.transcript(NATIVE).is_none());
    assert_eq!(rt.state.features.opencode.live.drain_queued_answers(), 0);
    assert_eq!(
        rt.state.features.opencode.compose.draft_for(NATIVE),
        Some("Same-host unsent draft"),
        "same-machine restart preserves unsent draft"
    );

    // Finish GetState -> AttachResource -> bootstrap on incarnation 2
    // (no-Organization): lands cleanly on incarnation 2's live terminal,
    // never stuck in viewless opening. Fresh wire id `@2` avoids colliding
    // with incarnation 1's intentionally fenced `ViewIntent(@1)`.
    let terminal2 = ResourceId::local(2);
    land_incarnation_two(&client, &mut rt, get_state_2, &terminal2);

    assert_eq!(
        rt.state.shown_resource(),
        Some(&terminal2),
        "no-Organization server restart lands cleanly on incarnation 2's terminal"
    );
    assert!(
        rt.state
            .connection
            .shown
            .as_ref()
            .and_then(|s| s.view)
            .is_some(),
        "incarnation 2 terminal has a live view, not stuck viewless"
    );
}

#[test]
fn failed_and_closed_client_retire_immediately_cannot_reask_or_write_from_stale_ui() {
    for close in [false, true] {
        let (replica, mut rt) = timeline(true);
        let (writes, _said) = rt
            .state
            .features
            .opencode
            .live
            .plug(&agent(), "http://127.0.0.1:9");
        settle(&mut rt);
        assert!(compose::writable(&rt.state, &agent()));
        rt.update(|d, _| {
            *d.composer_edit_mut() = rune::TextEdit::new("Draft before terminal error");
            let stale = d.features.opencode.live.answerer(agent(), 999);
            stale(Ok(basic_endpoint("stale-terminal-secret")));
        });
        let _ = replica.client.take_outbound();

        // Transition the runtime client to Failed or Closed.
        if close {
            replica.client.with_control(ControlPlane::close);
            assert_eq!(replica.client.status(), Status::Closed);
        } else {
            replica
                .client
                .with_control(|c| c.fail("unauthorized: revoked"));
            assert_eq!(replica.client.status(), Status::Failed);
        }

        // Before poll runs, stale presented UI must NOT be able to write.
        assert!(
            !compose::writable(&rt.state, &agent()),
            "close={close}: terminal client status must immediately disable writes"
        );
        rt.update(|d, tx| {
            d.composer_send(tx);
            d.composer_stop(tx);
            d.dock_reply_permission("per_stale", "once");
        });
        assert!(
            writes.try_iter().next().is_none(),
            "close={close}: stale UI cannot send writes after Failed/Closed"
        );

        // Polling must immediately retire credentials, queued answers, and
        // transcripts, and must NOT re-ask AGENT_SESSION_ENDPOINT in the same poll.
        settle(&mut rt);
        let oc = &rt.state.features.opencode;
        assert!(
            !oc.live.holds_credential(),
            "close={close}: credential retired on terminal client"
        );
        assert!(
            oc.sessions.is_empty(),
            "close={close}: transcript retired on terminal client"
        );
        assert_eq!(
            oc.live.drain_queued_answers(),
            0,
            "close={close}: queued answers retired on terminal client"
        );
        assert!(
            asked(&replica).is_empty(),
            "close={close}: must never re-ask AGENT_SESSION_ENDPOINT on Failed/Closed client"
        );
        assert_eq!(
            oc.compose.draft_for(NATIVE),
            Some("Draft before terminal error"),
            "close={close}: same-machine draft preserved"
        );
    }
}

#[test]
fn same_source_loss_keeps_unconfirmed_attempt_and_never_replays_it_across_machines() {
    // An empty field recovers the attempt and files. A newer draft must
    // not take the older attempt's words or attachments.
    for newer in [None, Some("Newer draft")] {
        let (replica, mut rt, lanes) = super::writes::writing(false);
        rt.update(|d, _| {
            assert!(
                d.composer_paste_attachment(Attachment {
                    mime: "text/plain".to_owned(),
                    name: "attempt.txt".to_owned(),
                    bytes: b"attempt bytes".to_vec().into(),
                    media: None,
                }),
                "the writable pane takes the attachment"
            );
            *d.composer_edit_mut() = rune::TextEdit::new("Unconfirmed attempt");
        });
        rt.update(ComposerHost::composer_send);

        let sent = lanes.taken();
        assert!(
            matches!(sent.as_slice(), [Write::Send { .. }]),
            "the prompt went to its pane's lane"
        );
        assert!(rt.state.features.opencode.compose.sending(NATIVE));
        if let Some(text) = newer {
            rt.update(|d, _| *d.composer_edit_mut() = rune::TextEdit::new(text));
        }

        // Same-machine source loss before OpenCode confirms. Nothing replays.
        rt.update(|d, _| d.connection.client = None);
        settle(&mut rt);
        let oc = &rt.state.features.opencode;
        assert_eq!(
            oc.compose.draft_for(NATIVE),
            newer.or(Some("Unconfirmed attempt")),
            "an unconfirmed attempt never clobbers a newer draft"
        );
        assert_eq!(
            oc.compose.attached.files(NATIVE).len(),
            usize::from(newer.is_none()),
            "unconfirmed files must never become part of a newer draft"
        );
        assert!(
            oc.compose.unconfirmed(NATIVE),
            "the pane says delivery is unconfirmed"
        );
        assert!(
            !oc.compose.sending(NATIVE),
            "no attempt is left looking in flight"
        );
        assert!(
            lanes.taken().is_empty(),
            "a lost attempt is never replayed on its own"
        );

        // Reconnecting on the same source draws the note beside the kept
        // words, and still sends nothing.
        rt.update(|d, _| d.attach_undialed(replica.client.clone()));
        settle(&mut rt);
        rt.update(|d, _| {
            let _ = d
                .features
                .opencode
                .live
                .plug(&agent(), "http://127.0.0.1:9");
        });
        settle(&mut rt);
        assert!(compose::writable(&rt.state, &agent()));
        assert!(
            texts(&rt).contains("Delivery unconfirmed"),
            "the pane labels the attempt: {}",
            texts(&rt)
        );
        assert!(lanes.taken().is_empty(), "reconnecting never replays it");

        // Changing machines drops the attempt, the files, and the note: a
        // native session id alone never carries state across machines.
        let other = endpoint_server();
        rt.update(|d, _| d.switch_undialed("other-box", other.client.clone()));
        let compose = &rt.state.features.opencode.compose;
        assert_eq!(compose.draft_for(NATIVE), None);
        assert!(compose.attached.files(NATIVE).is_empty());
        assert!(!compose.unconfirmed(NATIVE));
    }
}

#[test]
fn same_instance_transient_backoff_reconnect_preserves_state() {
    let (replica, mut rt) = timeline(true);
    connect_credential(&replica, &mut rt, "transient-secret");
    let source_before = rt.state.transcript_source_id();
    rt.update(|d, _| {
        *d.composer_edit_mut() = rune::TextEdit::new("Keep during transient blip");
        // Simulate transient backing-off reconnect on the same server incarnation.
        d.connection.status = Status::Connecting;
    });
    let _ = replica.client.take_outbound();

    // Poll while Connecting on the same server incarnation: do not retire.
    settle(&mut rt);
    assert!(
        rt.state.features.opencode.live.holds_credential(),
        "normal same-source backing-off reconnect keeps connection"
    );
    assert!(
        rt.state.transcript(NATIVE).is_some(),
        "normal same-source backing-off reconnect keeps transcript"
    );
    assert_eq!(rt.state.transcript_source_id(), source_before);
    assert_eq!(
        rt.state.features.opencode.compose.draft_for(NATIVE),
        Some("Keep during transient blip")
    );
}

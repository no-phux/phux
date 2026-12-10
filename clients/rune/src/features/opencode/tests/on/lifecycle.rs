//! Lifecycle retirement: client disconnect, window shutdown, server
//! incarnation changes, machine switches, and turning the lab off while a
//! timeline is on screen.

use opencode_kit::model::{Attachment, Message};
use phux_protocol::agent_endpoint::{
    EndpointAnswer, EndpointAuth, EndpointSecret, ProviderEndpoint,
};
use phux_protocol::ids::{ResourceId, ResourceKind, SessionId, WindowId};
use phux_protocol::wire::frame::CommandValue;
use phux_protocol::wire::info::{
    AgentFacet, ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo,
};
use phux_wire_fixtures::command_value;
use session_view::TimelineHost as _;
use session_view::composer::ComposerHost as _;

use super::*;
use crate::test_support::PHONE;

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

/// Answer the pending `AGENT_SESSION_ENDPOINT` ask with a live credential
/// and wait until `Live` holds it.
fn connect_credential(replica: &Replica, rt: &mut Runtime<Desk>, password: &str) {
    let request = asked(replica)[0];
    let value = CommandValue::AgentEndpoint(Box::new(basic_endpoint(password)));
    replica.client.feed(command_value(request, value)).unwrap();
    until(rt, |d| d.features.opencode.live.holds_credential());
}

fn phone_on(replica: Replica) -> (Replica, Runtime<Desk>) {
    list_agent(&replica.client, &replica.terminal, "opencode");
    let mut desk = replica.window().with_phone(true);
    desk.settings_open = false;
    replica.show(&mut desk);
    desk.labs.flags.insert(OPENCODE_TIMELINE.to_owned(), true);
    let mut rt =
        crate::test_support::runtime(desk, crate::ui::view, PHONE, rune::Env::new(true, SCALE));
    rt.on_key = Some(Desk::key);
    settle(&mut rt);
    (replica, rt)
}

#[test]
fn disconnecting_client_retires_credentials_transcripts_and_queued_answers_immediately() {
    let (replica, mut rt) = timeline(true);
    connect_credential(&replica, &mut rt, "hunter2-secret");
    rt.update(|d, _| {
        *d.composer_edit_mut() = rune::TextEdit::new("Unsent same-machine draft");
        // Simulate a stale endpoint answer queued in the channel right as the
        // client disconnects.
        let answerer = d.features.opencode.live.answerer(agent(), 999);
        answerer(Ok(basic_endpoint("queued-stale-secret")));
    });

    // Connection ends with no successor client yet (client == None).
    rt.update(|d, _| {
        d.connection.client = None;
        d.connection.shown = None;
        d.connection.layout = None;
    });
    settle(&mut rt);

    let oc = &rt.state.features.opencode;
    assert!(
        !oc.live.holds_credential(),
        "credentials drop immediately when client becomes None"
    );
    assert!(
        oc.sessions.is_empty(),
        "transcripts drop immediately when client becomes None"
    );
    assert_eq!(
        oc.live.drain_queued_answers(),
        0,
        "queued stale endpoint answers drop immediately with the retired client"
    );
    assert!(
        rt.state
            .features
            .opencode
            .compose
            .draft_for(NATIVE)
            .is_some_and(|draft| draft == "Unsent same-machine draft"),
        "retry on the same machine preserves the unsent draft"
    );
}

#[test]
fn window_shutdown_retires_credentials_transcripts_and_queued_answers() {
    let (replica, mut rt) = timeline(true);
    connect_credential(&replica, &mut rt, "shutdown-secret");
    rt.update(|d, _| {
        let answerer = d.features.opencode.live.answerer(agent(), 999);
        answerer(Ok(basic_endpoint("shutdown-queued-secret")));
        crate::features::shutdown(d);
    });

    let oc = &rt.state.features.opencode;
    assert!(!oc.live.holds_credential());
    assert!(oc.sessions.is_empty());
    assert_eq!(oc.live.drain_queued_answers(), 0);
}

fn durable_endpoint_server() -> Replica {
    use phux_protocol::caps::{
        ServerCapabilities, ServerFeatureExt, ServerFeatureExt2, ServerFeatureExt2Set,
        ServerFeatureExtSet,
    };
    let capabilities = ServerCapabilities::new()
        .with_features_ext(ServerFeatureExtSet::with(&[ServerFeatureExt::Organization]))
        .with_features_ext2(ServerFeatureExt2Set::with(&[
            ServerFeatureExt2::AgentSessionEndpoint,
        ]));
    Replica::with_capabilities(120, 40, 1, capabilities)
}

#[test]
fn server_incarnation_change_on_same_client_retires_state_without_breaking_same_incarnation_reconnect()
 {
    let (replica, mut rt) = window_on(durable_endpoint_server(), "opencode", true, true);
    rt.update(|d, _| {
        let fixture = session_view::fixture::transcript(1_700_000_000_000, false);
        d.features
            .opencode
            .merge(NATIVE.to_owned(), fixture.messages);
        d.show(&agent(), "work");
    });
    settle(&mut rt);
    connect_credential(&replica, &mut rt, "incarnation-1-secret");
    let source_v1 = rt.state.transcript_source_id();
    rt.update(|d, _| {
        *d.composer_edit_mut() = rune::TextEdit::new("Draft across server restart");
    });

    // Same server incarnation (1 -> 1) reconnect must not destroy the model.
    replica.replace_server(1);
    list_agent(&replica.client, &replica.terminal, "opencode");
    settle(&mut rt);
    assert!(
        rt.state.features.opencode.live.holds_credential(),
        "same server incarnation keeps its live connection"
    );
    assert!(
        rt.state.transcript(NATIVE).is_some(),
        "same server incarnation keeps its transcript"
    );
    assert_eq!(rt.state.transcript_source_id(), source_v1);
    assert_eq!(rt.state.composer_edit().text, "Draft across server restart");

    // Different server incarnation (1 -> 2) on the same Arc<Client> must
    // retire credentials, queued answers, and transcripts, while preserving
    // same-machine drafts.
    let stale_sender = rt.state.features.opencode.live.answerer(agent(), 999);
    stale_sender(Ok(basic_endpoint("stale-incarnation-1")));
    replica.replace_server(2);
    settle(&mut rt);

    assert_ne!(
        rt.state.transcript_source_id(),
        source_v1,
        "new server incarnation fences transcript source identity"
    );
    assert!(
        rt.state.transcript(NATIVE).is_none(),
        "old server incarnation transcript is retired"
    );
    assert!(
        !rt.state.features.opencode.live.holds_credential(),
        "old server incarnation credential is dropped"
    );
    assert_eq!(
        rt.state.features.opencode.live.drain_queued_answers(),
        0,
        "stale queued endpoint answers from the old incarnation are dropped"
    );
    assert_eq!(
        rt.state.features.opencode.compose.draft_for(NATIVE),
        Some("Draft across server restart"),
        "same-machine server restart keeps the person's unsent draft"
    );
    // Re-listing and opening the session on the new incarnation asks it for a
    // fresh endpoint and surfaces the preserved same-machine draft.
    // `replace_server` may leave an automatic topology refresh queued for
    // resources absent from `Attached`; answer it first so the second read
    // lands cleanly.
    list_agent(&replica.client, &replica.terminal, "opencode");
    if replica
        .client
        .topology()
        .is_none_or(|t| t.agent_sessions.is_empty())
    {
        list_agent(&replica.client, &replica.terminal, "opencode");
    }
    settle(&mut rt);
    let _ = replica.client.take_outbound();
    rt.update(|d, _| d.show(&agent(), "work"));
    settle(&mut rt);
    assert!(
        !asked(&replica).is_empty(),
        "the shown pane asks the new server incarnation for a fresh endpoint"
    );
    assert_eq!(rt.state.composer_edit().text, "Draft across server restart");
}

#[test]
fn switching_machines_clears_drafts_and_attachments_even_when_native_id_repeats() {
    let (replica, mut rt) = timeline(true);
    connect_credential(&replica, &mut rt, "machine-a-secret");
    rt.update(|d, _| {
        *d.composer_edit_mut() = rune::TextEdit::new("Machine A private draft");
        let attached = d.composer_paste_attachment(Attachment {
            mime: "text/plain".to_owned(),
            name: "secret-a.txt".to_owned(),
            bytes: b"machine A bytes".to_vec().into(),
            media: None,
        });
        assert!(attached, "attachment accepted on writable desktop pane");
    });
    assert_eq!(rt.state.composer_edit().text, "Machine A private draft");
    assert_eq!(rt.state.composer_attachments().len(), 1);

    // Switch to a different machine whose OpenCode session happens to declare
    // the exact same native session id.
    let other = endpoint_server();
    list_agent(&other.client, &other.terminal, "opencode");
    rt.update(|d, _| {
        d.switch_undialed("machine-b", other.client.clone());
        other.attach(d);
        d.connection.status = other.client.status();
        d.connection.topology = other.client.topology();
    });
    settle(&mut rt);

    assert!(
        !rt.state.features.opencode.live.holds_credential(),
        "old machine credential dropped"
    );
    assert!(
        rt.state.transcript(NATIVE).is_none(),
        "old machine transcript dropped"
    );
    rt.update(|d, _| d.show(&agent(), "work"));
    settle(&mut rt);
    assert_eq!(
        rt.state.composer_edit().text,
        "",
        "draft from machine A must never carry over to machine B"
    );
    assert!(
        rt.state.composer_attachments().is_empty(),
        "attachments from machine A must never carry over to machine B"
    );
}

#[test]
fn turning_the_lab_off_while_viewing_a_timeline_returns_to_parent_terminal() {
    let lab = phux_config_core::labs::lab(OPENCODE_TIMELINE).expect("registered lab");

    // 1. Desktop-hosted --phone via toggle_lab (the real Settings switch).
    let (replica, mut rt) = phone_on(endpoint_server());
    rt.update(|d, _| d.show(&agent(), "work"));
    settle(&mut rt);
    connect_credential(&replica, &mut rt, "phone-lab-secret");
    assert_eq!(rt.state.shown_resource(), Some(&agent()));

    rt.update(|d, _| d.toggle_lab(lab));
    assert_eq!(
        rt.state.shown_resource(),
        Some(&replica.terminal),
        "toggle_lab immediately returns to the parent terminal before the next frame"
    );
    assert!(
        rt.state
            .connection
            .shown
            .as_ref()
            .and_then(|s| s.view)
            .is_some(),
        "returned to a real terminal view"
    );
    settle(&mut rt);
    assert!(!rt.state.features.opencode.live.holds_credential());
    assert!(
        !texts(&rt).contains("Opening pane"),
        "never trapped in a viewless terminal placeholder: {}",
        texts(&rt)
    );

    // 2. Desktop via direct labs flag change caught on poll.
    let (replica, mut rt) = timeline(true);
    connect_credential(&replica, &mut rt, "desktop-lab-secret");
    assert_eq!(rt.state.shown_resource(), Some(&agent()));
    rt.update(|d, _| {
        d.labs.flags.insert(OPENCODE_TIMELINE.to_owned(), false);
    });
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    assert!(
        rt.state
            .connection
            .shown
            .as_ref()
            .and_then(|s| s.view)
            .is_some()
    );
    assert!(!rt.state.features.opencode.live.holds_credential());
}

#[test]
fn turning_the_lab_off_without_a_live_parent_falls_back_to_a_live_terminal() {
    let replica = endpoint_server();
    let missing_parent = ResourceId::local(99);
    // List an OpenCode agent session whose parent terminal is no longer live.
    {
        use phux_client_runtime::control::ControlPlane;
        let window = WindowId::new(1);
        let session = SessionId::new(1);
        let facet = AgentFacet::new("opencode", "working").with_native_id(Some(NATIVE.to_owned()));
        let snapshot = SessionSnapshot::new(session, window, replica.terminal.clone())
            .with_sessions(vec![SessionInfo::new(session, "work")])
            .with_windows(vec![WindowInfo::new(window, session, "shell")])
            .with_resources(vec![
                ResourceInfo::new(replica.terminal.clone(), window, 120, 40)
                    .with_session(Some(session)),
                ResourceInfo::resource(agent(), ResourceKind::AgentSession)
                    .with_session(Some(session))
                    .with_title(Some("Orphan timeline".into()))
                    .with_parent(Some(missing_parent.clone()))
                    .with_agent(Some(facet)),
            ]);
        let req = replica
            .client
            .with_control(ControlPlane::refresh_topology)
            .expect("topology request");
        replica
            .client
            .feed(command_value(req, CommandValue::State(snapshot)))
            .expect("snapshot");
    }
    let mut desk = replica.window().with_phone(true);
    desk.settings_open = false;
    replica.show(&mut desk);
    desk.labs.flags.insert(OPENCODE_TIMELINE.to_owned(), true);
    let mut rt =
        crate::test_support::runtime(desk, crate::ui::view, PHONE, rune::Env::new(true, SCALE));
    settle(&mut rt);

    rt.update(|d, _| {
        d.features.opencode.merge(
            NATIVE.to_owned(),
            vec![Message::User {
                id: "m1".to_owned(),
                text: "Orphan prompt".to_owned(),
            }],
        );
        d.show(&agent(), "work");
    });
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&agent()));

    let lab = phux_config_core::labs::lab(OPENCODE_TIMELINE).expect("registered lab");
    rt.update(|d, _| d.toggle_lab(lab));
    settle(&mut rt);

    assert_eq!(
        rt.state.shown_resource(),
        Some(&replica.terminal),
        "missing parent falls back to the session's live terminal, never the dead parent"
    );
    assert_ne!(
        rt.state.connection.wanted.as_ref().map(|(id, _)| id),
        Some(&missing_parent)
    );
}

//! The OpenCode pane in a real window: an `AgentSession` that names its
//! OpenCode session is listed and drawn as a timeline only with the lab on
//! in an `opencode-view` build, and the window behaves as before otherwise.
//! `opencode_timeline_visual_review_frames` paints session-view's fixture
//! transcript on the phux palette as `gallery/opencode-timeline-LOOK`.

use phux_client_runtime::Client;
use phux_config_core::labs::OPENCODE_TIMELINE;
use phux_protocol::ids::{ResourceId, ResourceKind, SessionId, WindowId};
use phux_protocol::wire::info::{
    AgentFacet, ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo,
};
use rune::Runtime;

use crate::desk::Desk;
use crate::test_support::{SCALE, SIZE, terminal::Replica};

/// The `AgentSession` resource the fixture server lists beside terminal 1.
fn agent() -> ResourceId {
    ResourceId::local(40)
}

/// session-view's fixture session id, which the agent names as its own.
const NATIVE: &str = "ses_embed_demo";

/// Tell `client` the server now also lists an agent session of `provider`
/// bound to the terminal, through the real topology refresh.
fn list_agent(client: &Client, terminal: &ResourceId, provider: &str) {
    list_agent_on(client, terminal, provider, NATIVE);
}

/// [`list_agent`], the agent naming OpenCode session `native`.
fn list_agent_on(client: &Client, terminal: &ResourceId, provider: &str, native: &str) {
    list_agents_on(client, terminal, &[(agent(), provider, native)]);
}

/// Tell `client` the server lists one agent session per `(id, provider,
/// native)`, each bound to `terminal`, through the real topology refresh.
fn list_agents_on(client: &Client, terminal: &ResourceId, agents: &[(ResourceId, &str, &str)]) {
    list_agents_titled(client, terminal, agents, "Embed the timeline");
}

/// [`list_agents_on`] with the resource title each agent is listed under.
fn list_agents_titled(
    client: &Client,
    terminal: &ResourceId,
    agents: &[(ResourceId, &str, &str)],
    title: &str,
) {
    use phux_client_runtime::control::ControlPlane;
    use phux_protocol::wire::frame::CommandValue;
    use phux_wire_fixtures::command_value;

    let window = WindowId::new(1);
    let session = SessionId::new(1);
    let mut resources =
        vec![ResourceInfo::new(terminal.clone(), window, 120, 40).with_session(Some(session))];
    resources.extend(agents.iter().map(|(id, provider, native)| {
        let facet =
            AgentFacet::new(*provider, "working").with_native_id(Some((*native).to_owned()));
        ResourceInfo::resource(id.clone(), ResourceKind::AgentSession)
            .with_session(Some(session))
            .with_title(Some(title.to_owned()))
            .with_parent(Some(terminal.clone()))
            .with_agent(Some(facet))
    }));
    let snapshot = SessionSnapshot::new(session, window, terminal.clone())
        .with_sessions(vec![SessionInfo::new(session, "work")])
        .with_windows(vec![WindowInfo::new(window, session, "shell")])
        .with_resources(resources);
    let request = client
        .with_control(ControlPlane::refresh_topology)
        .expect("a topology request");
    client
        .feed(command_value(request, CommandValue::State(snapshot)))
        .expect("the snapshot");
}

/// A window on a server whose terminal runs an agent of `provider`, the
/// lab as `lab` says, showing the terminal.
fn window(provider: &str, lab: bool, dark: bool) -> (Replica, Runtime<Desk>) {
    window_on(Replica::new(120, 40, 1), provider, lab, dark)
}

/// A server that answers `AGENT_SESSION_ENDPOINT`.
#[cfg_attr(
    not(feature = "opencode-view"),
    expect(dead_code, reason = "only a timeline asks")
)]
fn endpoint_server() -> Replica {
    use phux_protocol::caps::{ServerCapabilities, ServerFeatureExt2, ServerFeatureExt2Set};
    let capabilities = ServerCapabilities::new().with_features_ext2(ServerFeatureExt2Set::with(&[
        ServerFeatureExt2::AgentSessionEndpoint,
    ]));
    Replica::with_capabilities(120, 40, 1, capabilities)
}

/// [`window`] on `replica`.
fn window_on(replica: Replica, provider: &str, lab: bool, dark: bool) -> (Replica, Runtime<Desk>) {
    list_agent(&replica.client, &replica.terminal, provider);
    let mut desk = replica.window();
    replica.show(&mut desk);
    if lab {
        desk.labs.flags.insert(OPENCODE_TIMELINE.to_owned(), true);
    }
    let mut rt =
        crate::test_support::runtime(desk, crate::ui::view, SIZE, rune::Env::new(dark, SCALE));
    rt.on_key = Some(Desk::key);
    settle(&mut rt);
    (replica, rt)
}

/// Poll and paint as the app loop would, a quarter second at a time.
fn settle(rt: &mut Runtime<Desk>) {
    for _ in 0..8 {
        let t = rt.clock + 0.25;
        rt.update(|d, tx| {
            d.poll(t, tx);
        });
        rt.frame(0.25);
    }
}

fn listed(desk: &Desk) -> bool {
    desk.addressable().iter().any(|r| r.id == agent())
}

#[test]
fn the_lab_off_lists_and_draws_no_timeline() {
    for provider in ["opencode", "claude"] {
        let (_replica, rt) = window(provider, false, true);
        let desk = &rt.state;
        let topology = desk.connection.topology.as_ref().expect("a topology");
        assert!(
            topology.agent_sessions.iter().any(|a| a.id == agent()),
            "the server listed the agent"
        );
        assert!(!listed(desk), "{provider}: not a place to go");
        assert!(!desk.is_document(&agent()));
        let t = crate::ui::Tokens::resolve(&crate::ui::tokens::Inputs::system(true));
        assert!(crate::features::opencode::pane(desk, &agent(), &t).is_none());
    }
}

#[test]
fn another_providers_session_is_never_drawn() {
    let (_replica, rt) = window("claude", true, true);
    assert!(!listed(&rt.state));
    assert!(!crate::features::opencode::shows(&rt.state, &agent()));
}

#[cfg(feature = "opencode-view")]
mod on {
    use super::*;

    use std::time::{Duration, Instant};

    use phux_protocol::agent_endpoint::{
        EndpointAnswer, EndpointAuth, EndpointRefusalCode as Code, EndpointSecret, ProviderEndpoint,
    };
    use phux_protocol::wire::frame::{Command, CommandValue, ErrorCode, FrameKind};
    use phux_wire_fixtures::{command_err, command_value, decode_one};

    use super::super::why::Why;

    mod attach;
    mod e2e;
    mod launch;
    mod launch_review;
    mod lifecycle;
    mod lifecycle_lab;
    mod lifecycle_review;
    mod looking;
    mod media;
    mod phone;
    mod pickers;
    mod recovery;
    mod source_identity;
    mod writes;

    /// The window with the lab on, the fixture transcript held and the
    /// agent's pane on screen, on a server that has not answered where
    /// OpenCode is yet.
    fn timeline(dark: bool) -> (Replica, Runtime<Desk>) {
        let (replica, mut rt) = window_on(endpoint_server(), "opencode", true, dark);
        rt.update(|d, _| {
            let fixture = session_view::fixture::transcript(1_700_000_000_000, false);
            d.features
                .opencode
                .merge(NATIVE.to_owned(), fixture.messages);
            d.show(&agent(), "work");
        });
        settle(&mut rt);
        (replica, rt)
    }

    /// The agent's pane on screen with no transcript, on `replica`.
    fn shown(replica: Replica) -> (Replica, Runtime<Desk>) {
        let (replica, mut rt) = window_on(replica, "opencode", true, true);
        rt.update(|d, _| d.show(&agent(), "work"));
        settle(&mut rt);
        (replica, rt)
    }

    /// The `AGENT_SESSION_ENDPOINT` requests the window sent since the
    /// last look, by request id.
    fn asked(replica: &Replica) -> Vec<u32> {
        replica
            .client
            .take_outbound()
            .iter()
            .filter_map(|bytes| match decode_one(bytes) {
                FrameKind::Command {
                    request_id,
                    command: Command::AgentSessionEndpoint { agent_session_id },
                } => {
                    assert_eq!(agent_session_id, agent());
                    Some(request_id)
                }
                _ => None,
            })
            .collect()
    }

    /// Settle until `done`, the answer having come back on its worker.
    fn until(rt: &mut Runtime<Desk>, done: impl Fn(&Desk) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done(&rt.state) {
            assert!(Instant::now() < deadline, "the answer never arrived");
            std::thread::sleep(Duration::from_millis(5));
            settle(rt);
        }
    }

    fn texts(rt: &Runtime<Desk>) -> String {
        rt.elements()
            .into_iter()
            .filter_map(|e| e.text)
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn stopped(desk: &Desk) -> bool {
        matches!(
            desk.features.opencode.live.seen(&agent()),
            Some(super::super::live::Seen::Stopped(_))
        )
    }

    #[test]
    fn sidebar_enables_and_opens_only_an_identified_conversation() {
        let (_replica, other) = window("claude", false, true);
        assert!(other.find("opencode-entry").is_none());
        let (_replica, mut rt) = window("opencode", false, true);
        let (x, y) = rt.find("opencode-entry").expect("sidebar shortcut");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        settle(&mut rt);
        assert_eq!(rt.state.shown_resource(), Some(&agent()));
        assert!(rt.find("opencode-entry").is_none());
    }

    #[test]
    fn the_lab_lists_the_session_and_its_pane_draws_the_timeline() {
        let (_replica, rt) = timeline(true);
        let desk = &rt.state;
        let entry = desk.addressable_of(&agent()).expect("listed");
        let identity = entry.agent.as_ref().expect("its agent identity");
        assert_eq!(identity.provider.as_deref(), Some("opencode"));
        assert_eq!(identity.native_id.as_deref(), Some(NATIVE));
        assert_eq!(entry.mirror, "OpenCode timeline");
        assert_eq!(desk.shown_resource(), Some(&agent()));
        assert!(desk.is_document(&agent()), "drawn without a terminal view");
        assert!(rt.find(&format!("opencode-{}", agent())).is_some());
        assert_eq!(desk.features.opencode.active.as_deref(), Some(NATIVE));
        assert!(
            texts(&rt).contains("Can another Rune app render an OpenCode session"),
            "the fixture's first prompt is drawn"
        );
    }

    #[test]
    fn typing_into_the_timeline_reaches_no_terminal() {
        let (_replica, mut rt) = timeline(true);
        rt.key(rune::KeyEvent {
            key: rune::Key::Text("x".into()),
            mods: rune::Mods::default(),
        });
        settle(&mut rt);
        crate::test_support::no_terminal_input(&rt.state);
    }

    #[test]
    fn an_older_server_is_never_asked_and_the_pane_says_so() {
        let (replica, mut rt) = shown(Replica::new(120, 40, 1));
        assert!(asked(&replica).is_empty(), "no bit, no request");
        let words = Why::Unsupported.sentence(rt.state.machines.label());
        assert!(texts(&rt).contains(&words), "{}", texts(&rt));
        let (x, y) = rt.find("opencode-open-terminal").expect("the button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        settle(&mut rt);
        assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    }

    #[test]
    fn a_shown_pane_asks_once_and_says_it_is_looking() {
        let (replica, mut rt) = shown(endpoint_server());
        assert_eq!(asked(&replica).len(), 1);
        settle(&mut rt);
        assert!(asked(&replica).is_empty(), "asked once, not every poll");
        assert!(texts(&rt).contains("Looking for this session's OpenCode server."));
        assert!(rt.find("opencode-open-terminal").is_some());
    }

    #[test]
    fn each_refusal_is_said_in_the_pane_beside_the_terminal() {
        let codes = [
            Code::NoEndpoint,
            Code::ForwardDisabled,
            Code::NoProcess,
            Code::NotSharedService,
            Code::Missing,
            Code::Untrusted,
            Code::Malformed,
            Code::Stale,
            Code::NotLoopback,
            Code::Unknown,
        ];
        for code in codes {
            let (replica, mut rt) = shown(endpoint_server());
            let request = asked(&replica)[0];
            let answer = EndpointAnswer::refused(code, "detail never shown");
            let value = CommandValue::AgentEndpoint(Box::new(answer));
            replica.client.feed(command_value(request, value)).unwrap();
            until(&mut rt, stopped);
            let words = Why::Refused(code).sentence(rt.state.machines.label());
            let text = texts(&rt);
            assert!(text.contains(&words), "{code:?}: {text}");
            assert!(!text.contains("detail never shown"), "{code:?}");
            assert!(rt.find("opencode-open-terminal").is_some(), "{code:?}");
            settle(&mut rt);
            assert!(asked(&replica).is_empty(), "{code:?}: no busy loop");
        }
    }

    #[test]
    fn a_denied_request_says_what_access_it_needs() {
        let (replica, mut rt) = shown(endpoint_server());
        let request = asked(&replica)[0];
        let denied = command_err(request, ErrorCode::PermissionDenied, "no input");
        replica.client.feed(denied).unwrap();
        until(&mut rt, stopped);
        let words = Why::Denied.sentence(rt.state.machines.label());
        assert!(texts(&rt).contains(&words), "{}", texts(&rt));
        assert!(rt.find("opencode-open-terminal").is_some());
    }

    #[test]
    fn every_reason_reads_as_one_or_two_plain_sentences() {
        let mut whys: Vec<Why> = [
            Code::NoEndpoint,
            Code::ForwardDisabled,
            Code::NoProcess,
            Code::NotSharedService,
            Code::Missing,
            Code::Untrusted,
            Code::Malformed,
            Code::Stale,
            Code::NotLoopback,
            Code::Unknown,
        ]
        .into_iter()
        .map(Why::Refused)
        .collect();
        whys.extend([
            Why::Denied,
            Why::Unsupported,
            Why::NotConnected,
            Why::Busy,
            Why::Unreadable,
            Why::Satellite("lab".into()),
            Why::Forward("port 4096 is in use".into()),
            Why::Auth,
            Why::Rejected,
            Why::UnknownSession,
        ]);
        let mut seen = std::collections::HashSet::new();
        for why in whys {
            let words = why.sentence("studio");
            assert!(
                seen.insert(words.clone()),
                "{why:?} repeats another: {words}"
            );
            assert!(words.ends_with('.'), "{why:?}: {words}");
            assert!(words.len() <= 160, "{why:?} is long: {words}");
            let sentences = words.matches(". ").count() + 1;
            assert!(sentences <= 2, "{why:?}: {words}");
            for jargon in ["loopback", "endpoint", "refused", "error", "_", "`"] {
                assert!(!words.contains(jargon), "{why:?} says {jargon}: {words}");
            }
        }
    }

    #[test]
    fn the_credential_stays_in_memory_unprinted_and_drops_with_the_pane() {
        let (replica, mut rt) = shown(endpoint_server());
        let request = asked(&replica)[0];
        let endpoint = EndpointAnswer::Endpoint(ProviderEndpoint {
            provider: "opencode".to_owned(),
            // Nothing listens on the discard port: the connection just fails.
            url: "http://127.0.0.1:9".to_owned(),
            port: 9,
            auth: EndpointAuth::Basic {
                username: "opencode".to_owned(),
                password: EndpointSecret::new("hunter2-secret".to_owned()),
            },
        });
        let value = CommandValue::AgentEndpoint(Box::new(endpoint));
        replica.client.feed(command_value(request, value)).unwrap();
        until(&mut rt, |d| d.features.opencode.live.holds_credential());
        let printed = format!("{:?} {:#?}", rt.state.features, rt.state.features);
        assert!(!printed.contains("hunter2"), "{printed}");
        assert!(rt.find(&format!("opencode-{}", agent())).is_some());

        let terminal = &replica.terminal;
        rt.update(|d, _| d.show(terminal, ""));
        settle(&mut rt);
        assert!(
            rt.state.features.opencode.live.writer(&agent()).is_none(),
            "leaving revokes write access immediately"
        );
        assert!(
            rt.state.features.opencode.live.holds_credential(),
            "same-source connection stays warm inside WARM_GRACE"
        );
        rt.update(|d, _| {
            d.features
                .opencode
                .live
                .evict_expired(std::time::Instant::now() + std::time::Duration::from_secs(60));
        });
        assert!(
            !rt.state.features.opencode.live.holds_credential(),
            "expired warm pane drops credential"
        );
    }

    #[test]
    fn a_new_connection_drops_every_credential_and_transcript() {
        let (replica, mut rt) = timeline(true);
        let request = asked(&replica)[0];
        let endpoint = EndpointAnswer::Endpoint(ProviderEndpoint {
            provider: "opencode".to_owned(),
            url: "http://127.0.0.1:9".to_owned(),
            port: 9,
            auth: EndpointAuth::None,
        });
        let value = CommandValue::AgentEndpoint(Box::new(endpoint));
        replica.client.feed(command_value(request, value)).unwrap();
        until(&mut rt, |d| d.features.opencode.live.holds_credential());
        let other = endpoint_server();
        rt.update(|d, _| other.attach(d));
        settle(&mut rt);
        let oc = &rt.state.features.opencode;
        assert!(!oc.live.holds_credential());
        assert!(oc.sessions.is_empty(), "another machine's transcript");
    }
    /// The window's frame of `rt`, written to the gallery as `name`.
    fn snap(rt: &mut Runtime<Desk>, name: &str, what: &str) {
        let gpu = crate::test_support::gpu();
        rt.set_srgb_blend(true);
        let size = (
            crate::num::sat_u32(SIZE.0 * SCALE),
            crate::num::sat_u32(SIZE.1 * SCALE),
        );
        let pixels = crate::ui::offscreen_as_app(gpu, rt, size);
        assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[0] != p[1]));
        crate::test_support::snap::frame("gallery", name, rt, size, &pixels, what);
    }

    /// session-view's fixture transcript on the phux palette, in dark,
    /// light and a catalog theme; and a pane whose service has stopped,
    /// with and without a transcript.
    #[test]
    fn opencode_timeline_visual_review_frames() {
        for (tag, dark, theme) in [
            ("dark", true, None),
            ("light", false, None),
            ("catppuccin-latte", false, Some("catppuccin-latte")),
        ] {
            let (_replica, mut rt) = timeline(dark);
            if let Some(theme) = theme {
                rt.update(|d, _| d.settings.theme = crate::theme::find(theme));
                settle(&mut rt);
            }
            snap(
                &mut rt,
                &format!("opencode-timeline-{tag}"),
                "an OpenCode agent session's pane drawing session-view's fixture transcript",
            );
        }
        for (tag, held) in [("stopped", false), ("stopped-held", true)] {
            let (replica, mut rt) = if held {
                timeline(true)
            } else {
                shown(endpoint_server())
            };
            let request = asked(&replica)[0];
            let answer = EndpointAnswer::refused(Code::Stale, "");
            let value = CommandValue::AgentEndpoint(Box::new(answer));
            replica.client.feed(command_value(request, value)).unwrap();
            until(&mut rt, stopped);
            snap(
                &mut rt,
                &format!("opencode-timeline-{tag}-dark"),
                "an OpenCode agent session's pane after its background service stopped",
            );
        }
    }
}

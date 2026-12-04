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
    use phux_client_runtime::control::ControlPlane;
    use phux_protocol::wire::frame::CommandValue;
    use phux_wire_fixtures::command_value;

    let window = WindowId::new(1);
    let facet = AgentFacet::new(provider, "working").with_native_id(Some(NATIVE.to_owned()));
    let snapshot = SessionSnapshot::new(SessionId::new(1), window, terminal.clone())
        .with_sessions(vec![SessionInfo::new(SessionId::new(1), "work")])
        .with_windows(vec![WindowInfo::new(window, SessionId::new(1), "shell")])
        .with_resources(vec![
            ResourceInfo::new(terminal.clone(), window, 120, 40)
                .with_session(Some(SessionId::new(1))),
            ResourceInfo::resource(agent(), ResourceKind::AgentSession)
                .with_session(Some(SessionId::new(1)))
                .with_title(Some("Embed the timeline".into()))
                .with_parent(Some(terminal.clone()))
                .with_agent(Some(facet)),
        ]);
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
    let replica = Replica::new(120, 40, 1);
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
        rt.frame(t);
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

    /// The window with the lab on, the fixture transcript held and the
    /// agent's pane on screen.
    fn timeline(dark: bool) -> (Replica, Runtime<Desk>) {
        let (replica, mut rt) = window("opencode", true, dark);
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
        let text: String = rt
            .elements()
            .into_iter()
            .filter_map(|e| e.text)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            text.contains("Can another Rune app render an OpenCode session"),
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
    fn without_a_server_the_pane_offers_the_terminal() {
        let (replica, mut rt) = window("opencode", true, true);
        rt.update(|d, _| d.show(&agent(), "work"));
        settle(&mut rt);
        assert!(
            rt.find("opencode-open-terminal").is_some(),
            "the quiet state"
        );
        let (x, y) = rt.find("opencode-open-terminal").expect("the button");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        settle(&mut rt);
        assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    }

    /// session-view's fixture transcript on the phux palette, in dark,
    /// light and a catalog theme.
    #[test]
    fn opencode_timeline_visual_review_frames() {
        let gpu = crate::test_support::gpu();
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
            rt.set_srgb_blend(true);
            let size = (
                crate::num::sat_u32(SIZE.0 * SCALE),
                crate::num::sat_u32(SIZE.1 * SCALE),
            );
            let pixels = crate::ui::offscreen_as_app(gpu, &mut rt, size);
            assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[0] != p[1]));
            crate::test_support::snap::frame(
                "gallery",
                &format!("opencode-timeline-{tag}"),
                &rt,
                size,
                &pixels,
                "an OpenCode agent session's pane drawing session-view's fixture transcript",
            );
        }
    }
}

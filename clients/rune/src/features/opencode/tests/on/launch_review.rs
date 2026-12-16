//! Whole-window frames of the in-app OpenCode launch surfaces, for visual
//! review beside the old build: desktop palette and sidebar, and phone
//! Sessions at standard and constrained text.
//!
//! This module deliberately uses only the window's own APIs and a fixture
//! server that advertises the launch capability, so it can be transplanted
//! to a build without the launcher and show what that build is missing.
//! Stems are `navigation/opencode-launch-*`; geometries are in the exporter's
//! names and the review inventory is maintained separately.

use phux_client_runtime::control::ControlPlane;
use phux_protocol::caps::{ServerCapabilities, ServerFeatureExt, ServerFeatureExtSet};
use phux_protocol::ids::{ResourceId, ResourceKind, SessionId, WindowId};
use phux_protocol::wire::frame::CommandValue;
use phux_protocol::wire::info::{
    AgentFacet, ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo,
};
use phux_wire_fixtures::command_value;
use rune::{Env, Runtime, TextEdit};

use crate::desk::Desk;
use crate::test_support::terminal::{Replica, organized};
use crate::test_support::{PHONE, SCALE, SIZE};

/// The exact session-view fixture id the listed agent names.
const NATIVE: &str = "ses_visual_launch";
/// A listed agent beside the fixture terminal.
fn agent() -> ResourceId {
    ResourceId::local(40)
}

fn server() -> Replica {
    let capabilities = ServerCapabilities::new().with_features_ext(ServerFeatureExtSet::with(&[
        ServerFeatureExt::NativeAgentLaunch,
    ]));
    Replica::with_capabilities(120, 40, 1, organized(capabilities))
}

/// The long executing-host folder the palette and Sessions must keep
/// readable without dumping a raw absolute path.
const LONG_CWD: &str = "/home/developer/workspaces/example-company/native-opencode-client/review-fixtures/long-project-directory/nested-project/home";

/// The server's graph: the terminal at `/work/opencode`, and the agent it
/// lists beside it, through the real topology refresh.
fn listed(replica: &Replica) {
    listed_at(replica, "/work/opencode");
}

/// [`listed`] with the terminal at `cwd`.
fn listed_at(replica: &Replica, cwd: &str) {
    let window = WindowId::new(1);
    let session = SessionId::new(1);
    let snapshot = SessionSnapshot::new(session, window, replica.terminal.clone())
        .with_sessions(vec![SessionInfo::new(session, "budget")])
        .with_windows(vec![WindowInfo::new(window, session, "shell")])
        .with_resources(vec![
            ResourceInfo::new(replica.terminal.clone(), window, 120, 40)
                .with_session(Some(session))
                .with_cwd(Some(cwd.to_owned())),
            ResourceInfo::resource(agent(), ResourceKind::AgentSession)
                .with_session(Some(session))
                .with_title(Some("Fix the reconnect banner".to_owned()))
                .with_parent(Some(replica.terminal.clone()))
                .with_agent(Some(
                    AgentFacet::new("opencode", "working").with_native_id(Some(NATIVE.to_owned())),
                )),
        ]);
    let request = replica
        .client
        .with_control(ControlPlane::refresh_topology)
        .expect("a graph read");
    replica
        .client
        .feed(command_value(request, CommandValue::State(snapshot)))
        .expect("the graph");
}

fn settle(rt: &mut Runtime<Desk>) {
    for _ in 0..8 {
        let t = rt.clock + 0.25;
        rt.update(|d, tx| {
            d.poll(t, tx);
        });
        rt.frame(t);
    }
}

fn window(replica: &Replica, phone: bool, dark: bool, large: Option<&str>) -> Runtime<Desk> {
    let mut desk = replica.window();
    if phone {
        desk = desk.with_phone(true);
    }
    replica.show(&mut desk);
    if let Some(large) = large {
        assert!(desk.set_accessibility(false, large));
    }
    if !dark {
        desk.settings.theme = crate::theme::find("phux-light");
    }
    let size = if phone { PHONE } else { SIZE };
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, size, Env::new(dark, SCALE));
    rt.on_key = Some(Desk::key);
    settle(&mut rt);
    rt
}

fn snap(rt: &mut Runtime<Desk>, name: &str, size: (f32, f32), what: &str) {
    let gpu = crate::test_support::gpu();
    rt.set_srgb_blend(true);
    let pixels_size = (
        crate::num::sat_u32(size.0 * SCALE),
        crate::num::sat_u32(size.1 * SCALE),
    );
    let pixels = crate::ui::offscreen_as_app(gpu, rt, pixels_size);
    assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[0] != p[1]));
    crate::test_support::snap::frame("navigation", name, rt, pixels_size, &pixels, what);
}

#[test]
fn provider_search_resumes_existing_work_and_new_stays_explicit() {
    use crate::palette::Target;

    for phone in [false, true] {
        let replica = server();
        listed_at(&replica, LONG_CWD);
        let mut rt = window(&replica, phone, true, None);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let _catalog = crate::test_support::ui_cycle::hold_plugin_catalog(&mut rt.state);
        rt.update(|d, _| {
            d.toggle_palette();
            d.palette_query = TextEdit::new("new opencode");
        });
        settle(&mut rt);
        let create = Target::Feature("opencode:new".into());
        assert_eq!(rt.state.palette_hits()[0].item.target, create);
        for query in ["OpenCode", "opencode"] {
            rt.update(|d, _| d.palette_query = TextEdit::new(query));
            settle(&mut rt);
            let hits = rt.state.palette_hits();
            assert!(hits.iter().any(|hit| hit.item.target == create));
            assert!(
                matches!(&hits[0].item.target, Target::Terminal { id, .. } if *id == agent()),
                "{query}, phone={phone}: {hits:?}"
            );
        }
        rt.update(|d, tx| d.palette_run(None, tx));
        settle(&mut rt);
        assert_eq!(rt.state.shown_resource(), Some(&agent()));
    }
}

#[test]
fn opencode_launch_visual_review_frames() {
    for (tag, dark) in [("dark", true), ("light", false)] {
        let replica = server();
        listed(&replica);
        let mut rt = window(&replica, false, dark, None);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let _catalog = crate::test_support::ui_cycle::hold_plugin_catalog(&mut rt.state);
        rt.update(|d, _| {
            d.toggle_palette();
            d.palette_query = TextEdit::new("opencode");
        });
        settle(&mut rt);
        snap(
            &mut rt,
            &format!("opencode-launch-desktop-palette-{tag}"),
            SIZE,
            "the desktop command palette listing New and Resume OpenCode",
        );
    }

    for (shell, size) in [("desktop", SIZE), ("phone", PHONE)] {
        let replica = server();
        listed_at(&replica, LONG_CWD);
        let mut rt = window(&replica, shell == "phone", true, None);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let _catalog = crate::test_support::ui_cycle::hold_plugin_catalog(&mut rt.state);
        rt.update(|d, _| {
            d.toggle_palette();
            d.palette_query = TextEdit::new("opencode");
        });
        settle(&mut rt);
        snap(
            &mut rt,
            &format!("opencode-launch-{shell}-palette-long-cwd-dark"),
            size,
            "the palette offering Resume before New beside a long cwd",
        );
    }

    let replica = server();
    listed(&replica);
    let mut rt = window(&replica, false, true, None);
    snap(
        &mut rt,
        "opencode-launch-desktop-sidebar-dark",
        SIZE,
        "the desktop sidebar's New OpenCode session action",
    );

    for (tag, dark) in [("dark", true), ("light", false)] {
        let replica = server();
        listed(&replica);
        let mut rt = window(&replica, true, dark, None);
        rt.update(|d, _| d.open_phone_sessions());
        settle(&mut rt);
        snap(
            &mut rt,
            &format!("opencode-launch-phone-sessions-{tag}"),
            PHONE,
            "the phone's Sessions page with New and the listed OpenCode conversation",
        );
    }

    let replica = server();
    listed_at(&replica, LONG_CWD);
    let mut rt = window(&replica, true, true, None);
    rt.update(|d, _| d.open_phone_sessions());
    settle(&mut rt);
    snap(
        &mut rt,
        "opencode-launch-phone-sessions-long-cwd-dark",
        PHONE,
        "phone Sessions keeping a long cwd target calm and complete",
    );

    let replica = server();
    listed(&replica);
    let mut rt = window(&replica, true, true, Some("AccessibilityXXXL"));
    rt.update(|d, _| d.open_phone_sessions());
    settle(&mut rt);
    snap(
        &mut rt,
        "opencode-launch-phone-sessions-large-text",
        PHONE,
        "Sessions at the largest content size: the launch action still fits",
    );

    let replica = server();
    listed(&replica);
    let mut rt = window(&replica, true, true, None);
    rt.update(|d, _| d.open_phone_sessions());
    settle(&mut rt);
    let at = rt.find("phone-session-query").expect("the search field");
    rt.pointer_down(at.0, at.1);
    rt.pointer_up(at.0, at.1);
    settle(&mut rt);
    for c in "opencode".chars() {
        rt.update(|d, tx| d.soft(&crate::desk::phone::Soft::Char(c), tx));
    }
    settle(&mut rt);
    snap(
        &mut rt,
        "opencode-launch-phone-sessions-keyboard",
        PHONE,
        "Sessions with the search keyboard up, still offering the launch action",
    );
}

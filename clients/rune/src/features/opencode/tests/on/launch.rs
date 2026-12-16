//! In-app New/Resume on desktop and phone: the exact host session and
//! folder, the exact returned agent, and honest unknown/refused states
//! without terminal input or replay.

use phux_client_runtime::control::ControlPlane;
use phux_config_core::labs::OPENCODE_TIMELINE;
use phux_protocol::caps::{ServerCapabilities, ServerFeatureExt, ServerFeatureExtSet};
use phux_protocol::ids::{ResourceId, ResourceKind, SessionId, WindowId};
use phux_protocol::native_agent::{
    NativeIntegration, NativeIntegrationCatalog, SpawnedNativeAgent,
};
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, ErrorCode, FrameKind};
use phux_protocol::wire::info::{
    AgentFacet, ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo,
};
use phux_wire_fixtures::{command_value, decode_one};
use rune::{Env, Runtime};

use crate::desk::Desk;
use crate::features::opencode::launch::Status;
use crate::test_support::terminal::{Replica, organized};
use crate::test_support::{PHONE, SCALE, SIZE};

mod intent;
mod lifecycle;
mod readiness;

pub(super) use intent::palette_intent;

/// The launch capability the launcher gates on.
fn launch_caps() -> ServerCapabilities {
    ServerCapabilities::new().with_features_ext(ServerFeatureExtSet::with(&[
        ServerFeatureExt::NativeAgentLaunch,
    ]))
}

/// A durable, launchable server with one terminal in session 1.
fn server() -> Replica {
    Replica::with_capabilities(120, 40, 1, organized(launch_caps()))
}

/// session 1's durable key in the fixture organization.
const KEY: [u8; 16] = [1; 16];
/// The launched agent's resource and its OpenCode session id.
const AGENT: u32 = 41;
const NATIVE: &str = "ses_launched_in_app";

fn settle(rt: &mut Runtime<Desk>) {
    for _ in 0..8 {
        let t = rt.clock + 0.25;
        rt.update(|d, tx| {
            d.poll(t, tx);
        });
        rt.frame(t);
    }
}

fn desktop(replica: Replica, lab: Option<bool>) -> (Replica, Runtime<Desk>) {
    window(replica, lab, SIZE, false)
}

/// A desktop with one terminal at `cwd` and no agents yet.
fn settled_desktop(cwd: &str) -> (Replica, Runtime<Desk>) {
    let (replica, mut rt) = desktop(server(), None);
    graph(&replica, cwd, &[]);
    settle(&mut rt);
    (replica, rt)
}

fn phone(replica: Replica, lab: Option<bool>) -> (Replica, Runtime<Desk>) {
    window(replica, lab, PHONE, true)
}

fn window(
    replica: Replica,
    lab: Option<bool>,
    size: (f32, f32),
    with_phone: bool,
) -> (Replica, Runtime<Desk>) {
    let mut desk = replica.window();
    if with_phone {
        desk = desk.with_phone(true);
    }
    replica.show(&mut desk);
    if let Some(on) = lab {
        desk.labs.flags.insert(OPENCODE_TIMELINE.to_owned(), on);
    }
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, size, Env::new(true, SCALE));
    rt.on_key = Some(Desk::key);
    settle(&mut rt);
    (replica, rt)
}

fn client(rt: &Runtime<Desk>) -> &phux_client_runtime::Client {
    rt.state
        .connection
        .client
        .as_ref()
        .expect("a connected client")
}

fn drain(rt: &Runtime<Desk>) -> Vec<FrameKind> {
    client(rt)
        .take_outbound()
        .iter()
        .map(|bytes| decode_one(bytes))
        .collect()
}

fn native_requests(frames: &[FrameKind]) -> Vec<(u32, phux_protocol::native_agent::NativeRequest)> {
    frames
        .iter()
        .filter_map(|frame| match frame {
            FrameKind::Command {
                request_id,
                command: Command::NativeAgent { request },
            } => Some((*request_id, request.clone().into_request())),
            _ => None,
        })
        .collect()
}

fn native_request(rt: &Runtime<Desk>) -> (u32, phux_protocol::native_agent::NativeRequest) {
    let frames = drain(rt);
    assert!(!text_input(&frames), "native action typed into a terminal");
    let mut requests = native_requests(&frames);
    assert_eq!(requests.len(), 1, "one native request");
    requests.remove(0)
}

fn text_input(frames: &[FrameKind]) -> bool {
    frames.iter().any(|frame| {
        matches!(
            frame,
            FrameKind::InputKey { .. }
                | FrameKind::InputPaste { .. }
                | FrameKind::Command {
                    command: Command::ApplyInput { .. },
                    ..
                }
        )
    })
}

fn catalog(available: bool) -> CommandResult {
    let catalog = NativeIntegrationCatalog {
        integrations: vec![NativeIntegration {
            integration: "opencode".into(),
            display_name: Some("OpenCode".into()),
            native_available: available,
            native_detail: None,
            auth_command: None,
        }],
    };
    CommandResult::OkWith(CommandValue::Json(serde_json::to_string(&catalog).unwrap()))
}

fn launched() -> SpawnedNativeAgent {
    SpawnedNativeAgent {
        parent: ResourceId::local(1),
        agent: ResourceId::local(AGENT),
        activation: "activation-launch".into(),
    }
}

fn reply(rt: &Runtime<Desk>, request_id: u32, result: CommandResult) {
    client(rt)
        .feed(FrameKind::CommandResult { request_id, result })
        .expect("the correlated reply");
}

/// The server's graph: the one terminal at `cwd` in session 1, and `agents`
/// as OpenCode sessions it lists beside it.
fn graph(replica: &Replica, cwd: &str, agents: &[(ResourceId, &str, &str)]) {
    let window = WindowId::new(1);
    let session = SessionId::new(1);
    let mut resources = vec![
        ResourceInfo::new(replica.terminal.clone(), window, 120, 40)
            .with_session(Some(session))
            .with_cwd(Some(cwd.to_owned())),
    ];
    resources.extend(agents.iter().map(|(id, provider, native)| {
        ResourceInfo::resource(id.clone(), ResourceKind::AgentSession)
            .with_session(Some(session))
            .with_title(Some("OpenCode session".to_owned()))
            .with_parent(Some(replica.terminal.clone()))
            .with_agent(Some(
                AgentFacet::new(*provider, "working").with_native_id(Some((*native).to_owned())),
            ))
    }));
    feed_graph(replica, resources);
}

fn feed_graph(replica: &Replica, resources: Vec<ResourceInfo>) {
    let window = WindowId::new(1);
    let session = SessionId::new(1);
    let snapshot = SessionSnapshot::new(session, window, replica.terminal.clone())
        .with_sessions(vec![SessionInfo::new(session, "budget")])
        .with_windows(vec![WindowInfo::new(window, session, "shell")])
        .with_resources(resources);
    let request = replica
        .client
        .with_control(ControlPlane::refresh_topology)
        .expect("a graph read");
    replica
        .client
        .feed(command_value(request, CommandValue::State(snapshot)))
        .expect("the graph");
}

/// Run New and answer the catalog with `available`, leaving the launch in
/// flight; returns the launch's request id after checking its exact target.
fn start_new(rt: &mut Runtime<Desk>, wanted: &str, available: bool) -> u32 {
    rt.update(|d, tx| {
        crate::features::palette_run(d, "opencode:new", tx);
    });
    expect_launch(rt, wanted, available)
}

fn expect_launch(rt: &mut Runtime<Desk>, wanted: &str, available: bool) -> u32 {
    settle(rt);
    assert_eq!(status(rt), Some("Checking OpenCode…"));
    let (request, native) = native_request(rt);
    assert_eq!(
        native,
        phux_protocol::native_agent::NativeRequest::ListIntegrations {}
    );
    reply(rt, request, catalog(available));
    settle(rt);
    let (request, native) = native_request(rt);
    let phux_protocol::native_agent::NativeRequest::LaunchIntegration {
        integration,
        session,
        cwd,
    } = native
    else {
        panic!("the catalog is followed by the exact launch");
    };
    assert_eq!(integration, "opencode");
    assert_eq!(session.as_bytes(), &KEY);
    assert_eq!(cwd, wanted);
    request
}

fn answer_launch(rt: &mut Runtime<Desk>, request: u32) {
    answer_launch_with(rt, request, &launched());
}

fn answer_launch_with(rt: &mut Runtime<Desk>, request: u32, spawned: &SpawnedNativeAgent) {
    reply(
        rt,
        request,
        CommandResult::OkWith(CommandValue::Json(serde_json::to_string(spawned).unwrap())),
    );
    settle(rt);
    // The receipt earns a graph read that can list the exact agent.
    let _ = drain(rt);
}

fn arrived_agent() -> (ResourceId, &'static str, &'static str) {
    (ResourceId::local(AGENT), "opencode", NATIVE)
}

fn status(rt: &Runtime<Desk>) -> Option<&'static str> {
    rt.state.features.opencode.launch.status.map(Status::words)
}

fn texts(rt: &Runtime<Desk>) -> String {
    rt.elements()
        .into_iter()
        .filter_map(|element| element.text)
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_desktop_palette_starts_and_opens_the_exact_launched_session() {
    let (replica, mut rt) = settled_desktop("/work/opencode");

    let items = crate::features::palette(&rt.state);
    let new = items
        .iter()
        .find(|item| item.target == crate::palette::Target::Feature("opencode:new".into()))
        .expect("New OpenCode session in the palette");
    assert_eq!(
        crate::palette::sections::section(new),
        crate::palette::sections::CREATE
    );
    assert!(
        new.detail.contains("budget") && new.detail.contains("/work/opencode"),
        "{}",
        new.detail
    );
    assert!(rt.find("opencode-launch-status").is_some(), "idle status");
    assert!(texts(&rt).contains("/work/opencode"), "the idle target");
    let request = start_new(&mut rt, "/work/opencode", true);
    answer_launch(&mut rt, request);
    graph(&replica, "/work/opencode", &[arrived_agent()]);
    settle(&mut rt);

    assert_eq!(rt.state.shown_resource(), Some(&ResourceId::local(AGENT)));
    assert_eq!(
        rt.state.features.opencode.active.as_deref(),
        Some(NATIVE),
        "the exact returned agent's conversation"
    );
    assert_eq!(
        rt.state
            .lab_choice(phux_config_core::labs::lab(OPENCODE_TIMELINE).expect("registered lab")),
        None,
        "launching a conversation must not write a preference"
    );
    assert!(!text_input(&drain(&rt)), "the launch types nowhere");
}

#[test]
fn the_phone_new_button_is_a_touch_target_and_opens_the_launch() {
    let replica = server();
    let (replica, mut rt) = phone(replica, None);
    graph(&replica, "/work/opencode", &[]);
    rt.update(|d, _| d.open_phone_sessions());
    settle(&mut rt);

    let (rect, _) = rt
        .presented("opencode-new-session")
        .expect("New OpenCode session on Sessions");
    assert!(rect[3] >= 44.0, "a whole touch target, got {}", rect[3]);
    let (terminal, _) = rt.presented("phone-session-new").expect("Terminal");
    assert!(terminal[0] + terminal[2] <= rect[0]);
    assert!((terminal[1] - rect[1]).abs() < 5.0);
    let at = rt.find("opencode-new-session").expect("the button");
    rt.pointer_down(at.0, at.1);
    rt.pointer_up(at.0, at.1);
    settle(&mut rt);
    let (request, native) = native_request(&rt);
    assert!(matches!(
        native,
        phux_protocol::native_agent::NativeRequest::ListIntegrations {}
    ));
    reply(&rt, request, catalog(true));
    settle(&mut rt);
    let (request, native) = native_request(&rt);
    assert!(matches!(
        native,
        phux_protocol::native_agent::NativeRequest::LaunchIntegration { .. }
    ));
    answer_launch(&mut rt, request);
    graph(&replica, "/work/opencode", &[arrived_agent()]);
    settle(&mut rt);

    assert_eq!(rt.state.shown_resource(), Some(&ResourceId::local(AGENT)));
    assert!(rt.state.phone.is_some());
    assert!(!text_input(&drain(&rt)), "a phone launch types nowhere");
}

#[test]
fn only_the_exact_agent_parent_session_and_native_id_open() {
    let (replica, mut rt) = settled_desktop("/work/opencode");
    let request = start_new(&mut rt, "/work/opencode", true);
    answer_launch(&mut rt, request);

    // An unrelated eligible OpenCode agent with the right parent is ignored.
    graph(
        &replica,
        "/work/opencode",
        &[(ResourceId::local(77), "opencode", "ses_unrelated")],
    );
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    assert_eq!(status(&rt), Some("Starting OpenCode…"));

    // The launched id with the wrong parent is ignored.
    let mut wrong = ResourceInfo::resource(ResourceId::local(AGENT), ResourceKind::AgentSession)
        .with_session(Some(SessionId::new(1)))
        .with_parent(Some(ResourceId::local(9)))
        .with_agent(Some(
            AgentFacet::new("opencode", "working").with_native_id(Some(NATIVE.to_owned())),
        ));
    wrong = wrong.with_title(Some("OpenCode session".to_owned()));
    let mut resources = vec![
        ResourceInfo::new(replica.terminal.clone(), WindowId::new(1), 120, 40)
            .with_session(Some(SessionId::new(1)))
            .with_cwd(Some("/work/opencode".to_owned())),
    ];
    resources.push(wrong);
    feed_graph(&replica, resources);
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));

    // The exact parent with no published native id is not ready.
    graph(
        &replica,
        "/work/opencode",
        &[(ResourceId::local(AGENT), "opencode", "")],
    );
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));

    // The exact agent and parent in another session is not this launch.
    let elsewhere = ResourceInfo::resource(ResourceId::local(AGENT), ResourceKind::AgentSession)
        .with_session(Some(SessionId::new(2)))
        .with_title(Some("OpenCode session".to_owned()))
        .with_parent(Some(replica.terminal.clone()))
        .with_agent(Some(
            AgentFacet::new("opencode", "working").with_native_id(Some(NATIVE.to_owned())),
        ));
    feed_graph(
        &replica,
        vec![
            ResourceInfo::new(replica.terminal.clone(), WindowId::new(1), 120, 40)
                .with_session(Some(SessionId::new(1)))
                .with_cwd(Some("/work/opencode".to_owned())),
            elsewhere,
        ],
    );
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));

    graph(&replica, "/work/opencode", &[arrived_agent()]);
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&ResourceId::local(AGENT)));
}

#[test]
fn the_agents_parent_terminal_chooses_the_folder() {
    let replica = server();
    let (replica, mut rt) = desktop(replica, Some(true));
    graph(&replica, "/work/parent", &[arrived_agent()]);
    settle(&mut rt);
    rt.update(|d, _| d.show(&ResourceId::local(AGENT), "budget"));
    settle(&mut rt);

    let request = start_new(&mut rt, "/work/parent", true);
    answer_launch(&mut rt, request);
    graph(&replica, "/work/parent", &[arrived_agent()]);
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&ResourceId::local(AGENT)));
}

#[test]
fn absent_folder_and_satellite_only_sessions_refuse_honestly() {
    for satellite in [false, true] {
        let replica = server();
        let (replica, mut rt) = desktop(replica, None);
        if satellite {
            feed_graph(
                &replica,
                vec![
                    ResourceInfo::new(ResourceId::satellite("box", 7), WindowId::new(1), 120, 40)
                        .with_session(Some(SessionId::new(1))),
                ],
            );
        } else {
            graph(&replica, "", &[]);
        }
        settle(&mut rt);
        rt.update(|d, tx| {
            crate::features::palette_run(d, "opencode:new", tx);
        });
        assert!(
            native_requests(&drain(&rt)).is_empty(),
            "nothing is sent without a folder"
        );
        assert_eq!(
            status(&rt),
            Some("Open a terminal on this computer first: OpenCode starts in its folder."),
            "satellite: {satellite}"
        );
    }
}

#[test]
fn resume_lists_once_by_default_and_opens_the_same_conversation() {
    let replica = server();
    let (replica, mut rt) = desktop(replica, None);
    graph(&replica, "/work/opencode", &[arrived_agent()]);
    settle(&mut rt);

    resume_from_palette(&mut rt);
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&ResourceId::local(AGENT)));
    assert_eq!(rt.state.features.opencode.active.as_deref(), Some(NATIVE));
    assert!(crate::features::palette(&rt.state).iter().all(|item| {
        !matches!(&item.target, crate::palette::Target::Feature(id) if id.starts_with("opencode:resume:"))
    }), "the addressable rows list it once the lab is on");
}

fn resume_from_palette(rt: &mut Runtime<Desk>) {
    use crate::palette::sections;

    rt.update(|d, _| {
        d.toggle_palette();
        d.palette_query = rune::TextEdit::new("opencode");
    });
    settle(rt);
    let hits = rt.state.palette_hits();
    let mut rows = hits.iter().filter(|hit| {
        matches!(&hit.item.target, crate::palette::Target::Terminal { id, .. } if *id == ResourceId::local(AGENT))
            || matches!(&hit.item.target, crate::palette::Target::Feature(id) if id.starts_with("opencode:resume:"))
    });
    let resume = &rows.next().expect("a Resume row").item;
    assert_eq!(sections::section(resume), sections::TERMINALS);
    assert_eq!(
        crate::palette::rank(vec![resume.clone()], "conversation").len(),
        1
    );
    assert!(resume.detail.contains("Resume OpenCode"));
    assert!(rows.next().is_none(), "one destination per conversation");
    rt.update(|d, tx| d.palette_run_target(resume.target.clone(), tx));
}

#[test]
fn a_reconnect_resumes_the_exact_same_conversation() {
    let replica = server();
    let (replica, mut rt) = phone(replica, Some(true));
    graph(&replica, "/work/opencode", &[arrived_agent()]);
    settle(&mut rt);
    assert_eq!(
        rt.state
            .addressable_of(&ResourceId::local(AGENT))
            .and_then(|a| a.agent)
            .and_then(|a| a.native_id),
        Some(NATIVE.to_owned())
    );

    replica.replace_server(1);
    graph(&replica, "/work/opencode", &[arrived_agent()]);
    rt.update(|d, _| d.open_phone_sessions());
    settle(&mut rt);
    let row = format!("phone-session-pane-{}", ResourceId::local(AGENT));
    let at = rt
        .find(&row)
        .expect("the conversation survives the reconnect");
    rt.pointer_down(at.0, at.1);
    rt.pointer_up(at.0, at.1);
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&ResourceId::local(AGENT)));
    assert_eq!(rt.state.features.opencode.active.as_deref(), Some(NATIVE));
    assert!(!text_input(&drain(&rt)), "resuming types nowhere");
}

#[test]
fn a_real_sink_would_see_terminal_input() {
    let replica = server();
    let (_replica, mut rt) = desktop(replica, None);
    rt.key(rune::KeyEvent {
        key: rune::Key::Text("x".into()),
        mods: rune::Mods::default(),
    });
    settle(&mut rt);
    assert!(
        text_input(&drain(&rt)),
        "the positive control proves the sink observes typed input"
    );
}

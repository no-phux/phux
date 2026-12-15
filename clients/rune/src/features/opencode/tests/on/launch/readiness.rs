//! Readiness is exact: the returned guardian must be a live local Terminal
//! in the same intended session, under the same durable key, before anything
//! opens. The single-flight action also looks held while it runs.

use phux_protocol::ids::SessionKey;
use phux_protocol::native_agent::SpawnedNativeAgent;

use super::*;

fn guardian_agent(parent: ResourceId, session: SessionId) -> ResourceInfo {
    ResourceInfo::resource(ResourceId::local(AGENT), ResourceKind::AgentSession)
        .with_session(Some(session))
        .with_title(Some("OpenCode session".to_owned()))
        .with_parent(Some(parent))
        .with_agent(Some(
            AgentFacet::new("opencode", "working").with_native_id(Some(NATIVE.to_owned())),
        ))
}

fn terminal(id: ResourceId, session: SessionId) -> ResourceInfo {
    ResourceInfo::new(id, WindowId::new(1), 120, 40).with_session(Some(session))
}

#[test]
fn an_orphan_or_wrong_session_guardian_never_opens() {
    let replica = server();
    let (replica, mut rt) = desktop(replica, None);
    graph(&replica, "/work/opencode", &[]);
    settle(&mut rt);
    let request = start_new(&mut rt, "/work/opencode", true);
    let orphan = SpawnedNativeAgent {
        parent: ResourceId::local(99),
        agent: ResourceId::local(AGENT),
        activation: "activation-launch".into(),
    };
    answer_launch_with(&mut rt, request, &orphan);

    // The agent names a guardian this server does not list at all.
    feed_graph(
        &replica,
        vec![
            terminal(replica.terminal.clone(), SessionId::new(1))
                .with_cwd(Some("/work/opencode".to_owned())),
            guardian_agent(ResourceId::local(99), SessionId::new(1)),
        ],
    );
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    assert_eq!(status(&rt), Some("Starting OpenCode…"));

    // A guardian in another session is not the intended one either.
    let replica = server();
    let (replica, mut rt) = desktop(replica, None);
    graph(&replica, "/work/opencode", &[]);
    settle(&mut rt);
    let request = start_new(&mut rt, "/work/opencode", true);
    let elsewhere = SpawnedNativeAgent {
        parent: ResourceId::local(2),
        agent: ResourceId::local(AGENT),
        activation: "activation-launch".into(),
    };
    answer_launch_with(&mut rt, request, &elsewhere);
    feed_graph(
        &replica,
        vec![
            terminal(replica.terminal.clone(), SessionId::new(1))
                .with_cwd(Some("/work/opencode".to_owned())),
            terminal(ResourceId::local(2), SessionId::new(2)),
            guardian_agent(ResourceId::local(2), SessionId::new(1)),
        ],
    );
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
}

#[test]
fn a_replaced_session_key_never_opens_the_listed_agent() {
    let replica = server();
    let (replica, mut rt) = desktop(replica, None);
    graph(&replica, "/work/opencode", &[arrived_agent()]);
    settle(&mut rt);
    assert_eq!(
        crate::features::opencode::launch::arrived(
            &rt.state,
            &launched(),
            1,
            SessionKey::new(KEY).unwrap()
        ),
        Some(ResourceId::local(AGENT)),
        "the exact key still names the session"
    );
    assert_eq!(
        crate::features::opencode::launch::arrived(
            &rt.state,
            &launched(),
            1,
            SessionKey::new([9; 16]).unwrap()
        ),
        None,
        "a replaced key never opens the listed agent"
    );
}

#[test]
fn the_action_looks_held_while_a_launch_runs() {
    let replica = server();
    let (replica, mut rt) = desktop(replica, None);
    graph(&replica, "/work/opencode", &[]);
    settle(&mut rt);
    assert!(
        crate::ui::element(&rt, "opencode-new-session").focusable,
        "enabled while idle"
    );
    let _ = start_new(&mut rt, "/work/opencode", true);
    settle(&mut rt);
    assert!(
        !crate::ui::element(&rt, "opencode-new-session").focusable,
        "held while the catalog is read"
    );
    let at = rt.find("opencode-new-session").expect("the held button");
    rt.pointer_down(at.0, at.1);
    rt.pointer_up(at.0, at.1);
    settle(&mut rt);
    assert!(
        native_requests(&drain(&rt)).is_empty(),
        "a second press starts nothing"
    );
}

#[test]
fn a_foreign_client_with_the_same_request_id_is_ignored() {
    let replica = server();
    let (replica, mut rt) = desktop(replica, None);
    graph(&replica, "/work/opencode", &[]);
    settle(&mut rt);
    let request = start_new(&mut rt, "/work/opencode", true);
    let before = status(&rt);
    let other = server();
    let result = CommandResult::OkWith(CommandValue::Json(
        serde_json::to_string(&launched()).unwrap(),
    ));
    assert!(
        !crate::features::command_result(&mut rt.state, other.client.as_ref(), request, &result),
        "a foreign client's receipt is not ours"
    );
    assert_eq!(status(&rt), before, "the active launch is untouched");

    // The original client still settles it.
    answer_launch(&mut rt, request);
    graph(&replica, "/work/opencode", &[arrived_agent()]);
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&ResourceId::local(AGENT)));
}

#[test]
fn a_fast_same_incarnation_reconnect_retires_before_the_window_observes() {
    let replica = server();
    let (replica, mut rt) = desktop(replica, None);
    graph(&replica, "/work/opencode", &[]);
    settle(&mut rt);
    let _ = start_new(&mut rt, "/work/opencode", true);
    let epoch = client(&rt).with_control(|control| control.connection_epoch());
    replica.replace_server(1);
    assert!(
        client(&rt).with_control(|control| control.connection_epoch()) > epoch,
        "the runtime reached a newer epoch before the window observed it"
    );
    rt.update(|d, _| {
        crate::features::before_poll(d);
    });
    assert_eq!(
        status(&rt),
        Some("OpenCode may have started. Check Sessions before trying again.")
    );
    assert!(
        native_requests(&drain(&rt)).is_empty(),
        "nothing is replayed"
    );
}

#[test]
fn a_machine_switch_or_optout_clears_a_stale_status() {
    let replica = server();
    let (replica, mut rt) = desktop(replica, None);
    graph(&replica, "/work/opencode", &[]);
    settle(&mut rt);
    rt.update(|d, tx| {
        crate::features::palette_run(d, "opencode:new", tx);
    });
    settle(&mut rt);
    let (request, _) = native_request(&rt);
    reply(&rt, request, catalog(false));
    settle(&mut rt);
    assert_eq!(
        status(&rt),
        Some("OpenCode isn't available on this computer.")
    );

    rt.update(|d, _| d.machines.current = Some("elsewhere".into()));
    rt.update(|d, _| {
        crate::features::before_poll(d);
    });
    assert_eq!(rt.state.features.opencode.launch.status, None);

    rt.update(|d, _| {
        d.labs.flags.insert(OPENCODE_TIMELINE.to_owned(), false);
    });
    settle(&mut rt);
    assert!(rt.find("opencode-new-session").is_none());
    assert!(rt.find("opencode-launch-status").is_none());
}

#[test]
fn a_missing_folder_clears_once_a_folder_is_known() {
    let replica = server();
    let (replica, mut rt) = desktop(replica, None);
    graph(&replica, "", &[]);
    settle(&mut rt);
    rt.update(|d, tx| {
        crate::features::palette_run(d, "opencode:new", tx);
    });
    settle(&mut rt);
    assert_eq!(
        status(&rt),
        Some("Open a terminal on this computer first: OpenCode starts in its folder.")
    );
    graph(&replica, "/work/opencode", &[]);
    settle(&mut rt);
    assert_eq!(status(&rt), None, "the resolved target replaces the hint");
    assert!(rt.find("opencode-launch-status").is_some());

    // Navigating away from the choice clears it even before a target exists.
    graph(&replica, "", &[]);
    settle(&mut rt);
    rt.update(|d, tx| {
        crate::features::palette_run(d, "opencode:new", tx);
    });
    settle(&mut rt);
    assert_eq!(
        status(&rt),
        Some("Open a terminal on this computer first: OpenCode starts in its folder.")
    );
    rt.update(|d, _| d.focus_pane(&replica.terminal));
    rt.update(|d, _| {
        crate::features::before_poll(d);
    });
    assert_eq!(status(&rt), None);
}

#[test]
fn a_phone_search_only_shows_the_action_when_it_asks_for_opencode() {
    let replica = server();
    let (replica, mut rt) = phone(replica, None);
    graph(&replica, "/work/opencode", &[]);
    rt.update(|d, _| d.open_phone_sessions());
    settle(&mut rt);
    rt.update(|d, _| {
        d.phone.as_mut().expect("a phone").query.text = "git".to_owned();
    });
    settle(&mut rt);
    assert!(
        rt.find("opencode-new-session").is_none(),
        "unrelated search"
    );
    assert!(rt.find("opencode-launch-status").is_none());

    rt.update(|d, _| {
        d.phone.as_mut().expect("a phone").query.text = "opencode".to_owned();
    });
    settle(&mut rt);
    assert!(rt.find("opencode-new-session").is_some());
    assert!(
        !texts(&rt).contains("companion enabled"),
        "the obsolete companion hint does not contradict New"
    );
}

#[test]
fn an_older_server_lists_resume_but_no_new() {
    let old = Replica::new(120, 40, 1);
    let (old, mut rt) = desktop(old, None);
    graph(&old, "/work/opencode", &[arrived_agent()]);
    settle(&mut rt);
    let items = crate::features::palette(&rt.state);
    assert!(
        !items.iter().any(|item| {
            item.target == crate::palette::Target::Feature("opencode:new".to_owned())
        })
    );
    resume_from_palette(&mut rt);
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&ResourceId::local(AGENT)));
}

#[test]
fn a_lost_catalog_reply_is_cancelled_not_a_refusal() {
    let replica = server();
    let (replica, mut rt) = desktop(replica, None);
    graph(&replica, "/work/opencode", &[]);
    settle(&mut rt);
    rt.update(|d, tx| {
        crate::features::palette_run(d, "opencode:new", tx);
    });
    settle(&mut rt);
    let (request, _) = native_request(&rt);
    reply(
        &rt,
        request,
        CommandResult::Error {
            code: ErrorCode::InputDeliveryUnknown,
            message: "the connection ended".into(),
        },
    );
    settle(&mut rt);
    assert_eq!(
        status(&rt),
        Some("OpenCode didn't start: the window changed connections.")
    );
}

fn status_line(status: &rune::ElementInfo) -> f32 {
    status
        .text_style
        .as_ref()
        .expect("status text style")
        .line_height
}

const DEEP: &str = "/home/developer/workspaces/example-company/native-opencode-client/review-fixtures/long-project-directory/nested-project/work";

#[test]
fn a_deep_cwd_compacts_neutrally_and_never_uses_the_local_home() {
    for (cwd, shown) in [
        ("/", "/"),
        ("/work", "/work"),
        ("/work/opencode", "/work/opencode"),
        (DEEP, "/…/work"),
        ("/home/developer/workspace/x", "/…/x"),
    ] {
        let compact = crate::features::opencode::launch::compact_cwd(cwd);
        assert_eq!(compact, shown, "{cwd}");
        assert!(!compact.contains('~'), "{cwd}");
    }
}

#[test]
fn a_deep_target_stays_compact_on_screen_full_in_ax_and_exact_on_the_wire() {
    let replica = server();
    let (replica, mut rt) = desktop(replica, None);
    graph(&replica, DEEP, &[]);
    settle(&mut rt);
    let status = crate::ui::element(&rt, "opencode-launch-status");
    let full = format!("{} · budget · {DEEP}", crate::machines::LOCAL);
    assert_eq!(status.description.as_deref(), Some(full.as_str()));
    let shown = status.text.as_deref().expect("the status words");
    assert!(shown.contains("/…/work"), "{shown}");
    assert!(!shown.contains("/Users"), "{shown}");
    assert!(status.rect[3] <= status_line(&status) + 1.0, "{status:?}");

    // The dispatch target is still the full executing-host path.
    let _ = start_new(&mut rt, DEEP, true);
}

#[test]
fn a_phone_deep_target_is_two_lines_with_a_body_size_touch_action() {
    let replica = server();
    let (replica, mut rt) = phone(replica, None);
    graph(&replica, DEEP, &[]);
    rt.update(|d, _| d.open_phone_sessions());
    settle(&mut rt);
    let status = crate::ui::element(&rt, "opencode-launch-status");
    let full = format!("{} · budget · {DEEP}", crate::machines::LOCAL);
    assert_eq!(status.description.as_deref(), Some(full.as_str()));
    let shown = status.text.as_deref().expect("the status words");
    assert!(shown.contains("/…/work"), "{shown}");
    assert!(
        status.rect[3] <= 2.0 * status_line(&status) + 2.0,
        "at most two lines: {status:?}"
    );
    let button = crate::ui::element(&rt, "opencode-new-session");
    assert!(button.rect[3] >= 44.0, "{button:?}");
    let list = crate::ui::element(&rt, "phone-session-list");
    assert!(list.rect[1] + list.rect[3] <= status.rect[1], "{status:?}");
    assert!(
        status.rect[1] + status.rect[3] <= button.rect[1],
        "{button:?}"
    );
    let label_h = (rt.elements().into_iter())
        .find(|element| element.text.as_deref() == Some("OpenCode"))
        .and_then(|element| element.text_size)
        .or(button.text_size)
        .map_or(0.0, |size| size[1]);
    let status_h = status.text_size.map_or(0.0, |size| size[1]);
    assert!(
        label_h > 0.0 && label_h >= status_h,
        "button {label_h} vs status {status_h}"
    );

    // The keyboard and the largest type keep the compact status and target.
    rt.update(|d, _| d.phone.as_mut().expect("a phone").keyboard = true);
    settle(&mut rt);
    let status = crate::ui::element(&rt, "opencode-launch-status");
    assert_eq!(status.description.as_deref(), Some(full.as_str()));
    assert!(
        status.rect[3] <= 2.0 * status_line(&status) + 2.0,
        "{status:?}"
    );

    rt.update(|d, _| {
        assert!(d.set_accessibility(false, "AccessibilityXXXL"));
    });
    settle(&mut rt);
    let status = crate::ui::element(&rt, "opencode-launch-status");
    assert_eq!(status.description.as_deref(), Some(full.as_str()));
    assert!(!status.text_cut, "wrapped, never clipped: {status:?}");
}

#[test]
fn native_creation_controls_share_one_dock_and_keep_their_accessible_names() {
    let (replica, mut rt) = phone(server(), None);
    graph(&replica, DEEP, &[arrived_agent()]);
    rt.update(|d, _| {
        d.native = Some(crate::mobile::Platform::test());
        d.open_phone_sessions();
    });
    settle(&mut rt);
    let controls = crate::mobile::controls(&rt);
    let buttons = controls.as_array().expect("native controls");
    for (id, title, label) in [
        ("phone-session-new", "Terminal", "New session"),
        ("opencode-new-session", "OpenCode", "New OpenCode session"),
    ] {
        let button = buttons
            .iter()
            .find(|c| c["id"] == id)
            .expect("glass action");
        assert_eq!(button["title"], title);
        assert_eq!(button["label"], label);
        assert_eq!(button["enabled"], true);
    }
    rt.update(|d, _| {
        assert!(d.set_accessibility(false, "AccessibilityXXXL"));
    });
    settle(&mut rt);
    let key = format!("phone-session-pane-{}", ResourceId::local(AGENT));
    let row = crate::ui::element(&rt, &key);
    let target = crate::ui::element(&rt, "opencode-launch-status");
    assert!(row.rect[1] + row.rect[3] <= target.rect[1]);
    assert!(row.visible[3] >= 44.0, "{row:?}");
}

#[test]
fn the_phone_launch_status_is_a_live_stop_with_its_full_path() {
    let replica = server();
    let (replica, mut rt) = phone(replica, None);
    graph(&replica, DEEP, &[]);
    rt.update(|d, _| d.open_phone_sessions());
    settle(&mut rt);
    let tree = rt.accessibility_json();
    let status = crate::ui::keyed(&tree, "opencode-launch-status")
        .expect("the launch status is in the phone tree");
    assert_eq!(status["role"].as_str(), Some("status"), "{status}");
    assert_eq!(status["key"].as_str(), Some("opencode-launch-status"));
    let live = status["states"].as_array().expect("live states");
    assert!(
        live.iter().any(|state| state == "live-polite"),
        "a polite live region: {status}"
    );
    assert!(
        status["name"]
            .as_str()
            .is_some_and(|name| !name.trim().is_empty()),
        "a reader hears its words: {status}"
    );
    let full = format!("{} · budget · {DEEP}", crate::machines::LOCAL);
    assert_eq!(status["description"].as_str(), Some(full.as_str()));
    let bounds = status["bounds"].as_array().expect("bounds");
    assert!(
        bounds[2].as_f64().is_some_and(|width| width > 1.0)
            && bounds[3].as_f64().is_some_and(|height| height > 1.0),
        "a reader can stop on it: {status}"
    );
}

#[test]
fn a_phone_unbroken_leaf_stays_inside_the_sheet() {
    let cwd = format!(
        "/home/developer/workspaces/example-company/{}",
        "a".repeat(200)
    );
    let replica = server();
    let (replica, mut rt) = phone(replica, None);
    graph(&replica, &cwd, &[]);
    rt.update(|d, _| d.open_phone_sessions());
    settle(&mut rt);
    let full = format!("{} · budget · {cwd}", crate::machines::LOCAL);
    let status = crate::ui::element(&rt, "opencode-launch-status");
    assert_eq!(status.description.as_deref(), Some(full.as_str()));
    assert!(
        status
            .text
            .as_deref()
            .is_some_and(|text| text.contains("/…/"))
    );
    assert!(!status.text_cut, "wraps anywhere: {status:?}");
    assert!(status.rect[2] <= 393.0, "{status:?}");

    rt.update(|d, _| d.phone.as_mut().expect("a phone").keyboard = true);
    settle(&mut rt);
    let status = crate::ui::element(&rt, "opencode-launch-status");
    assert!(!status.text_cut, "keyboard: {status:?}");
    assert!(status.rect[2] <= 393.0, "{status:?}");

    rt.update(|d, _| {
        assert!(d.set_accessibility(false, "AccessibilityXXXL"));
    });
    settle(&mut rt);
    let status = crate::ui::element(&rt, "opencode-launch-status");
    assert_eq!(status.description.as_deref(), Some(full.as_str()));
    assert!(!status.text_cut, "large text: {status:?}");
    assert!(status.rect[2] <= 393.0, "{status:?}");
}

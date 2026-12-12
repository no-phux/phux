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

//! A retained pane that a layout placed (ADR-0124 with ADR-0162 exit
//! policy): its exit keeps it in its window with its last screen, and a kill
//! takes it out.

use phux_protocol::ids::{OperationId, ResourceId, ResourceKey};
use phux_protocol::wire::frame::{
    ArrangementNode, Command, CommandResult, CommandValue, CreatePlacement, EntryTarget, ExecState,
    ExitPolicy, LaunchMode, LaunchSpec, OrgFilter, OrganizationPage, ResourceLifecycle,
};
use phux_protocol::wire::info::SessionSnapshot;
use phux_server::state::RetainPolicy;
use tokio::net::UnixStream;

use phux_server_testkit::command;

use crate::common::{demo, find, wait_for_state};

async fn organization(probe: &mut UnixStream, request_id: u32) -> OrganizationPage {
    let page = Command::GetOrganization {
        filter: OrgFilter::All,
        page_size: 0,
        cursor: None,
    };
    match command(probe, request_id, page).await {
        CommandResult::OkWith(CommandValue::OrganizationPage(page)) => *page,
        other => panic!("GET_ORGANIZATION failed: {other:?}"),
    }
}

/// Whether `key` is a leaf of any group of its session's arrangement.
async fn placed(probe: &mut UnixStream, request_id: u32, key: ResourceKey) -> bool {
    fn holds(node: &ArrangementNode, key: ResourceKey) -> bool {
        match node {
            ArrangementNode::Leaf(entry) => entry.target == EntryTarget::Member(key),
            ArrangementNode::Split { first, second, .. } => holds(first, key) || holds(second, key),
        }
    }
    let page = organization(probe, request_id).await;
    let Some(arrangement) = page
        .resources
        .iter()
        .find(|r| r.key == key)
        .and_then(|r| page.sessions.iter().find(|s| s.key == r.session))
        .and_then(|s| s.arrangement)
    else {
        return false;
    };
    let get = Command::ArrangementGet { arrangement };
    match command(probe, request_id + 1, get).await {
        CommandResult::OkWith(CommandValue::Arrangement(value)) => value
            .document
            .groups
            .iter()
            .any(|group| holds(&group.tree, key)),
        other => panic!("ARRANGEMENT_GET failed: {other:?}"),
    }
}

fn exited(snapshot: &SessionSnapshot, pane: &ResourceId) -> bool {
    find(snapshot, pane).is_some_and(|r| matches!(r.lifecycle, ResourceLifecycle::Exited))
}

/// Under `defaults.retain-on-exit`, a placed create (sent `on_exit = Remove`,
/// as `phux spawn --target` and a Rune tab send it) keeps its pane in the
/// layout as `Exited`, its last output readable, until a kill takes it out.
#[test]
fn a_placed_retained_pane_stays_in_its_window_until_killed() {
    phux_server_testkit::run_local(stays_until_killed(true, None));
}

/// A placed create that asks for retention (`phux spawn --target --retain=30`)
/// is kept the same way with the operator default off.
#[test]
fn a_placed_create_asking_for_retention_stays_in_its_window() {
    phux_server_testkit::run_local(stays_until_killed(false, Some(30)));
}

async fn stays_until_killed(by_default: bool, retain_secs: Option<u32>) {
    let (server, _owner) = demo(|cfg| {
        cfg.retain = RetainPolicy {
            by_default,
            ..RetainPolicy::default()
        };
    })
    .await;
    let mut probe = server.connect().await;
    let page = organization(&mut probe, 10).await;
    let session = page.sessions.iter().find(|s| s.name == "demo").unwrap().key;
    let launch = LaunchSpec::new(vec![
        "/bin/sh".into(),
        "-c".into(),
        "echo PLACED_MARK; exit 3".into(),
    ]);
    let create = Command::ResourceCreate {
        operation: OperationId::new([0x17; 16]).unwrap(),
        session,
        kind: phux_protocol::ids::ResourceKind::Terminal,
        launch: Some(Box::new(launch)),
        name: None,
        on_exit: ExitPolicy::Remove,
        launch_mode: LaunchMode::Immediate,
        placement: Some(Box::new(CreatePlacement::NewGroup)),
        retain_secs,
    };
    let CommandResult::OkWith(CommandValue::Committed(receipt)) =
        command(&mut probe, 11, create).await
    else {
        panic!("RESOURCE_CREATE failed");
    };
    let key = receipt.resource.unwrap();
    let terminal = receipt.target.unwrap().resource;

    let snapshot = wait_for_state(&mut probe, 1000, "the placed pane to exit", |s| {
        exited(s, &terminal)
    })
    .await;
    let exit = find(&snapshot, &terminal).and_then(|r| r.exit).unwrap();
    assert_eq!(exit.exit_status, Some(3));
    let screen = Command::GetScreen {
        terminal_id: terminal.clone(),
        request_scrollback: None,
        cells: false,
        format: 0,
    };
    let screen = command(&mut probe, 20, screen).await;
    assert!(format!("{screen:?}").contains("PLACED_MARK"), "{screen:?}");
    let record = organization(&mut probe, 21)
        .await
        .resources
        .into_iter()
        .find(|r| r.key == key)
        .expect("the record stays");
    assert_eq!(
        record.live.as_ref(),
        Some(&terminal),
        "its live handle stays"
    );
    assert_eq!(
        record.activation.map(|a| a.state),
        Some(ExecState::Completed)
    );
    assert!(placed(&mut probe, 30, key).await, "it stays in its window");

    let kill = phux_server_testkit::kill(terminal.clone());
    assert_eq!(command(&mut probe, 40, kill).await, CommandResult::Ok);
    wait_for_state(&mut probe, 2000, "the purge", |s| {
        find(s, &terminal).is_none()
    })
    .await;
    assert!(!placed(&mut probe, 50, key).await, "a kill takes it out");
    server.stop().await;
}

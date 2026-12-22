use phux_protocol::caps::{ServerFeatureExt2Set, ServerFeatureExtSet};
use phux_protocol::wire::frame::{
    CreatePlacement, ExecState, ExitPolicy, LaunchMode, LaunchSpec, OrgFilter, SessionLifetime,
};

use super::*;
use crate::testkit::{OrgFixture, ScriptSpec};
use phux_protocol::ResourceId;
use phux_protocol::ids::{ResourceKey, ResourceKind, SessionId, SessionKey};

fn assert_send<T: Send>(_: &T) {}

/// The MCP server runs these on a multi-threaded runtime: every
/// organization future must be `Send`. Compiled, never called.
#[allow(dead_code, reason = "a compile-time check")]
fn organization_futures_are_send(conn: &mut Connection, key: ResourceKey, to: SessionKey) {
    assert_send(&remove_resource(conn, key));
    assert_send(&move_many(conn, &[], to));
    assert_send(&restore(conn, None));
    assert_send(&crate::kill::kill_session(conn, to, "work"));
    assert_send(&crate::pane_move::move_pane(
        conn,
        ResourceId::local(1),
        ResourceId::local(2),
        crate::layout::SplitDir::Horizontal,
        0.5,
    ));
    assert_send(&crate::session::rename_checked(
        conn,
        "a",
        "b",
        &mut Vec::new(),
    ));
    assert_send(
        &crate::layout_ops::LayoutOps::new(conn, SessionId::new(1), 1).mutate(
            crate::layout_ops::LayoutMutation::Close {
                target: ResourceId::local(1),
            },
        ),
    );
}

fn org_spec(fixture: OrgFixture) -> ScriptSpec {
    ScriptSpec::new()
        .server_features_ext(ServerFeatureExtSet::with(&[ServerFeatureExt::Organization]))
        .organization(fixture)
}

async fn connect(
    spec: ScriptSpec,
) -> (
    Connection,
    tokio::task::JoinHandle<Vec<phux_protocol::wire::frame::FrameKind>>,
    tempfile::TempDir,
) {
    let (dir, conn, server) = crate::testkit::connect_one(spec).await;
    (conn, server, dir)
}

#[tokio::test]
async fn process_and_retained_creates_refuse_before_sending_without_support()
-> Result<(), Box<dyn std::error::Error>> {
    let spec = org_spec(OrgFixture::new()).server_features_ext2(ServerFeatureExt2Set::with(&[
        ServerFeatureExt2::SessionEnsure,
    ]));
    let (mut conn, server, _dir) = connect(spec).await;
    let command = Command::ResourceCreate {
        operation: mint_operation(),
        session: SessionKey::new([8; 16]).ok_or("invalid session key")?,
        kind: ResourceKind::Process,
        launch: Some(Box::new(
            LaunchSpec::new(vec!["/bin/true".into()]).with_cwd(Some("/".into())),
        )),
        name: None,
        on_exit: ExitPolicy::Retain,
        launch_mode: LaunchMode::Immediate,
        placement: None,
        retain_secs: None,
    };
    assert!(matches!(
        request(&mut conn, 1, command).await,
        Err(OrgError::Unsupported)
    ));
    let stop = Command::ProcessStop {
        operation: mint_operation(),
        resource: ResourceKey::new([9; 16]).ok_or("invalid resource key")?,
        activation: phux_protocol::ids::ActivationId::new(1),
        instance: phux_protocol::ids::ServerInstance::new([1; 16]),
    };
    assert!(matches!(
        request(&mut conn, 2, stop).await,
        Err(OrgError::Unsupported)
    ));
    // Without CREATE_RETAIN an older server would skip the field.
    let retained = Command::ResourceCreate {
        operation: mint_operation(),
        session: SessionKey::new([8; 16]).ok_or("invalid session key")?,
        kind: ResourceKind::Terminal,
        launch: None,
        name: None,
        on_exit: ExitPolicy::Retain,
        launch_mode: LaunchMode::Immediate,
        placement: None,
        retain_secs: Some(30),
    };
    assert!(matches!(
        request(&mut conn, 3, retained).await,
        Err(OrgError::Unsupported)
    ));
    drop(conn);
    assert!(
        !server
            .await?
            .iter()
            .any(|frame| matches!(frame, phux_protocol::wire::frame::FrameKind::Command { .. }))
    );
    Ok(())
}

#[tokio::test]
async fn process_stop_checks_authority_before_sending_the_original_pin()
-> Result<(), Box<dyn std::error::Error>> {
    use phux_protocol::wire::frame::FrameKind;

    let fixture = OrgFixture::new();
    let authority = fixture.inventory().authority;
    let spec = org_spec(fixture)
        .server_features_ext2(ServerFeatureExt2Set::with(&[ServerFeatureExt2::Process]));
    let (mut conn, server, _dir) = connect(spec).await;
    let resource = ResourceKey::new([9; 16]).ok_or("invalid resource key")?;
    let operation = mint_operation();
    let mut pin = phux_protocol::api::ExecutionRef {
        authority: phux_protocol::ids::AuthorityId::new([2; 16])
            .ok_or("invalid authority")?
            .to_string(),
        resource: resource.to_string(),
        activation: 7,
        instance: phux_protocol::ids::hex16(&[3; 16]),
    };
    let error = crate::process::stop(&mut conn, &operation.to_hex(), &pin)
        .await
        .err()
        .ok_or("stop accepted a mismatched authority")?;
    assert!(error.contains("expected authority"));
    pin.authority = authority.to_string();
    // The fixture has no such execution. The server must receive the exact
    // pin to distinguish a missing execution from a retained replay.
    assert!(
        crate::process::stop(&mut conn, &operation.to_hex(), &pin)
            .await
            .is_err()
    );
    drop(conn);
    let commands: Vec<_> = server
        .await?
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::Command { command, .. } => Some(command),
            _ => None,
        })
        .collect();
    assert!(matches!(commands.as_slice(), [
        Command::GetOrganization { filter: OrgFilter::Resource(first), .. },
        Command::GetOrganization { filter: OrgFilter::Resource(second), .. },
        Command::ProcessStop { operation: sent, resource: key, activation, instance },
    ] if *first == resource && *second == resource && *sent == operation
        && *key == resource && activation.get() == 7 && instance.as_bytes() == &[3; 16]));
    Ok(())
}

#[tokio::test]
async fn create_resource_retains_processes_and_removes_terminals_on_exit()
-> Result<(), Box<dyn std::error::Error>> {
    for (kind, features, policy) in [
        (
            ResourceKind::Process,
            ServerFeatureExt2Set::with(&[ServerFeatureExt2::Process]),
            ExitPolicy::Retain,
        ),
        (
            ResourceKind::Terminal,
            ServerFeatureExt2Set::with(&[]),
            ExitPolicy::Remove,
        ),
    ] {
        let mut fixture = OrgFixture::new();
        let session = fixture.session("work", SessionLifetime::Persistent);
        let (mut conn, server, _dir) =
            connect(org_spec(fixture).server_features_ext2(features)).await;
        create_resource(
            &mut conn,
            session,
            kind,
            Some(LaunchSpec::new(vec!["/bin/true".into()]).with_cwd(Some("/".into()))),
            LaunchMode::Immediate,
        )
        .await?;
        drop(conn);
        let seen = server.await?;
        assert!(seen.iter().any(|frame| matches!(
            frame,
            phux_protocol::wire::frame::FrameKind::Command {
                command: Command::ResourceCreate { kind: sent, on_exit, .. },
                ..
            } if *sent == kind && *on_exit == policy
        )));
    }
    Ok(())
}

#[tokio::test]
async fn placed_create_refuses_before_sending_to_an_older_organization_server() {
    let (mut conn, server, _dir) = connect(org_spec(OrgFixture::new())).await;
    let command = Command::ResourceCreate {
        operation: mint_operation(),
        session: SessionKey::new([8; 16]).unwrap(),
        kind: ResourceKind::Terminal,
        launch: None,
        name: None,
        on_exit: ExitPolicy::Retain,
        launch_mode: LaunchMode::Immediate,
        placement: Some(Box::new(CreatePlacement::NewGroup)),
        retain_secs: None,
    };
    assert!(matches!(
        commit(&mut conn, 1, command).await,
        Err(OrgError::Unsupported)
    ));
    assert!(matches!(
        crate::terminal::describe(&mut conn).await,
        Err(OrgError::Unsupported)
    ));
    drop(conn);
    let seen = server.await.unwrap();
    assert!(
        !seen
            .iter()
            .any(|frame| matches!(frame, phux_protocol::wire::frame::FrameKind::Command { .. }))
    );
}

#[tokio::test]
async fn fetch_reads_every_page_and_resolves_key_prefixes() {
    let mut fixture = OrgFixture::new().page_size(1);
    let work = fixture.session("work", SessionLifetime::Persistent);
    let a = fixture.resource(work, Some(ExecState::Running));
    let _b = fixture.resource(work, Some(ExecState::Completed));
    let (mut conn, server, _dir) = connect(org_spec(fixture)).await;
    let view = fetch(&mut conn, OrgFilter::All, 1).await.unwrap();
    assert_eq!(view.sessions.len(), 1);
    assert_eq!(view.resources.len(), 2);
    assert_eq!(view.members(&work).count(), 2);
    let text = a.to_string();
    assert!(matches!(
        view.resolve_key_prefix(&format!("^{}", &text[..8])).unwrap(),
        KeyMatch::Resource(record) if record.key == a
    ));
    assert!(matches!(
        view.resolve_key_prefix("^ab"),
        Err(OrgError::NotFound(_))
    ));
    drop(conn);
    let seen = server.await.unwrap();
    let pages = seen
        .iter()
        .filter(|f| {
            matches!(
                f,
                phux_protocol::wire::frame::FrameKind::Command {
                    command: Command::GetOrganization { .. },
                    ..
                }
            )
        })
        .count();
    assert_eq!(pages, 3, "one page per record: {seen:?}");
}

#[tokio::test]
async fn a_conflict_is_retried_against_fresh_revisions() {
    let mut fixture = OrgFixture::new();
    let work = fixture.session("work", SessionLifetime::Persistent);
    let gone = fixture.resource(work, Some(ExecState::Completed));
    let fixture = fixture.inject_conflicts(2);
    let (mut conn, server, _dir) = connect(org_spec(fixture)).await;
    relaunch(&mut conn, gone).await.unwrap();
    drop(conn);
    let seen = server.await.unwrap();
    let removes = seen
        .iter()
        .filter(|f| {
            matches!(
                f,
                phux_protocol::wire::frame::FrameKind::Command {
                    command: Command::ResourceRelaunch { .. },
                    ..
                }
            )
        })
        .count();
    assert_eq!(removes, 3, "two conflicts, then the commit");
}

/// A miss on a session whose panes a restart ended names the restore; a
/// session with nothing to restore, or a pane id, is an ordinary miss.
#[tokio::test]
async fn a_session_waiting_for_restore_is_named_on_a_miss() {
    use crate::selector::Selector;
    let mut fixture = OrgFixture::new();
    let w3 = fixture.session("w3", SessionLifetime::Persistent);
    let live = fixture.session("live", SessionLifetime::Persistent);
    fixture.ended_by_restart(w3);
    fixture.resource(live, Some(ExecState::Running));
    let (mut conn, _server, _dir) = connect(org_spec(fixture)).await;
    let view = fetch(&mut conn, OrgFilter::All, 1).await.unwrap();
    let waiting = |target: &str| {
        view.awaiting_restore(&crate::selector::parse(target).unwrap())
            .map(str::to_owned)
    };
    assert_eq!(waiting("w3"), Some("w3".to_owned()));
    assert_eq!(waiting("w3:0.1"), Some("w3".to_owned()));
    assert_eq!(waiting("live"), None);
    assert_eq!(waiting("nope"), None);
    assert_eq!(view.awaiting_restore(&Selector::ResourceId(1)), None);
}

/// A miss on a listed session with nothing running names the session and,
/// when it kept one, the stopped pane `phux relaunch` can start; a session
/// with a live pane, or a pane id, is an ordinary miss.
#[tokio::test]
async fn a_listed_session_with_nothing_running_is_named_on_a_miss()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::selector::Selector;
    let mut fixture = OrgFixture::new();
    fixture.session("deadp", SessionLifetime::Persistent);
    let failed = fixture.session("nocwd", SessionLifetime::Persistent);
    let exited = fixture.session("done", SessionLifetime::Persistent);
    let live = fixture.session("live", SessionLifetime::Persistent);
    let failed_pane = fixture.resource(failed, Some(ExecState::Failed));
    fixture.resource(exited, Some(ExecState::Completed));
    fixture.resource(live, Some(ExecState::Running));
    let (mut conn, _server, _dir) = connect(org_spec(fixture)).await;
    let view = fetch(&mut conn, OrgFilter::All, 1).await?;
    let stopped = |target: &str| {
        let selector = crate::selector::parse(target).ok()?;
        view.stopped_session(&selector)
            .map(|(session, pane)| (session.to_owned(), pane))
    };
    assert_eq!(stopped("deadp"), Some(("deadp".to_owned(), None)));
    let (session, pane) = stopped("nocwd:0.0").ok_or("nocwd is listed")?;
    assert_eq!(session, "nocwd");
    let pane = pane.ok_or("nocwd kept its failed pane")?;
    assert!(pane.failed);
    assert_eq!(
        pane.key,
        KeyNames::of_inventory(&view).display(*failed_pane.as_bytes())
    );
    let done = stopped("done")
        .and_then(|(_, pane)| pane)
        .ok_or("done kept its pane")?;
    assert!(!done.failed);
    assert_eq!(stopped("live"), None);
    assert_eq!(stopped("nope"), None);
    assert_eq!(view.stopped_session(&Selector::ResourceId(1)), None);
    Ok(())
}

#[tokio::test]
async fn a_deferred_create_is_dormant_until_restore_starts_it() {
    let mut fixture = OrgFixture::new();
    let work = fixture.session("work", SessionLifetime::Persistent);
    let (mut conn, server, _dir) = connect(org_spec(fixture)).await;
    let committed = create_resource(
        &mut conn,
        work,
        ResourceKind::Terminal,
        Some(LaunchSpec::new(vec!["sh".to_owned()])),
        LaunchMode::Deferred,
    )
    .await
    .unwrap();
    let key = committed.resource.expect("a record was created");
    assert!(committed.target.is_none(), "nothing launched");
    let view = fetch(&mut conn, OrgFilter::All, 1).await.unwrap();
    assert!(view.resource(&key).unwrap().activation.is_none());
    let restorable: Vec<ResourceKey> = view
        .restorable(Some(&work))
        .into_iter()
        .map(|record| record.key)
        .collect();
    assert_eq!(restorable, vec![key]);
    let restored = restore(&mut conn, Some(work)).await.unwrap();
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].0, key);
    assert!(restored[0].1.is_ok());
    drop(conn);
    let seen = server.await.unwrap();
    assert!(
        seen.iter().any(|f| matches!(
            f,
            phux_protocol::wire::frame::FrameKind::Command {
                command: Command::ResourceCreate {
                    launch_mode: LaunchMode::Deferred,
                    ..
                },
                ..
            }
        )),
        "{seen:?}"
    );
}

#[tokio::test]
async fn rm_relaunch_restore_move_bulk_undo_and_inbox() {
    let mut fixture = OrgFixture::new();
    let work = fixture.session("work", SessionLifetime::Persistent);
    let play = fixture.session("play", SessionLifetime::Persistent);
    let empty = fixture.session("empty", SessionLifetime::Persistent);
    let inbox = fixture.inbox_session("inbox");
    let running = fixture.resource(work, Some(ExecState::Running));
    let restarted = fixture.ended_by_restart(work);
    let done = fixture.resource(work, Some(ExecState::Completed));
    let spare = fixture.resource(inbox, None);
    let (mut conn, server, _dir) = connect(org_spec(fixture)).await;

    assert!(matches!(
        remove_resource(&mut conn, running).await,
        Err(OrgError::Refused(Refusal::InvalidArgument { .. }))
    ));
    remove_resource(&mut conn, done).await.unwrap();
    delete_session(&mut conn, empty).await.unwrap();
    assert!(matches!(
        delete_session(&mut conn, work).await,
        Err(OrgError::Refused(Refusal::NotEmpty { .. }))
    ));
    let restored = restore(&mut conn, Some(work)).await.unwrap();
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].0, restarted);
    assert!(restored[0].1.is_ok());

    let moved = move_resource(&mut conn, running, play).await.unwrap();
    let back = undo(&mut conn, &moved).await.unwrap();
    assert_ne!(back.operation, moved.operation);
    let chunks = move_many(&mut conn, &[running, restarted], play)
        .await
        .unwrap();
    assert_eq!(chunks.len(), 1);
    assert!(chunks[0].result.is_ok());
    let view = fetch(&mut conn, OrgFilter::Session(play), 1).await.unwrap();
    assert_eq!(view.members(&play).count(), 2);

    inbox_resolve(&mut conn, inbox).await.unwrap();
    let _ = spare;
    drop(conn);
    server.await.unwrap();
}

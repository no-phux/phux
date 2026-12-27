use phux_protocol::caps::{ServerFeatureExt2Set, ServerFeatureExtSet};
use phux_protocol::wire::frame::{
    CreatePlacement, ExecState, ExitPolicy, LaunchMode, LaunchSpec, OrgFilter, SessionLifetime,
};

use super::*;
use crate::testkit::{OrgFixture, ScriptSpec};
use phux_protocol::ids::{ResourceKey, ResourceKind, SessionKey};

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

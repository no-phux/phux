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

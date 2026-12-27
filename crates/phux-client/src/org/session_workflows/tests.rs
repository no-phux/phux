use super::*;
use crate::org::mint_operation;
use crate::testkit::{OrgFixture, ScriptSpec, serve_one};
use phux_protocol::caps::{
    ServerFeatureExt, ServerFeatureExt2, ServerFeatureExt2Set, ServerFeatureExtSet,
};
use phux_protocol::wire::frame::{CommandResult, FrameKind, Refusal};

fn spec(fixture: OrgFixture, ensure: bool) -> ScriptSpec {
    let ext2 = if ensure {
        ServerFeatureExt2Set::all()
    } else {
        ServerFeatureExt2Set::with(&[ServerFeatureExt2::ArchivedLaunchAdmission])
    };
    ScriptSpec::new()
        .organization(fixture)
        .server_features_ext(ServerFeatureExtSet::with(&[ServerFeatureExt::Organization]))
        .server_features_ext2(ext2)
}

#[tokio::test]
async fn unsupported_ensure_accepts_no_work_and_unreadable_receipt_retains_original_operation() {
    for supported in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let input = spec(OrgFixture::new(), supported).mutation_reply(CommandResult::Ok);
        let (socket, server) = serve_one(root.path(), input);
        let mut conn = Connection::connect(&socket).await.unwrap();
        let operation = mint_operation();
        let result = ensure_session(
            &mut conn,
            operation,
            "new".into(),
            SessionLifetime::Persistent,
            None,
            Vec::new(),
        )
        .await;
        if supported {
            assert!(
                matches!(result, Err(OrgError::OutcomeUnknown { operation: Some(actual) }) if actual == operation)
            );
        } else {
            assert!(matches!(result, Err(OrgError::Unsupported)));
        }
        drop(conn);
        let frames = server.await.unwrap();
        let mutations: Vec<_> = frames
            .iter()
            .filter_map(|frame| match frame {
                FrameKind::Command { command, .. } if command.idempotency_key().is_some() => {
                    Some(command)
                }
                _ => None,
            })
            .collect();
        assert_eq!(mutations.len(), usize::from(supported));
        assert!(mutations.iter().all(|command| matches!(command, Command::SessionEnsure { operation: actual, .. } if *actual == operation)));
    }
}

#[tokio::test]
async fn ensure_applies_attributes_only_on_create_and_receipt_retry_binds_exact_payload() {
    let root = tempfile::tempdir().unwrap();
    let (socket, server) = serve_one(root.path(), spec(OrgFixture::new(), true));
    let mut conn = Connection::connect(&socket).await.unwrap();
    let operation = mint_operation();
    let attrs = vec![("purpose".into(), "original".into())];
    let created = ensure_session(
        &mut conn,
        operation,
        "work".into(),
        SessionLifetime::Persistent,
        None,
        attrs.clone(),
    )
    .await
    .unwrap();
    let session = created.session.unwrap();
    let existing = ensure_session(
        &mut conn,
        mint_operation(),
        "work".into(),
        SessionLifetime::Persistent,
        None,
        vec![("purpose".into(), "replacement".into())],
    )
    .await
    .unwrap();
    assert_eq!(existing.ensured_created, Some(false));
    let inventory = fetch(&mut conn, OrgFilter::Session(session), 102)
        .await
        .unwrap();
    assert_eq!(inventory.session(&session).unwrap().attrs, attrs);
    assert!(matches!(
        ensure_session(
            &mut conn,
            operation,
            "work".into(),
            SessionLifetime::Persistent,
            None,
            vec![("purpose".into(), "changed retry".into())]
        )
        .await,
        Err(OrgError::Refused(Refusal::DuplicateOperation))
    ));
    drop(conn);
    server.await.unwrap();
}

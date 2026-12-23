use super::super::*;
use crate::org_store::{OrgStore as _, SqliteOrgStore};

#[tokio::test(flavor = "current_thread")]
async fn handle_free_process_blocks_upgrade_until_exit() -> Result<(), String> {
    let state = SharedState::new();
    let token = state.with_mut(|s| {
        let session = s.seed_empty_session("jobs").ok_or("missing jobs session")?;
        let commit = s
            .commit_system(phux_core::Op::ResourceCreate {
                session: s.registry().session_key(session),
                placement: None,
                resource: phux_core::NewResource {
                    kind: phux_core::ResourceKind::Process,
                    name: None,
                    launch: Some(phux_core::LaunchSpec::Process(phux_core::ProcessLaunch {
                        argv: vec!["true".to_owned()],
                        cwd: None,
                        env: Vec::new(),
                    })),
                    on_exit: phux_core::ExitPolicy::Retain,
                    parent: None,
                    launch_mode: phux_core::LaunchMode::Immediate,
                },
            })
            .map_err(|err| format!("process creation failed: {err:?}"))?;
        let (_, id) = commit.handles.resources_added[0];
        assert!(s.resources().handle(id).is_none());
        s.activation_token(id)
            .ok_or_else(|| String::from("missing activation token"))
    })?;
    assert!(matches!(
        prepare_upgrade_inner(&state).await,
        Err(UpgradeError::ActiveProcess)
    ));
    state.with_mut(|s| s.activation_started(token, None));
    assert!(matches!(
        validate_upgrade_org(&state),
        Err(UpgradeError::ActiveProcess)
    ));
    state.with_mut(|s| s.activation_ended(token, phux_core::ExitOutcome::exited(0), false));
    validate_upgrade_org(&state).map_err(|err| format!("upgrade after exit failed: {err:?}"))
}

/// The live tree is valid but a different connection has removed its stored
/// member. The candidate's blob-only probe used to miss this fatal resume.
#[tokio::test(flavor = "current_thread")]
async fn invalid_saved_membership_refuses_upgrade_before_touching_live_resources() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v1.sqlite3");
    let state = SharedState::new();
    let (_, terminal) = state.with_mut(|s| s.seed_session("kept"));
    let before = state.with(|s| s.org().clone());
    {
        let mut store = SqliteOrgStore::open(&path).unwrap();
        store.import(&before).unwrap();
    }
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute("DELETE FROM resources", []).unwrap();
    drop(db);
    // Open after the external write: this proves invariant validation, not
    // just detection of a commit through a second connection.
    state.with_mut(|s| {
        s.set_org_store(Box::new(SqliteOrgStore::open(&path).unwrap()));
    });
    let result = prepare_upgrade_inner(&state).await;
    assert!(
        matches!(result, Err(UpgradeError::Validation(ref why)) if why.contains("does not point back"))
    );
    state.with(|s| {
        assert_eq!(s.org(), &before);
        assert!(s.registry().record(terminal).is_some());
    });
    let stored = SqliteOrgStore::open(&path)
        .unwrap()
        .load()
        .unwrap()
        .unwrap();
    assert!(
        stored.resources.is_empty(),
        "preflight must not repair or relaunch"
    );
    assert_eq!(stored.sessions.len(), before.sessions().count());
}

#[tokio::test(flavor = "current_thread")]
async fn a_second_writer_refuses_upgrade_even_when_the_blob_is_valid() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v1.sqlite3");
    let state = SharedState::new();
    state.with_mut(|s| {
        s.set_org_store(Box::new(SqliteOrgStore::open(&path).unwrap()));
        s.persist_first_start().unwrap();
    });
    let mut other = SqliteOrgStore::open(&path).unwrap();
    other
        .commit(&phux_core::Transition::default(), 1, phux_core::Stamp(1))
        .unwrap();
    assert!(matches!(
        prepare_upgrade_inner(&state).await,
        Err(UpgradeError::Validation(why)) if why.contains("another connection")
    ));
}

#[tokio::test(flavor = "current_thread")]
async fn an_external_commit_after_preparation_refuses_exec_and_lifts_the_cut() {
    use super::support::*;
    crate::runtime::test_support::local(async {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v1.sqlite3");
        let state = SharedState::new();
        let (_, _, append) = state.with_mut(old_image_with_agent_sessions);
        state.with_mut(|s| {
            let mut store = SqliteOrgStore::open(&path).unwrap();
            store.import(s.org()).unwrap();
            s.set_org_store(Box::new(store));
        });
        let (_, seal) = capture_blob(&state).await;
        let (plan, listener, flags) = unexecutable_plan(&state, seal);
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute("DELETE FROM resources", []).unwrap();
        let error = plan.exec(&state).await;
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("another connection"));
        assert_eq!(fd_flags(listener.as_raw_fd()), flags);
        let accepted = append_records(&append, "{\"type\":\"stop\"}").await;
        assert_eq!(
            accepted.first_seq, 1,
            "refused exec must resume the live producer"
        );
    })
    .await;
}

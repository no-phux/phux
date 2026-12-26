//! Server-generated arrangements must satisfy the same bounds as wire writes.
use super::*;
use phux_core::{CreatePlacement, Reply, SplitDir};

type Tested<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn create(
    state: &mut ServerState,
    session: phux_core::SessionKey,
    placement: CreatePlacement,
) -> Result<OrgCommit, Refusal> {
    let launch = LaunchSpec::Terminal(TerminalLaunch::default());
    state.commit_system(Op::ResourceCreate {
        session: Some(session),
        placement: Some(placement),
        resource: NewResource {
            kind: launch.kind(),
            name: None,
            launch: Some(launch),
            on_exit: ExitPolicy::Retain,
            parent: None,
            launch_mode: phux_core::LaunchMode::Immediate,
        },
    })
}
fn arrangement_of(
    state: &ServerState,
    session: phux_core::SessionKey,
) -> Tested<phux_core::ArrangementKey> {
    let session = state.org().session(&session).ok_or("the session")?;
    Ok(session.arrangement.ok_or("its arrangement")?)
}
fn created(
    state: &mut ServerState,
    session: phux_core::SessionKey,
    placement: CreatePlacement,
) -> Tested<OrgCommit> {
    create(state, session, placement).map_err(|refusal| format!("{refusal:?}").into())
}
fn destination(state: &mut ServerState) -> Tested<phux_core::SessionKey> {
    let session = state.seed_empty_session("bounds").ok_or("a new session")?;
    let key = state.registry().session_key(session);
    Ok(key.ok_or("its key")?)
}
/// Create `session`'s first entry and name the split placed beside it.
fn beside_first(
    state: &mut ServerState,
    session: phux_core::SessionKey,
) -> Tested<CreatePlacement> {
    let first = created(state, session, CreatePlacement::NewGroup)?;
    let Reply::Ok { created, .. } = first.applied.reply else {
        panic!("created")
    };
    let resource = created.resource.ok_or("a resource")?;
    let record = state.org().resource(&resource).ok_or("its record")?;
    let instance = record.activation.as_ref().ok_or("it runs")?.instance;
    Ok(CreatePlacement::Beside {
        entry: created.entry.ok_or("an entry")?,
        resource,
        instance,
        activation: phux_core::ActivationId::FIRST,
        dir: SplitDir::Horizontal,
        ratio: 0.5,
    })
}
#[test]
fn incremental_splits_refuse_depth_overflow_before_store_or_effects() -> Tested {
    let mut state = ServerState::new();
    let session = destination(&mut state)?;
    let beside = beside_first(&mut state, session)?;
    for _ in 0..63 {
        created(&mut state, session, beside.clone())?;
    }
    let before = state.org().clone();
    assert!(matches!(
        create(&mut state, session, beside),
        Err(Refusal::InvalidArgument {
            field: "arrangement",
            ..
        })
    ));
    assert_eq!(state.org(), &before);
    Ok(())
}
#[test]
fn sqlite_reopens_every_accepted_near_limit_arrangement_and_receipt() -> Tested {
    use crate::org_store::SqliteOrgStore;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("near-limit.sqlite3");
    let mut state = ServerState::new();
    let mut store = SqliteOrgStore::open(&path)?;
    store.import(state.org())?;
    state.set_org_store(Box::new(store));
    let session = destination(&mut state)?;
    let beside = beside_first(&mut state, session)?;
    let mut refused = false;
    for _ in 0..64 {
        let before = state.org().clone();
        if create(&mut state, session, beside.clone()).is_err() {
            assert_eq!(state.org(), &before);
            refused = true;
            break;
        }
    }
    assert!(
        refused,
        "persistence or wire bounds must eventually refuse deeper trees"
    );
    let arrangement_key = arrangement_of(&state, session)?;
    let arrangement = state.org().arrangement(&arrangement_key).unwrap().clone();
    let before = state.org().clone();
    // The same near-limit tree is nested deeper in a replace receipt. A
    // refusal must roll the whole SQLite transaction back as well.
    let replace = state.commit_system(Op::ArrangementReplace {
        owner: phux_core::ArrangementOwner::Session(session),
        expected: arrangement.revision,
        groups: arrangement.groups,
        slot_tabs: false,
    });
    if replace.is_err() {
        assert_eq!(state.org(), &before);
    }
    let target = state.seed_empty_session("move-target").unwrap();
    let target = state.registry().session_key(target).unwrap();
    let before_move = state.org().clone();
    // A flat membership command can still carry a deeply nested inverse.
    // The store reads back whatever the wire bounds admitted, so it commits
    // and the next load still decodes it.
    let CreatePlacement::Beside { resource, .. } = beside else {
        panic!("a split")
    };
    let moved = state.commit_system(Op::ResourceMove {
        resource,
        from: session,
        from_expected: state.org().session(&session).unwrap().revision,
        to: target,
        to_expected: state.org().session(&target).unwrap().revision,
    });
    assert!(moved.is_ok(), "{moved:?}");
    assert_ne!(state.org(), &before_move);
    let resources = state.org().resources().count();
    let groups = state
        .org()
        .arrangement(&arrangement_key)
        .unwrap()
        .groups
        .clone();
    drop(state);
    let loaded = SqliteOrgStore::open(&path)
        .unwrap()
        .load()
        .unwrap()
        .unwrap();
    assert_eq!(loaded.resources.len(), resources);
    assert_eq!(
        loaded
            .arrangements
            .iter()
            .find(|record| record.key == arrangement_key)
            .unwrap()
            .groups,
        groups
    );
    Ok(())
}

#[test]
fn incremental_groups_refuse_wire_size_overflow_without_partial_creation() -> Tested {
    let mut state = ServerState::new();
    let session = destination(&mut state)?;
    // Names as long as they may be take most of the room.
    for _ in 0..180 {
        created(&mut state, session, CreatePlacement::NewGroup)?;
    }
    let key = arrangement_of(&state, session)?;
    let mut arrangement = state.org().arrangement(&key).unwrap().clone();
    for group in &mut arrangement.groups {
        group.name = Some("n".repeat(256));
    }
    state
        .commit_system(Op::ArrangementReplace {
            owner: phux_core::ArrangementOwner::Session(session),
            expected: arrangement.revision,
            groups: arrangement.groups,
            slot_tabs: false,
        })
        .unwrap();
    let mut refused = false;
    for _ in 0..1500 {
        let before = state.org().clone();
        if let Err(error) = create(&mut state, session, CreatePlacement::NewGroup) {
            assert!(matches!(
                error,
                Refusal::InvalidArgument {
                    field: "arrangement",
                    ..
                }
            ));
            assert_eq!(state.org(), &before);
            refused = true;
            break;
        }
    }
    assert!(
        refused,
        "64 KiB bound must eventually refuse additional groups"
    );
    Ok(())
}

//! Refusing a malformed blob before anything mutates.

use super::*;

pub(super) fn empty_counters() -> Counters {
    Counters {
        next_session_wire_id: 10,
        next_terminal_wire_id: 10,
        next_window_wire_id: 10,
        next_touch_timestamp: 1,
        server_instance: None,
    }
}

pub(super) fn session(wire_id: u32, windows: Vec<u32>) -> SessionBlob {
    SessionBlob {
        wire_id,
        name: "main".to_owned(),
        window_wire_ids: windows,
        active_window: None,
        created_at_unix_nanos: 0,
        last_touched: None,
        root: None,
        keep_empty: false,
        key: None,
    }
}

pub(super) fn window(wire_id: u32, session_wire_id: u32, panes: Vec<u32>) -> WindowBlob {
    WindowBlob {
        wire_id,
        session_wire_id,
        pane_wire_ids: panes,
        active_resource: None,
        layout: None,
        last_cwd: None,
    }
}

pub(super) fn no_pty_pane(wire_id: u32, window_wire_id: u32) -> PaneBlob {
    PaneBlob {
        wire_id,
        window_wire_id,
        cols: 80,
        rows: 24,
        cell_px: None,
        cwd: PathBuf::from("/tmp"),
        title: None,
        osc_title: None,
        term: "xterm-256color".to_owned(),
        child_pid: None,
        master_fd: None,
        vt_replay_bytes: Vec::new(),
        scrollback_bytes: Vec::new(),
        unfinished: Vec::new(),
        blanks_erased: false,
        retained_exit: None,
        retain_secs: None,
        asked: None,
        key: None,
        program_resume_token: None,
        agent_record: None,
    }
}

/// A handoff of these sessions, windows and panes, carrying a persistent
/// record for each session and a running Terminal record for each pane.
pub(crate) fn blob(
    mut sessions: Vec<SessionBlob>,
    windows: Vec<WindowBlob>,
    mut panes: Vec<PaneBlob>,
) -> StateBlob {
    use phux_core::FreshKeys as _;
    let base = ServerState::new();
    let mut keys = crate::state::OsKeys;
    let mut records: Vec<phux_core::Session> = base.org().sessions().cloned().collect();
    for s in &mut sessions {
        let key = phux_core::SessionKey::from_bytes(keys.fresh());
        s.key = Some(key);
        records.push(phux_core::Session {
            key,
            name: s.name.clone(),
            lifetime: phux_core::SessionLifetime::Persistent,
            awaiting_organization: false,
            members: Vec::new(),
            arrangement: None,
            attrs: phux_core::Attrs::default(),
            created: phux_core::Stamp(0),
            revision: phux_core::Revision::FIRST,
            recent: None,
        });
    }
    let mut resources = Vec::new();
    for p in &mut panes {
        let owner = windows
            .iter()
            .find(|w| w.wire_id == p.window_wire_id)
            .and_then(|w| sessions.iter().find(|s| s.wire_id == w.session_wire_id))
            .and_then(|s| s.key);
        let Some(session) = owner else { continue };
        let record = terminal_record(session, &mut keys);
        p.key = Some(record.key);
        if let Some(owner) = records.iter_mut().find(|r| r.key == session) {
            owner.members.push(record.key);
        }
        resources.push(record);
    }
    StateBlob {
        version: BLOB_VERSION,
        listener_fd: 7,
        counters: empty_counters(),
        sessions,
        windows,
        panes,
        agent_sessions: Vec::new(),
        metadata: Vec::new(),
        org: OrgBlob {
            authority: *base.org().authority(),
            sessions: records,
            resources,
            arrangements: base.org().arrangements().cloned().collect(),
        },
        delegations: Vec::new(),
        native_agents: Vec::new(),
        documents: Vec::new(),
        held_closes: Vec::new(),
    }
}

fn terminal_record(
    session: phux_core::SessionKey,
    keys: &mut crate::state::OsKeys,
) -> phux_core::Resource {
    use phux_core::FreshKeys as _;
    let mut activation = phux_core::Activation::starting(
        phux_core::ActivationId::FIRST,
        phux_core::InstanceId::from_bytes(keys.fresh()),
        phux_core::Stamp(0),
    );
    activation.state = phux_core::ExecState::Running;
    phux_core::Resource {
        key: phux_core::ResourceKey::from_bytes(keys.fresh()),
        session,
        name: None,
        kind: phux_core::ResourceKind::Terminal,
        provenance: phux_core::Provenance {
            created_by: phux_core::Actor::system(),
            operation: phux_core::OperationId::from_bytes(keys.fresh()),
            parent: None,
        },
        launch: Some(phux_core::LaunchSpec::Terminal(
            phux_core::TerminalLaunch::default(),
        )),
        on_exit: phux_core::ExitPolicy::Remove,
        durable_result: false,
        activation: Some(activation),
        revision: phux_core::Revision::FIRST,
    }
}

/// Carry an agent session under the pane `parent_wire_id`, with its record.
pub(super) fn carry_agent_session(blob: &mut StateBlob, wire_id: u32, parent_wire_id: u32) {
    let mut carried = agent_session(wire_id, parent_wire_id);
    let parent = blob.panes.iter().find(|p| p.wire_id == parent_wire_id);
    if let Some(parent) = parent.and_then(|p| p.key) {
        let mut keys = crate::state::OsKeys;
        let session = blob.org.resources.iter().find(|r| r.key == parent);
        let mut record = terminal_record(session.expect("parent record").session, &mut keys);
        record.kind = phux_core::ResourceKind::AgentSession;
        record.provenance.parent = Some(parent);
        record.launch = Some(phux_core::LaunchSpec::Agent(phux_core::AgentLaunch {
            provider: carried.provider.clone(),
            native_id: None,
        }));
        carried.key = Some(record.key);
        let owner = blob
            .org
            .sessions
            .iter_mut()
            .find(|s| s.key == record.session);
        owner.expect("owner").members.push(record.key);
        blob.org.resources.push(record);
    }
    blob.agent_sessions.push(carried);
}

/// Session 1, its window 2, and its no-PTY pane 3.
pub(super) fn one_pane_blob() -> StateBlob {
    blob(
        vec![session(1, vec![2])],
        vec![window(2, 1, vec![3])],
        vec![no_pty_pane(3, 2)],
    )
}

pub(super) fn session_names(state: &ServerState) -> Vec<String> {
    let mut names: Vec<String> = state
        .registry()
        .sessions()
        .map(|(_, s)| s.name.clone())
        .collect();
    names.sort();
    names
}

/// A complete blob rebuilds: its session is a record again, with its pane
/// under the carried wire id.
#[tokio::test(flavor = "current_thread")]
async fn rebuild_from_a_complete_blob_binds_the_carried_wire_ids() {
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let mut state = ServerState::new();
            let handoff = one_pane_blob();
            validate_upgrade_blob(&handoff).expect("complete topology");
            crate::runtime::apps::terminal::test_support::rebuild_unwired(&mut state, &handoff)
                .expect("rebuild");
            assert_eq!(
                session_names(&state),
                vec!["intake".to_owned(), "main".to_owned()]
            );
            let main = state.sessions().by_name("main").expect("main").clone();
            assert_eq!(main.members.len(), 1);
            let pane = state
                .idspace
                .resource_from_wire(&WireResourceId::local(3))
                .expect("pane under its wire id");
            let record = state.registry().record(pane).expect("record");
            assert_eq!(Some(record.key), handoff.panes[0].key);
            assert!(state.org().check_invariants().is_ok());
            // phux-lv57: a resumed tree has served no client in this
            // process, so it must not arm last-session self-exit.
            assert!(!state.lifecycle().has_served_client());
        })
        .await;
}

/// A session that names a window the blob does not contain fails closed
/// and leaves the destination state untouched.
#[tokio::test(flavor = "current_thread")]
async fn dangling_window_id_does_not_mutate_state() {
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let mut state = ServerState::new();
            let _ = state.seed_empty_session("already-here");
            let handoff = blob(vec![session(1, vec![99])], Vec::new(), Vec::new());
            match crate::runtime::apps::terminal::test_support::rebuild_unwired(
                &mut state, &handoff,
            ) {
                Err(RebuildError::DanglingRef { kind, id }) => {
                    assert_eq!(kind, "window");
                    assert_eq!(id, 99);
                }
                other => panic!("expected dangling window, got {other:?}"),
            }
            assert_eq!(
                session_names(&state),
                vec!["already-here".to_owned(), "intake".to_owned()]
            );
        })
        .await;
}

pub(super) fn agent_session(wire_id: u32, parent_wire_id: u32) -> AgentSessionBlob {
    AgentSessionBlob {
        wire_id,
        parent_wire_id,
        provider: "claude".to_owned(),
        native_id: None,
        state: None,
        base_seq: 1,
        dropped: 0,
        ended: false,
        records: vec!["{\"seq\":1,\"ts_ms\":1,\"type\":\"prompt\",\"data\":{}}\n".to_owned()],
        key: None,
        native_publications: Vec::new(),
        native_publication_high_water: 0,
    }
}

/// Duplicate session ids, an agent session reusing a pane's id (one
/// wire-id space), and half a PTY pair are refused.
#[test]
pub(super) fn malformed_ids_and_pty_pairs_are_rejected() {
    let duplicate = blob(
        vec![session(1, Vec::new()), session(1, Vec::new())],
        Vec::new(),
        Vec::new(),
    );
    assert!(matches!(
        validate_upgrade_blob(&duplicate),
        Err(RebuildError::DuplicateId {
            kind: "session",
            id: 1
        })
    ));
    let mut reused = one_pane_blob();
    carry_agent_session(&mut reused, 3, 3);
    assert!(matches!(
        validate_upgrade_blob(&reused),
        Err(RebuildError::DuplicateId {
            kind: "resource",
            id: 3
        })
    ));
    let mut half_pty = one_pane_blob();
    half_pty.panes[0].master_fd = Some(11);
    assert!(matches!(
        validate_upgrade_blob(&half_pty),
        Err(RebuildError::InvalidPtyPair { wire_id: 3 })
    ));
}

/// A session whose parent pane is not in the blob is dropped; the rest
/// of the tree, and every other session, still resumes.
#[tokio::test(flavor = "current_thread")]
async fn an_agent_session_without_its_parent_pane_is_dropped() {
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let mut state = ServerState::new();
            let mut handoff = one_pane_blob();
            carry_agent_session(&mut handoff, 4, 3);
            carry_agent_session(&mut handoff, 5, 99);
            let watchers =
                crate::runtime::apps::terminal::test_support::rebuild_unwired(&mut state, &handoff)
                    .expect("rebuild")
                    .exit_watchers;
            assert_eq!(watchers.len(), 2, "the pane and its one session");
            let kept = state.idspace.resource_from_wire(&WireResourceId::local(4));
            assert!(kept.is_some(), "the bound session resumes under its id");
            assert!(
                state
                    .idspace
                    .resource_from_wire(&WireResourceId::local(5))
                    .is_none(),
                "the orphaned session is dropped"
            );
        })
        .await;
}

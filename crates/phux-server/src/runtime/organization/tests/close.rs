//! Exhaustive small cases for committed close and durable session rollback.

use std::sync::atomic::Ordering;
use std::time::Duration;

use phux_agent_session::session::AgentSessionActor;
use phux_core::ids::ResourceId as CoreId;
use phux_core::resource::AgentFacet;
use phux_protocol::ids::{ResourceId, ResourceKind, SessionKey};
use phux_protocol::wire::frame::{AgentEvent, CloseReason, ExitPolicy, FrameKind, LaunchMode};
use tokio::sync::mpsc;

use crate::org_store::MemOrgStore;
use crate::runtime::apps::terminal::test_support::detached_terminal;
use crate::state::Outbound;

use super::*;

struct Engine {
    core: CoreId,
    wire: ResourceId,
    cancel: CancellationToken,
    parent: Option<usize>,
}

/// Two terminal roots and one `AgentSession` per listed parent. The actual
/// close path needs registered handles and cancellation tokens, not PTYs.
fn forest(state: &SharedState, parents: &[usize]) -> (SessionKey, Vec<Engine>) {
    state.with_mut(|s| {
        let (session, first) = s.seed_session("close");
        let second = s.add_pane_to_session(session).unwrap();
        let session = ow::session_key(s.registry().session_key(session).unwrap()).unwrap();
        let roots = [first, second];
        let mut engines = Vec::new();
        for core in roots {
            let cancel = CancellationToken::new();
            let wire = s
                .register_resource_handle(core, detached_terminal(), cancel.clone())
                .unwrap();
            engines.push(Engine {
                core,
                wire,
                cancel,
                parent: None,
            });
        }
        let agent = AgentFacet {
            provider: "test".into(),
            native_id: None,
            state: None,
        };
        for &parent in parents {
            let core = s.new_agent_session(roots[parent], &agent).unwrap();
            let cancel = CancellationToken::new();
            let engine =
                AgentSessionActor::build(roots[parent], "test", None, cancel.clone(), 4096);
            let wire = s
                .register_resource_handle(core, engine.handle, cancel.clone())
                .unwrap();
            engines.push(Engine {
                core,
                wire,
                cancel,
                parent: Some(parent),
            });
        }
        (session, engines)
    })
}

fn assert_engines(state: &SharedState, engines: &[Engine], is_closed: impl Fn(usize) -> bool) {
    state.with(|s| {
        for (i, engine) in engines.iter().enumerate() {
            let closed = is_closed(i);
            assert_eq!(engine.cancel.is_cancelled(), closed, "{:?}", engine.wire);
            assert_eq!(s.resources().handle(engine.core).is_none(), closed);
            assert_eq!(s.registry().record(engine.core).is_none(), closed);
            assert_eq!(
                s.idspace.resource_from_wire(&engine.wire),
                (!closed).then_some(engine.core)
            );
            assert!(s.pending_close_reason(engine.core).is_none());
        }
        assert!(s.org().check_invariants().is_ok());
    });
}

fn journal_closes(state: &SharedState, after: u64, scope: Option<ResourceId>) -> Vec<ResourceId> {
    state.with_mut(|s| {
        let observer = s.clients_mut().new_client_id();
        s.set_connection_grant(observer, crate::policy::ConnectionGrant::owner());
        let (tx, mut rx) = mpsc::channel(64);
        s.subscribe_events_after(observer, scope, after, tx);
        std::iter::from_fn(|| rx.try_recv().ok())
            .filter_map(|outbound| match outbound {
                Outbound::Frame(FrameKind::Event {
                    terminal: Some(terminal),
                    event: AgentEvent::ResourceClosed { .. },
                    stamp: Some(stamp),
                }) => {
                    assert!((after + 1..=s.journal_head()).contains(&stamp.seq));
                    Some(terminal)
                }
                _ => None,
            })
            .collect()
    })
}

#[test]
fn overlapping_kill_targets_close_their_lineage_once() {
    run(async {
        tokio::time::pause();
        for parents in [[0, 0], [0, 1], [1, 0], [1, 1]] {
            for first in 0..4 {
                for second in 0..4 {
                    assert_batch_close(parents, [first, second]).await;
                }
            }
        }
    });
}

async fn assert_batch_close(parents: [usize; 2], targets: [usize; 2]) {
    let state = SharedState::new();
    let (_, engines) = forest(&state, &parents);
    let (tx, mut rx) = mpsc::channel(16);
    state.with_mut(|s| {
        let observer = s.clients_mut().new_client_id();
        for engine in &engines {
            s.subscribe_resource(observer, engine.core, Some(tx.clone()));
        }
    });
    drop(tx);
    // Independent one-level oracle: the selected resource or its parent
    // is in the request. A child explicitly named keeps Killed.
    let expected = engines
        .iter()
        .enumerate()
        .map(|(i, engine)| {
            if targets.contains(&i) {
                Some(CloseReason::Killed)
            } else if engine
                .parent
                .is_some_and(|parent| targets.contains(&parent))
            {
                Some(CloseReason::ParentClosed)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    let head = state.with(ServerState::journal_head);
    let ids = targets.map(|target| engines[target].wire.clone());
    let result = crate::runtime::commands::handle_kill_terminals(&state, CLIENT, &ids, None).await;
    assert_eq!(result, CommandResult::Ok, "{parents:?} {targets:?}");
    assert_engines(&state, &engines, |i| expected[i].is_some());
    let journal = journal_closes(&state, head, None);
    assert_lineage(&state, &engines, head, &journal, &expected);

    // The announcement owns the last senders after state is dropped. Read
    // to EOF so a duplicate sent after the expected notices cannot hide.
    drop(state);
    let notices = tokio::time::timeout(Duration::from_secs(5), async {
        let mut notices = Vec::new();
        while let Some(outbound) = rx.recv().await {
            let Outbound::Frame(FrameKind::ResourceClosed {
                terminal_id,
                reason,
                ..
            }) = outbound
            else {
                panic!("expected a close notification");
            };
            let index = engines
                .iter()
                .position(|engine| engine.wire == terminal_id)
                .unwrap();
            assert_eq!(expected[index], Some(reason), "{parents:?} {targets:?}");
            notices.push(terminal_id);
        }
        notices
    })
    .await
    .expect("close announcement never finished");
    assert_eq!(notices, journal, "{parents:?} {targets:?}");
}

fn assert_lineage(
    state: &SharedState,
    engines: &[Engine],
    head: u64,
    journal: &[ResourceId],
    expected: &[Option<CloseReason>],
) {
    for (engine, reason) in engines.iter().zip(expected) {
        assert_eq!(
            journal.iter().filter(|id| **id == engine.wire).count(),
            usize::from(reason.is_some())
        );
        if let Some(parent) = engine.parent {
            let parent = &engines[parent].wire;
            let position = |wire| journal.iter().position(|id| id == wire);
            if let (Some(child), Some(parent)) = (position(&engine.wire), position(parent)) {
                assert!(child < parent, "children close before parents: {journal:?}");
            }
        }
    }
    assert_eq!(journal.len(), expected.iter().flatten().count());
    for (index, parent) in engines
        .iter()
        .enumerate()
        .filter(|(_, engine)| engine.parent.is_none())
    {
        let in_scope = journal
            .iter()
            .filter(|id| {
                **id == parent.wire
                    || engines
                        .iter()
                        .any(|e| e.wire == **id && e.parent == Some(index))
            })
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(
            journal_closes(state, head, Some(parent.wire.clone())),
            in_scope
        );
    }
}

#[test]
fn session_kill_rolls_back_the_whole_close_then_retries_once() {
    run(async {
        for parents in [&[][..], &[0][..], &[0, 1][..]] {
            for dormant in 0..=2 {
                assert_session_rollback(parents, dormant);
            }
        }
    });
}

fn assert_session_rollback(parents: &[usize], dormant: u8) {
    let state = SharedState::new();
    let store = MemOrgStore::default();
    let fail = store.fail_commits();
    state.with_mut(|s| s.set_org_store(Box::new(store)));
    let (session, engines) = forest(&state, parents);
    let root = CancellationToken::new();
    for i in 0..dormant {
        committed(handle(
            &state,
            CLIENT,
            Command::ResourceCreate {
                placement: None,
                operation: op(10 + i),
                session,
                kind: ResourceKind::Terminal,
                launch: Some(Box::new(LaunchSpec::new(Vec::new()))),
                name: None,
                on_exit: ExitPolicy::Remove,
                launch_mode: LaunchMode::Deferred,
                retain_secs: None,
            },
            &root,
        ));
    }
    let before = page(&state, OrgFilter::Session(session));
    let head = state.with(ServerState::journal_head);
    let kill = Command::SessionKill {
        operation: op(20),
        session,
    };
    fail.store(true, Ordering::Relaxed);
    assert!(matches!(
        handle(&state, CLIENT, kill.clone(), &root),
        CommandResult::Refused(WireRefusal::StoreFailure { .. })
    ));
    assert_eq!(page(&state, OrgFilter::Session(session)), before);
    assert_eq!(state.with(ServerState::journal_head), head);
    assert_engines(&state, &engines, |_| false);

    fail.store(false, Ordering::Relaxed);
    let receipt = committed(handle(&state, CLIENT, kill.clone(), &root));
    let member_count = u32::try_from(engines.len()).unwrap() + u32::from(dormant);
    assert_eq!(receipt.members, Some(member_count));
    let gone = page(&state, OrgFilter::Session(session));
    assert!(gone.sessions.is_empty() && gone.resources.is_empty());
    assert_engines(&state, &engines, |_| true);
    let committed_head = state.with(ServerState::journal_head);
    // A committed replay must not need another store write.
    fail.store(true, Ordering::Relaxed);
    assert_eq!(committed(handle(&state, CLIENT, kill, &root)).members, None);
    assert_eq!(state.with(ServerState::journal_head), committed_head);
    let closed = journal_closes(&state, head, None);
    assert_eq!(closed.len(), engines.len());
    for engine in &engines {
        assert_eq!(closed.iter().filter(|id| **id == engine.wire).count(), 1);
    }
}

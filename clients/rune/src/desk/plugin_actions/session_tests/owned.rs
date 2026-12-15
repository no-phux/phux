//! Exact native birth/termination receipts and window-close courier ownership.
use super::fixture::{self, Package, id, invoke, until, window};
use crate::desk::Desk;
use phux_client_runtime::{Client, control::ControlPlane};
use phux_plugin::wire::{Effect, PluginPanePlacement};
use phux_protocol::ids::{
    ActivationId, ArrangementKey, AuthorityId, ResourceKey, Revision, ServerInstance, SessionId,
    SessionKey,
};
use phux_protocol::wire::frame::{
    ActivationInfo, ArrangementOwner, ArrangementValue, Command, CommandResult, CommandValue,
    Committed, ExecState, FrameKind, LiveTarget, OrganizationPage, ResourceRecord, SessionRecord,
};
use std::time::{Duration, Instant};

fn session() -> SessionKey {
    SessionKey::new([1; 16]).unwrap()
}
fn key() -> ResourceKey {
    ResourceKey::new([33; 16]).unwrap()
}
fn target() -> LiveTarget {
    LiveTarget {
        resource: id(3),
        instance: ServerInstance::new([1; 16]),
        activation: ActivationId::new(7),
    }
}
fn page(client: &Client, state: ExecState, revision: u64) {
    let request = client
        .with_control(ControlPlane::refresh_organization)
        .expect("fresh organization read");
    let mut records = fixture::records(session());
    records.push(
        ResourceRecord::new(key(), session(), Revision::new(revision))
            .with_live(Some(id(3)))
            .with_activation(Some(ActivationInfo::new(
                target().activation,
                target().instance,
                state,
            ))),
    );
    let page = OrganizationPage::new(
        AuthorityId::new([1; 16]).unwrap(),
        Revision::new(revision),
        0,
    )
    .with_sessions(vec![
        SessionRecord::new(session(), "work", Revision::new(1))
            .with_members(3)
            .with_arrangement(Some(ArrangementKey::new([3; 16]).unwrap()))
            .with_live(Some(SessionId::new(1))),
    ])
    .with_resources(records);
    crate::wire_fixture::answer(
        client,
        request,
        CommandValue::OrganizationPage(Box::new(page)),
    );
}
fn arrangement(client: &Client, doc: &phux_client_core::layout::ArrangementDoc, revision: u64) {
    use phux_client_core::layout::wire::{EntryBinding, HandleMap, to_protocol};
    let key = ArrangementKey::new([3; 16]).unwrap();
    let request = client.with_control(|c| c.fetch_arrangement(key)).unwrap();
    let organization = client.organization();
    let map = HandleMap::from_pairs(
        organization
            .resources()
            .iter()
            .map(|record| (record.key, record.live.clone())),
    );
    let value = ArrangementValue::new(
        key,
        ArrangementOwner::Session(session()),
        Revision::new(revision),
        to_protocol(doc, &map, &EntryBinding::default()).unwrap(),
    );
    crate::wire_fixture::answer(client, request, CommandValue::Arrangement(Box::new(value)));
}
fn wait(ready: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ready() {
        assert!(
            Instant::now() < deadline,
            "original native cleanup owner stalled"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}
pub(super) fn start(
    placement: PluginPanePlacement,
    close: bool,
) -> (
    Package,
    std::sync::Arc<Client>,
    rune::Runtime<Desk>,
    u32,
    Committed,
    std::path::PathBuf,
) {
    let package = Package::new(vec![Effect::OpenPane {
        pane: "sidecar".into(),
        placement,
    }]);
    if close {
        let script = package.dir.path().join("action.py");
        let source = std::fs::read_to_string(&script).unwrap();
        let closing = "print(json.dumps({'type':'request','id':2,'effect':{'effect':'close_pane','handle':json.loads(reply)['result']['value']['handle']}}),flush=True)\nreply=sys.stdin.readline()\nwith open('replies.ndjson','a') as log: log.write(reply)\n";
        std::fs::write(
            script,
            source.replace(
                "print(json.dumps({'type':'complete'",
                &format!("{closing}print(json.dumps({{'type':'complete'"),
            ),
        )
        .unwrap();
    }
    let (client, mut rt) = window();
    package.install(&mut rt);
    invoke(&mut rt);
    until(&mut rt, |d| {
        d.plugins
            .dialogue
            .as_ref()
            .is_some_and(|d| !d.creations.is_empty())
    });
    let d = rt.state.plugins.dialogue.as_ref().unwrap();
    let create = &d.creations[0];
    let durable = d
        .courier
        .as_ref()
        .expect("preservation must precede native dispatch");
    assert_eq!(
        durable.lease.as_ref().unwrap().path(),
        d.session.as_ref().unwrap().invocation_path()
    );
    assert!(
        durable
            .store
            .entries()
            .unwrap()
            .iter()
            .any(|entry| entry.receipt.as_ref() == Some(&durable.receipt)),
        "the real shared receipt must exist before a native command is queued"
    );
    let receipt = Committed::new(create.operation, Revision::new(2))
        .with_resource(Some(key()))
        .with_target(Some(target()));
    let path = d.session.as_ref().unwrap().invocation_path().to_path_buf();
    let request = create.request;
    (package, client, rt, request, receipt, path)
}
fn reply(client: &Client, request: u32, receipt: Committed) {
    client
        .feed(FrameKind::CommandResult {
            request_id: request,
            result: CommandResult::OkWith(CommandValue::Committed(Box::new(receipt))),
        })
        .unwrap();
}

#[test]
fn native_cancel_during_durable_preparation_never_dispatches_or_replays_creation() {
    let package = Package::new(vec![Effect::OpenPane {
        pane: "sidecar".into(),
        placement: PluginPanePlacement::Split,
    }]);
    let (client, mut rt) = window();
    package.install(&mut rt);
    invoke(&mut rt);
    until(&mut rt, |d| {
        d.plugins
            .dialogue
            .as_ref()
            .is_some_and(|d| d.courier_start.is_some())
    });
    assert!(
        rt.state
            .plugins
            .dialogue
            .as_ref()
            .unwrap()
            .creations
            .is_empty()
    );
    rt.update(|d, _| d.close_plugin_contribution());
    until(&mut rt, |d| d.plugins.retiring.is_empty());
    assert!(
        !crate::wire_fixture::outbound(&client)
            .iter()
            .any(|frame| matches!(
                frame,
                FrameKind::SpawnResource { .. }
                    | FrameKind::Command {
                        command: Command::ResourceCreate { .. },
                        ..
                    }
            )),
        "a completed FS preservation cannot revive canceled native admission"
    );
}

#[test]
fn native_unknown_window_handoff_is_bounded_and_recoverable_without_live_pins() {
    let (_package, client, rt, _request, _birth, path) = start(PluginPanePlacement::Split, false);
    let courier = rt
        .state
        .plugins
        .dialogue
        .as_ref()
        .unwrap()
        .courier
        .as_ref()
        .unwrap();
    let store = courier.store.clone();
    let initial = courier.receipt.clone();
    let id = initial.id().to_owned();
    let _ = crate::wire_fixture::outbound(&client);
    client.with_control(|control| control.connection_lost(None));
    drop(rt);
    // The application deliberately has Unknown delivery. This embedded test
    // host executes NO queued command, and only the test owns that ground truth.
    let deadline = Instant::now() + Duration::from_secs(9);
    let latest = loop {
        // Publication can still hold the store lock during inspection, before
        // we even get to the pin check in resolve. Share the handoff deadline.
        let entries = match store.entries() {
            Ok(entries) => entries,
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            Err(error) => panic!("handoff receipt inspection failed: {error}"),
        };
        let receipt = entries
            .into_iter()
            .find(|entry| entry.id == id)
            .and_then(|entry| entry.receipt)
            .expect("shared unresolved receipt is reachable");
        assert!(path.is_dir());
        // Shutdown publishes the handoff receipt before releasing its pins.
        // Resolving the initial generation can race that publication and
        // fail the store's exact receipt check even though handoff succeeded.
        if receipt != initial {
            match store.resolve(&receipt) {
                Ok(()) => break receipt,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(error) => panic!("exact test-owned fixture resolve failed: {error}"),
            }
        }
        assert!(
            Instant::now() < deadline,
            "bounded handoff retained unreachable in-memory pins"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    let evidence: serde_json::Value =
        serde_json::from_str(latest.evidence().expect("handoff evidence")).unwrap();
    assert_eq!(evidence["adapter"], "rune");
    assert!(evidence["retirement"].is_object());
    assert!(!path.exists());
    assert!(
        !crate::wire_fixture::outbound(&client)
            .iter()
            .any(|frame| matches!(
                frame,
                FrameKind::SpawnResource { .. }
                    | FrameKind::Command {
                        command: Command::ResourceCreate { .. }
                            | Command::ResourceTerminate { .. }
                            | Command::KillResource { .. },
                        ..
                    }
            )),
        "uncertain original epoch cannot authorize replay/cleanup on another connection"
    );
}

#[test]
fn native_completed_and_explicitly_closed_overlays_retire_their_exact_execution() {
    for close in [false, true] {
        let (package, client, mut rt, request, receipt, path) =
            start(PluginPanePlacement::Overlay, close);
        let _ = crate::wire_fixture::outbound(&client);
        page(&client, ExecState::Running, 2);
        reply(&client, request, receipt);
        rt.update(|d, tx| {
            d.poll(1.0, tx);
        });
        rt.frame(0.016);
        let frames = crate::wire_fixture::outbound(&client);
        let attach = crate::wire_fixture::request(&frames, |command| matches!(command, Command::AttachResource { terminal_id, .. } if *terminal_id == id(3))).expect("birth must subscribe through ordinary native attach");
        client
            .feed(FrameKind::CommandResult {
                request_id: attach,
                result: CommandResult::Ok,
            })
            .unwrap();
        crate::wire_fixture::bootstrap(
            &client,
            &id(3),
            [703, 7],
            [80, 24],
            b"owned overlay publication\r\n",
        );
        until(&mut rt, super::done);
        let replies = package.replies();
        assert_eq!(replies[0]["result"]["value"]["kind"], "opened");
        if close {
            assert_eq!(replies[1]["result"]["value"]["kind"], "closed");
        }
        let pending = std::cell::Cell::new(None);
        until(&mut rt, |_| {
            for frame in crate::wire_fixture::outbound(&client) {
                if let FrameKind::Command {
                    request_id,
                    command:
                        Command::ResourceTerminate {
                            operation,
                            target: actual,
                            ..
                        },
                } = frame
                {
                    assert_eq!(actual, target());
                    pending.set(Some((request_id, operation)));
                }
            }
            pending.get().is_some()
        });
        assert!(path.is_dir());
        let (request, operation) = pending.get().unwrap();
        reply(
            &client,
            request,
            Committed::new(operation, Revision::new(3)),
        );
        page(&client, ExecState::Completed, 4);
        until(&mut rt, |d| d.plugins.retiring.is_empty());
        assert!(
            !path.exists(),
            "only proven worker/process/placement retirement releases its courier"
        );
    }
}

#[test]
fn native_window_drop_retains_real_courier_until_late_birth_and_owned_execution_end() {
    for placement in [PluginPanePlacement::Split, PluginPanePlacement::Overlay] {
        let (_package, client, rt, request, receipt, path) = start(placement, false);
        let _ = crate::wire_fixture::outbound(&client);
        let before = Instant::now();
        drop(rt);
        assert!(
            before.elapsed() < Duration::from_secs(1),
            "window destruction cannot wait on host I/O"
        );
        assert!(path.is_dir());
        reply(&client, request, receipt);
        page(&client, ExecState::Running, 2);
        let mut termination = None;
        let deadline = Instant::now() + Duration::from_secs(5);
        while termination.is_none() {
            for frame in crate::wire_fixture::outbound(&client) {
                match frame {
                    FrameKind::Command {
                        request_id,
                        command:
                            Command::ResourceTerminate {
                                operation,
                                target: actual,
                                ..
                            },
                    } => {
                        assert_eq!(
                            actual,
                            target(),
                            "birth receipt, not a later numeric resource lookup"
                        );
                        termination = Some((request_id, operation));
                    }
                    FrameKind::Command {
                        command: Command::KillResource { .. } | Command::ResourceCreate { .. },
                        ..
                    }
                    | FrameKind::SpawnResource { .. } => {
                        panic!("no numeric kill or creation replay on window shutdown")
                    }
                    _ => {}
                }
            }
            assert!(
                Instant::now() < deadline,
                "immutable late birth was not retired"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            path.is_dir(),
            "a queued termination is not execution-end proof"
        );
        let (request, operation) = termination.unwrap();
        reply(
            &client,
            request,
            Committed::new(operation, Revision::new(3)),
        );
        page(&client, ExecState::Stopping, 3);
        std::thread::sleep(Duration::from_millis(150));
        assert!(
            path.is_dir(),
            "a committed stop request is not a completed execution"
        );
        page(&client, ExecState::Completed, 4);
        wait(|| !path.exists());
        assert_eq!(
            client.status(),
            phux_client_runtime::control::Status::Attached
        );
        assert_eq!(
            client
                .organization()
                .resource_by_live(&id(1))
                .unwrap()
                .activation
                .unwrap()
                .state,
            ExecState::Running
        );
        assert_eq!(
            client
                .organization()
                .resource_by_live(&id(2))
                .unwrap()
                .activation
                .unwrap()
                .state,
            ExecState::Running
        );
    }
}

#[test]
fn native_closed_window_never_terminates_an_adopted_birth_even_after_later_unmount() {
    let (_package, client, mut rt, request, receipt, path) =
        start(PluginPanePlacement::Overlay, false);
    let canonical = client
        .organization()
        .arrangement_document(&session())
        .unwrap()
        .2;
    let _ = crate::wire_fixture::outbound(&client);
    page(&client, ExecState::Running, 2);
    let mut adopted = canonical.clone();
    adopted.add_group("User adopted".into(), id(3));
    arrangement(&client, &adopted, 2);
    rt.update(|d, _| d.close_plugin_contribution());
    reply(&client, request, receipt);
    until(&mut rt, |d| {
        d.plugins.retiring.iter().any(|r| {
            r.creations.iter().any(|create| {
                create.ownership
                    == crate::features::plugins::dialogue::ExecutionOwnership::Relinquished
            })
        })
    });
    drop(rt);
    assert!(path.is_dir());
    assert!(
        !crate::wire_fixture::outbound(&client)
            .iter()
            .any(|frame| matches!(
                frame,
                FrameKind::Command {
                    command: Command::ResourceTerminate { .. } | Command::KillResource { .. },
                    ..
                }
            ))
    );
    arrangement(&client, &canonical, 3);
    std::thread::sleep(Duration::from_millis(250));
    assert!(
        !crate::wire_fixture::outbound(&client)
            .iter()
            .any(|frame| matches!(
                frame,
                FrameKind::Command {
                    command: Command::ResourceTerminate { .. } | Command::KillResource { .. },
                    ..
                }
            )),
        "relinquished ownership cannot be reacquired from later absence"
    );
    assert!(path.is_dir());
    page(&client, ExecState::Completed, 4);
    wait(|| !path.exists());
}

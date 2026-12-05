//! A delayed close never inherits a handle's replacement execution.

use super::*;
use phux_client_runtime::control::Status;
use phux_protocol::ids::{ActivationId, ServerInstance};
use phux_protocol::wire::frame::{ActivationInfo, ExecState};

#[derive(Clone, Copy, Debug)]
enum Deferred {
    Expire,
    Flush,
    Reopen,
}

impl Deferred {
    fn run(self, rt: &mut Runtime<Desk>) {
        rt.update(|desk, tx| match self {
            Self::Expire => {
                desk.clock = 1.0 + crate::desk::tabs::GRACE + 1.0;
                desk.expire_closed_tabs(tx);
            }
            Self::Flush => desk.flush_closed_tabs(),
            Self::Reopen => desk.reopen_closed_tab(),
        });
    }
}

fn reseed(client: &Client, records: &[ResourceRecord]) {
    client.with_control(|control| control.refresh_organization().unwrap());
    let _ = seed(client, records);
}

fn reconnect(client: &Client, rt: &mut Runtime<Desk>, server: u8) {
    let records = running::<3>();
    let arrangement = doc(split(1, 2));
    client.with_control(|control| {
        control.connection_lost(None);
        control.connection_opened();
    });
    outbound(client);
    client.feed(hello(server)).unwrap();
    let attach = seed(client, &records).expect("reattach");
    install_arrangement(client, &records, &arrangement);
    attach_records(client, attach, &records);
    for n in 1..=3 {
        publish_on(
            client,
            n,
            StreamId::new(u64::from(n) + 10).unwrap(),
            ResourceKind::Terminal,
            b"replacement",
        );
    }
    client
        .feed(FrameKind::AttachReady { attach_id: attach })
        .unwrap();
    rt.state.connection.seed_view_sources(&[server; 16], &[]);
    rt.state.connection.status = Status::Attached;
    rt.state.connection.topology = client.topology();
    outbound(client);
}

fn assert_no_deferred_effect(client: &Client, rt: &Runtime<Desk>, before: usize) {
    let commands = sent_commands(client);
    assert_eq!(closes(&commands), 0, "{commands:?}");
    assert!(
        !arranged(&commands),
        "no stale group restored: {commands:?}"
    );
    assert_eq!(journaled(client), before, "no hidden queued terminate");
    assert_ne!(focus(rt), Some(id(3)), "no replacement takes the keyboard");
    assert!(!rt.state.recently_closed(&id(3)), "no stale hide filter");
}

#[test]
fn deferred_close_does_not_follow_a_reused_id_across_connection_epochs() {
    for server in [1, 2] {
        for action in [Deferred::Expire, Deferred::Flush, Deferred::Reopen] {
            let (client, mut rt) = two_tabs();
            close_second_tab(&client, &mut rt);
            reconnect(&client, &mut rt, server);
            assert!(!rt.state.recently_closed(&id(3)), "{server} {action:?}");
            let before = journaled(&client);
            action.run(&mut rt);
            assert_no_deferred_effect(&client, &rt, before);
        }
    }
}

#[test]
fn deferred_close_does_not_follow_same_server_activation_instance_key_or_session_changes() {
    for change in 0..7 {
        for action in [Deferred::Expire, Deferred::Flush, Deferred::Reopen] {
            let (client, mut rt) = two_tabs();
            close_second_tab(&client, &mut rt);
            outbound(&client);
            let mut records = running::<3>();
            match change {
                0 => records[2].activation.as_mut().unwrap().id = ActivationId::new(2),
                1 => {
                    records[2].activation.as_mut().unwrap().instance = ServerInstance::new([9; 16]);
                }
                2 => records[2].key = key(9),
                3 => records[2].session = SessionKey::new([9; 16]).unwrap(),
                4 => records[2].live = Some(id(9)),
                5 => records[2].kind = ResourceKind::PixelSurface,
                _ => records[2].activation = None,
            }
            reseed(&client, &records);
            outbound(&client);
            assert!(!rt.state.recently_closed(&id(3)), "{change} {action:?}");
            let before = journaled(&client);
            action.run(&mut rt);
            assert_no_deferred_effect(&client, &rt, before);
        }
    }
}

#[test]
fn connection_loss_invalidates_the_hide_even_before_another_hello() {
    for action in [Deferred::Expire, Deferred::Flush, Deferred::Reopen] {
        let (client, mut rt) = two_tabs();
        close_second_tab(&client, &mut rt);
        outbound(&client);
        client.with_control(|control| control.connection_lost(None));
        assert!(!rt.state.recently_closed(&id(3)));
        let before = journaled(&client);
        action.run(&mut rt);
        assert_no_deferred_effect(&client, &rt, before);
    }
}

#[test]
fn replacing_the_client_cannot_adopt_an_old_close_queue() {
    let (old, mut rt) = two_tabs();
    close_second_tab(&old, &mut rt);
    let (replacement, _other) = two_tabs();
    rt.state.connection.client = Some(replacement.clone());
    outbound(&replacement);
    let before = journaled(&replacement);
    rt.state.flush_closed_tabs();
    assert_no_deferred_effect(&replacement, &rt, before);
    assert_eq!(closes(&sent_commands(&old)), 0);
}

#[test]
fn an_unprovable_activation_is_never_hidden_for_a_deferred_close() {
    let records = mirrors([ResourceKind::Terminal; 3]);
    let (client, mut rt) = two_tabs_of(&records);
    close_second_tab(&client, &mut rt);
    assert!(!rt.state.recently_closed(&id(3)));
    assert!(!arranged(&sent_commands(&client)));
}

#[test]
fn a_valid_flush_uses_the_original_exact_activation() {
    let (client, mut rt) = two_tabs();
    close_second_tab(&client, &mut rt);
    outbound(&client);
    rt.state.flush_closed_tabs();
    let targets: Vec<_> = sent_commands(&client)
        .into_iter()
        .filter_map(|command| match command {
            Command::ResourceTerminate { target, .. } => Some(target),
            _ => None,
        })
        .collect();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].resource, id(3));
    assert_eq!(targets[0].activation, ActivationId::new(1));
    assert_eq!(targets[0].instance, ServerInstance::new([2; 16]));
}

#[test]
fn a_valid_split_reopens_with_its_original_focus_without_duplicating_the_group() {
    let (client, mut rt) = two_tabs();
    outbound(&client);
    rt.update(|desk, _| desk.close_tab(0));
    assert!(rt.state.recently_closed(&id(1)));
    assert!(rt.state.recently_closed(&id(2)));
    outbound(&client);
    rt.state.reopen_closed_tab();
    assert_eq!(focus(&rt), Some(id(2)));
    assert!(!rt.state.recently_closed(&id(1)));
    assert!(!rt.state.recently_closed(&id(2)));
    let commands = sent_commands(&client);
    assert!(arranged(&commands));
    assert_eq!(closes(&commands), 0);
    let document = commands
        .iter()
        .find_map(|command| match command {
            Command::ArrangementReplace { document, .. } => Some(document),
            _ => None,
        })
        .unwrap();
    assert_eq!(document.groups.len(), 2);
    assert_ne!(document.groups[0].id, document.groups[1].id);
}

#[test]
fn a_split_with_an_unproven_leaf_is_not_partially_restored_through_entry_binding() {
    let (client, mut rt) = two_tabs();
    rt.update(|desk, _| desk.close_tab(0));
    // The fallback view opens on the next poll, not inside close_tab.
    step(&mut rt);
    remove(&client, 1, ResourceKind::Terminal);
    outbound(&client);
    let before = journaled(&client);
    rt.state.reopen_closed_tab();
    let commands = sent_commands(&client);
    assert_eq!(closes(&commands), 0);
    assert!(!arranged(&commands));
    assert_eq!(journaled(&client), before);
    assert_eq!(focus(&rt), Some(id(3)));
    assert!(!rt.state.recently_closed(&id(2)));
}

#[test]
fn a_multi_resource_flush_spares_a_rebound_sibling() {
    let (client, mut rt) = two_tabs();
    rt.update(|desk, _| desk.close_tab(0));
    let mut records = running::<3>();
    records[0].activation.as_mut().unwrap().id = ActivationId::new(2);
    reseed(&client, &records);
    outbound(&client);
    rt.state.flush_closed_tabs();
    let targets: Vec<_> = sent_commands(&client)
        .into_iter()
        .filter_map(|command| match command {
            Command::ResourceTerminate { target, .. } => Some(target.resource),
            _ => None,
        })
        .collect();
    assert_eq!(targets, [id(2)], "only the unchanged execution ends");
}

#[test]
fn a_split_pane_and_a_stacked_slot_close_without_entering_grace() {
    let mut arrangement = doc(split(1, 2));
    arrangement.add_group("stacked".to_owned(), id(3));
    arrangement.slots.push(phux_client_core::layout::Slot {
        strip: vec![id(3), id(4)],
        default: 0,
        shown: 0,
    });
    let (client, mut rt) = fixture(&running::<4>(), &arrangement);
    outbound(&client);
    for n in [1, 3] {
        rt.update(|desk, _| desk.close_now(&id(n)));
        assert!(!rt.state.recently_closed(&id(n)));
        let commands = sent_commands(&client);
        assert_eq!(closes(&commands), 1);
        assert!(!arranged(&commands));
    }
}

#[test]
fn failed_reopen_keeps_only_its_original_bounded_close_authority() {
    let (client, mut rt) = two_tabs();
    close_second_tab(&client, &mut rt);
    client.with_control(|control| {
        while control.pending_organization_operations().count()
            < phux_client_core::org_ops::ORG_JOURNAL_MAX_OPS
        {
            control.rename_session(session(), "busy").unwrap();
        }
    });
    outbound(&client);
    rt.state.reopen_closed_tab();
    assert!(crate::test_support::notice(&rt.state).contains("Tab not reopened"));
    assert_eq!(closes(&sent_commands(&client)), 0);
    assert!(
        rt.state.recently_closed(&id(3)),
        "retry retains the deadline"
    );
    let mut records = running::<3>();
    records[2].activation = Some(ActivationInfo::new(
        ActivationId::new(2),
        ServerInstance::new([2; 16]),
        ExecState::Running,
    ));
    reseed(&client, &records);
    outbound(&client);
    let before = journaled(&client);
    rt.state.flush_closed_tabs();
    assert_no_deferred_effect(&client, &rt, before);
}

fn mixed() -> (Arc<Client>, Runtime<Desk>) {
    let mut records = running::<3>();
    // A document mirror's logical record may have no terminal activation.
    // Its exact record/optional activation must still match on reopening.
    records[1] = record(2, ResourceKind::AccessibilityTree);
    let mut arrangement = doc(split(1, 2));
    arrangement.add_group("other".to_owned(), id(3));
    fixture(&records, &arrangement)
}

fn replaced_members(commands: &[Command]) -> Vec<ResourceKey> {
    use phux_client_core::layout::wire::wire_leaves;
    use phux_protocol::wire::frame::EntryTarget;
    commands
        .iter()
        .rev()
        .find_map(|command| match command {
            Command::ArrangementReplace { document, .. } => Some(
                document
                    .groups
                    .iter()
                    .flat_map(|group| wire_leaves(&group.tree))
                    .filter_map(|entry| match entry.target {
                        EntryTarget::Member(key) => Some(key),
                        _ => None,
                    })
                    .collect(),
            ),
            _ => None,
        })
        .expect("the restoration document")
}

fn close_mixed(rt: &mut Runtime<Desk>, tab: bool) {
    rt.update(|desk, _| {
        if tab {
            desk.close_tab(0);
        } else {
            desk.close_now(&id(1));
        }
    });
    step(rt);
}

#[test]
fn closing_a_terminal_in_a_mixed_group_restores_the_unchanged_document() {
    let (client, mut rt) = mixed();
    close_mixed(&mut rt, false);
    assert!(rt.state.recently_closed(&id(1)));
    outbound(&client);
    rt.state.reopen_closed_tab();
    assert_eq!(focus(&rt), Some(id(1)));
    assert_eq!(
        replaced_members(&sent_commands(&client)),
        [key(1), key(2), key(3)]
    );
    assert!(!rt.state.recently_closed(&id(1)));
}

#[test]
fn a_whole_mixed_tab_does_not_restore_the_document_it_deliberately_dismissed() {
    let (client, mut rt) = mixed();
    close_mixed(&mut rt, true);
    assert_eq!(
        focus(&rt),
        Some(id(3)),
        "not the deliberately dismissed mirror"
    );
    // No organization operation has been acknowledged: the held document
    // still includes the mirror even though its hide was already submitted.
    let held = client
        .organization()
        .arrangement_document(&session())
        .unwrap()
        .2;
    assert!(leaves(held.groups[0].state.tree.as_ref().unwrap()).contains(&id(2)));
    assert!(rt.state.recently_closed(&id(1)));
    outbound(&client);
    rt.state.reopen_closed_tab();
    assert_eq!(focus(&rt), Some(id(1)));
    assert_eq!(replaced_members(&sent_commands(&client)), [key(1), key(3)]);
    assert!(!rt.state.recently_closed(&id(1)));
}

#[test]
fn mixed_resource_and_whole_tab_closes_keep_the_original_grace_deadline() {
    for tab in [false, true] {
        let (client, mut rt) = mixed();
        close_mixed(&mut rt, tab);
        outbound(&client);
        rt.update(|desk, tx| {
            desk.clock = 10.0;
            desk.expire_closed_tabs(tx);
        });
        assert!(rt.state.recently_closed(&id(1)));
        assert_eq!(closes(&sent_commands(&client)), 0);
        rt.update(|desk, tx| {
            desk.clock = 1.0 + crate::desk::tabs::GRACE + 0.1;
            desk.expire_closed_tabs(tx);
        });
        let commands = sent_commands(&client);
        assert_eq!(
            closes(&commands),
            1,
            "only the terminal expires: {commands:?}"
        );
        assert!(commands.iter().all(|command| !matches!(
            command, Command::ResourceTerminate { target, .. } if target.resource != id(1)
        )));
        assert!(!rt.state.recently_closed(&id(1)));
    }
}

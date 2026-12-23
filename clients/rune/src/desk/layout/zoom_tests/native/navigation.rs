//! Navigation and layout actions resolve a displayed native conversation
//! through its arrangement terminal, and moves carry that view with them.
use super::*;
use crate::desk::Pending;
use phux_client_core::layout::wire::{HandleMap, from_protocol};
use phux_client_core::org_ops::OrgOutcome;
use phux_client_runtime::session_order::{self, SESSION_ORDER_KEY};
use phux_protocol::ids::{
    ArrangementKey, AuthorityId, ResourceKey, ResourceKind, Revision, SessionId, SessionKey,
    WindowId,
};
use phux_protocol::wire::frame::{
    Command, CommandValue, Committed, FrameKind, OrganizationPage, ResourceRecord, Scope,
    SessionRecord,
};
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};

fn session_key(n: u8) -> SessionKey {
    SessionKey::new([n; 16]).expect("session key")
}

#[test]
fn cycling_in_session_steps_from_the_displayed_native_owners_place() {
    let mut rt = native_window();
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(42), "phux")));
    assert_eq!(shown(&rt), Some(id(42)));

    go(&mut rt, |rt| rt.update(|d, _| d.cycle_in_session(1)));
    assert_eq!(shown(&rt), Some(id(3)));

    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(42), "phux")));
    go(&mut rt, |rt| rt.update(|d, _| d.cycle_in_session(-1)));
    assert_eq!(shown(&rt), Some(id(1)));
}

#[test]
fn closing_other_panes_resolves_the_native_owners_tab_and_keeps_locks() {
    let mut rt = native_window();
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(42), "phux")));

    rt.update(|d, _| {
        d.connection.tabs.list[0].locked = true;
        d.close_other_panes();
    });
    assert!(rt.state.pending.is_none());
    assert!(crate::test_support::notice(&rt.state).contains("locked"));

    rt.update(|d, _| {
        d.connection.tabs.list[0].locked = false;
        d.settings.confirm_close = true;
        d.close_other_panes();
    });
    assert_eq!(rt.state.pending, Some(Pending::ClosePanes(vec![id(1)])));
    assert_eq!(shown(&rt), Some(id(42)));
}

#[test]
fn breaking_a_native_pane_to_a_tab_moves_its_layout_terminal() {
    let mut rt = native_window();
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(42), "phux")));
    let client = rt.state.connection.client.clone().expect("client");
    let _ = crate::wire_fixture::outbound(&client);

    rt.update(|d, _| d.break_pane_to_tab());
    let written = crate::wire_fixture::outbound(&client)
        .into_iter()
        .find_map(|frame| match frame {
            FrameKind::Command {
                command: Command::ArrangementReplace { document, .. },
                ..
            } => Some(document),
            _ => None,
        })
        .expect("arrangement written");
    let handles = HandleMap::from_pairs((1..=3u8).map(|n| {
        (
            ResourceKey::new([0x40 + n; 16]).expect("resource key"),
            Some(id(u32::from(n))),
        )
    }));
    let (doc, _) = from_protocol(&written, &handles);
    let groups: Vec<Vec<ResourceId>> = (doc.groups.iter())
        .map(|g| g.state.tree.iter().flat_map(leaves).collect())
        .collect();
    assert_eq!(groups, vec![vec![id(1)], vec![id(2)], vec![id(3)]]);
    assert_eq!(shown(&rt), Some(id(42)));
}

#[test]
fn moving_the_shown_session_uses_the_native_layout_owner() {
    let mut rt = native_window();
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(42), "phux")));
    let client = rt.state.connection.client.clone().expect("client");
    let _ = crate::wire_fixture::outbound(&client);

    rt.update(|d, tx| d.move_shown_session(1, tx));
    let order = crate::wire_fixture::outbound(&client)
        .into_iter()
        .find_map(|frame| match frame {
            FrameKind::SetMetadata {
                scope: Scope::Global,
                key,
                value,
                ..
            } if key == SESSION_ORDER_KEY => Some(session_order::decode(Some(value.as_slice()))),
            _ => None,
        })
        .expect("session order written");
    assert_eq!(order, vec![session_key(2), session_key(1), session_key(3)]);
}

fn add_second_session(client: &phux_client_runtime::Client) {
    use phux_client_runtime::control::ControlPlane;
    let key1 = session_key(1);
    let key2 = session_key(2);
    let arrangement = ArrangementKey::new([0x31; 16]).expect("arrangement key");
    let request = client
        .with_control(ControlPlane::refresh_organization)
        .expect("organization refresh");
    let records = (1..=3u32)
        .map(|n| {
            let byte = 0x40 + u8::try_from(n).expect("few terminals");
            ResourceRecord::new(
                ResourceKey::new([byte; 16]).expect("resource key"),
                key1,
                Revision::new(1),
            )
            .with_kind(ResourceKind::Terminal)
            .with_live(Some(id(n)))
        })
        .collect();
    let page = OrganizationPage::new(
        AuthorityId::new(crate::test_support::terminal::DURABLE_AUTHORITY).expect("authority"),
        Revision::new(3),
        0,
    )
    .with_sessions(vec![
        SessionRecord::new(key1, "budget", Revision::new(3))
            .with_live(Some(SessionId::new(1)))
            .with_members(3)
            .with_arrangement(Some(arrangement)),
        SessionRecord::new(key2, "s2", Revision::new(3)).with_live(Some(SessionId::new(2))),
    ])
    .with_resources(records);
    crate::wire_fixture::answer(
        client,
        request,
        CommandValue::OrganizationPage(Box::new(page)),
    );
    // Keyed destination selection resolves the durable key against the live
    // topology, so the second session must be in the client's snapshot too.
    let refresh = client
        .with_control(ControlPlane::refresh_topology)
        .expect("topology refresh");
    let window = WindowId::new(1);
    let snapshot = SessionSnapshot::new(SessionId::new(1), window, id(1))
        .with_sessions(vec![
            SessionInfo::new(SessionId::new(1), "budget").with_key(Some(key1)),
            SessionInfo::new(SessionId::new(2), "s2").with_key(Some(key2)),
        ])
        .with_windows(vec![
            WindowInfo::new(window, SessionId::new(1), "shell").with_active_resource(Some(id(1))),
        ])
        .with_resources(
            (1..=3u32)
                .map(|n| {
                    ResourceInfo::new(id(n), window, 80, 24).with_session(Some(SessionId::new(1)))
                })
                .collect(),
        );
    crate::wire_fixture::answer(client, refresh, CommandValue::State(snapshot));
}

#[test]
fn moving_a_tab_carries_focus_with_its_displayed_native_view() {
    let mut rt = native_window();
    let client = rt.state.connection.client.clone().expect("client");
    add_second_session(&client);
    let _ = crate::wire_fixture::outbound(&client);
    go(&mut rt, |rt| {
        rt.update(|d, _| {
            d.connection.view_epoch = client.connection_epoch();
            d.show(&id(42), "phux");
        });
    });
    assert_eq!(shown(&rt), Some(id(42)));
    let _ = crate::wire_fixture::outbound(&client);

    let tab = rt.state.connection.tabs.list[0].id;
    let to = session_key(2);
    rt.update(|d, _| d.move_sidebar_tab(tab, to));
    let operation = crate::wire_fixture::outbound(&client)
        .into_iter()
        .find_map(|frame| match frame {
            FrameKind::Command {
                command: Command::ResourceMoveMany { operation, .. },
                ..
            } => Some(operation),
            _ => None,
        })
        .expect("bulk move submitted");
    let outcome = OrgOutcome::Committed(Box::new(Committed::new(operation, Revision::new(4))));
    rt.update(|d, _| {
        assert!(d.sidebar_move_outcome(&client, operation, &outcome));
    });
    assert_eq!(client.selected_session(), Some(2));
    assert_eq!(shown(&rt), Some(id(42)));
    assert_eq!(
        rt.state
            .connection
            .wanted
            .as_ref()
            .map(|(wanted, _)| wanted),
        Some(&id(42))
    );
}

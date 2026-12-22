//! Cold launches through the browsing runtime (no initial attach), with real
//! organization/state replies and preferences shared only by these windows.
use super::*;
use crate::wire_fixture::{answer, bootstrap, caps, greeted, organization, request};
use phux_client_runtime::control::{ControlOptions, SessionRecovery};
use phux_protocol::caps::ServerFeatureExt::{Organization, SlotTabs};
use phux_protocol::ids::{ResourceId, Revision, SessionId, WindowId};
use phux_protocol::wire::frame::{
    Command, CommandValue, OrganizationPage, ResourceRecord, SessionRecord,
};
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot};
use std::{path::Path, sync::Arc};

fn open(path: &Path, authority: u8, key: u8, handle: u32, native: bool) -> (Arc<Client>, Desk) {
    let options = ControlOptions {
        session_recovery: SessionRecovery::CallerValidated,
        ..ControlOptions::default()
    };
    let (client, commands) = greeted(options, caps(&[Organization, SlotTabs]));
    let sid = SessionId::new(1);
    let other = SessionId::new(2);
    let session = SessionKey::new([key; 16]).unwrap();
    let newest = SessionKey::new([99; 16]).unwrap();
    let one = ResourceId::local(1);
    let pane = ResourceId::local(handle);
    let window = WindowId::new(1);
    let snapshot = SessionSnapshot::new(sid, window, one.clone())
        .with_sessions(vec![
            SessionInfo::new(sid, "work").with_key(Some(session)),
            SessionInfo::new(other, "newest").with_key(Some(newest)),
        ])
        .with_resources(
            vec![one.clone(), pane.clone()]
                .into_iter()
                .map(|id| ResourceInfo::new(id, window, 80, 24).with_session(Some(sid)))
                .collect(),
        );
    let rev = Revision::new(1);
    let org = OrganizationPage::new(AuthorityId::new([authority; 16]).unwrap(), rev, 0)
        .with_sessions(vec![
            SessionRecord::new(session, "work", rev)
                .with_live(Some(sid))
                .with_members(2),
            SessionRecord::new(newest, "newest", rev).with_live(Some(other)),
        ])
        .with_resources(
            [one.clone(), pane.clone()]
                .into_iter()
                .zip([1, 2])
                .map(|(id, n)| {
                    ResourceRecord::new(ResourceKey::new([n; 16]).unwrap(), session, rev)
                        .with_live(Some(id))
                })
                .collect(),
        );
    answer(
        &client,
        request(&commands, |c| matches!(c, Command::GetState { .. })).unwrap(),
        CommandValue::State(snapshot),
    );
    organization(&client, &commands, org);
    for (n, id) in [(1, one), (2, pane)] {
        bootstrap(&client, &id, [n, n], [80, 24], b"ready");
    }
    let mut desk = Desk::with_preferences(
        &crate::launch::Resolved::offline("browsing"),
        None,
        rune::prefs::Prefs::at(path),
    );
    if native {
        desk = desk.with_phone(true);
        desk.native = Some(crate::mobile::Platform::test());
    }
    desk.connection.client = Some(client.clone());
    desk.connection.status = client.status();
    desk.connection.topology = client.topology();
    desk.connection.seed_view_sources(&[1; 16], &[]);
    assert!(client.selected_session().is_none());
    (client, desk)
}

#[test]
fn pins_survive_relaunch_and_only_follow_the_original_authority_and_key() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("prefs.json");
    let (_, mut first) = open(&path, 1, 1, 2, false);
    let (_, mut background) = open(&path, 1, 1, 2, false);
    background.focus_changed(false);
    let owner = first.pin_authority().unwrap();
    let key = SessionKey::new([1; 16]).unwrap();
    first.set_session_pin(owner, key, true);
    background.focus_changed(true);
    assert_eq!(background.pinned_sessions(), [(owner, key, "work")]);
    let (_, mut reopened) = open(&path, 1, 1, 9, false);
    assert_eq!(reopened.pinned_sessions(), [(owner, key, "work")]);
    reopened.connection.topology.as_mut().unwrap().sessions[0].name = "renamed".into();
    assert_eq!(reopened.pinned_sessions(), [(owner, key, "renamed")]);
    for (authority, session, phone) in [(2, 1, false), (1, 2, false), (1, 1, true)] {
        let (_, mut other) = open(&path, authority, session, 9, phone);
        assert!(other.pinned_sessions().is_empty());
        other.set_session_pin(owner, key, false);
    }
    let (_, mut same) = open(&path, 1, 1, 9, false);
    assert_eq!(same.pinned_sessions().len(), 1);
    same.set_session_pin(owner, key, false);
    assert!(open(&path, 1, 1, 9, false).1.pinned_sessions().is_empty());
}

#[test]
fn pinned_session_visual_review_frames() {
    let directory = tempfile::tempdir().unwrap();
    let (client, mut desk) = open(&directory.path().join("prefs.json"), 1, 1, 2, false);
    desk.launch.session = Some("work".into());
    assert!(desk.settle_home(&client));
    desk.show(&ResourceId::local(2), "work");
    let size = (1000.0, 660.0);
    let mut rt = crate::test_support::app(desk, size, 1.0);
    crate::test_support::drive::settle(&mut rt);
    let key = SessionKey::new([1; 16]).unwrap();
    let shortcut = format!("sidebar-pin-{key}");
    rt.update(|d, tx| {
        d.toggle_palette();
        d.palette_query.replace_text("pin session");
        d.palette_edited();
        assert_eq!(
            d.palette_rows()[0].item.target,
            d.pin_command().unwrap().target
        );
        d.palette_run(None, tx);
    });
    crate::test_support::drive::settle(&mut rt);
    for id in ["sidebar-pinned-sessions", &shortcut] {
        assert!(crate::ui::element(&rt, id).focusable);
    }
    let gpu = crate::test_support::gpu();
    crate::test_support::server::paint(gpu, &mut rt, size, 1.0, "gallery", "pinned");
    for visible in [false, true] {
        let (x, y) = rt.find("sidebar-pinned-sessions").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        crate::test_support::drive::settle(&mut rt);
        assert_eq!(rt.find(&shortcut).is_some(), visible);
        assert_eq!(rt.state.pinned_sessions().len(), 1);
    }
    let (x, y) = rt.find(&shortcut).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    crate::test_support::drive::settle(&mut rt);
    assert_eq!(client.selected_session(), Some(1));
    let (x, y) = rt.find(&shortcut).unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    crate::test_support::drive::settle(&mut rt);
    let unpin = rt
        .elements()
        .into_iter()
        .find(|e| e.role == "menuitem" && e.label.as_deref() == Some("Unpin Session"))
        .unwrap();
    let (x, y) = rt.find(&unpin.key.unwrap()).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    crate::test_support::drive::settle(&mut rt);
    assert!(rt.find(&shortcut).is_none());
    assert_eq!(client.selected_session(), Some(1));
}

#[test]
fn relaunch_follows_authority_session_and_pane_on_phone_and_desktop() {
    for native in [true, false] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("prefs.json");
        let (client, mut first) = open(&path, 1, 1, 2, native);
        first.launch.session = Some("work".into());
        assert!(first.settle_home(&client));
        first.show(&ResourceId::local(2), "work");
        assert_eq!(
            first.connection.shown.as_ref().unwrap().resource,
            ResourceId::local(2)
        );
        first.focus_changed(false);
        drop(first);

        let (client, mut reopened) = open(&path, 1, 1, 9, native);
        if native {
            reopened.launch.session = Some("newest".into());
            reopened.link.prefer_remembered = true;
        }
        let mut runtime = crate::test_support::app(reopened, (800.0, 600.0), 1.0);
        runtime.update(|desk, tx| {
            desk.poll(1.0, tx);
        });
        assert_eq!(client.selected_session(), Some(1));
        assert_eq!(
            runtime.state.connection.shown.as_ref().unwrap().resource,
            ResourceId::local(9)
        );

        // A missing resource falls back inside the saved session. The
        // old terminal handle is still in the roster but now has a new key.
        let (client, mut missing) = open(&path, 1, 1, 2, native);
        let org = client.organization();
        let mut records = org.resources().to_vec();
        records[1].key = ResourceKey::new([7; 16]).unwrap();
        let page = OrganizationPage::new(org.authority().unwrap(), Revision::new(2), 0)
            .with_sessions(org.sessions().to_vec())
            .with_resources(records);
        answer(
            &client,
            client
                .with_control(phux_client_runtime::control::ControlPlane::refresh_organization)
                .unwrap(),
            CommandValue::OrganizationPage(Box::new(page)),
        );
        missing.connection.topology = client.topology();
        assert!(missing.settle_home(&client));
        assert!(missing.open_wanted(&client));
        assert_eq!(client.selected_session(), Some(1));
        assert_eq!(
            missing.connection.shown.as_ref().unwrap().resource,
            ResourceId::local(1)
        );

        for (owner, key) in [(2, 1), (1, 3)] {
            let (client, mut stale) = open(&path, owner, key, 2, native);
            stale.prefs.set("last_session", "work").unwrap();
            if owner == 1 {
                stale.link.prefer_remembered = true;
                stale.launch.session = Some("work".into());
            }
            assert!(stale.settle_home(&client));
            assert_eq!(
                client.selected_session(),
                Some(2),
                "fallback, never the reused name or handle"
            );
        }
        let (client, mut explicit) = open(&path, 1, 1, 9, native);
        explicit.launch.session = Some("newest".into());
        assert!(explicit.settle_home(&client));
        assert_eq!(client.selected_session(), Some(2));
    }
}

#[test]
fn returning_to_a_window_records_its_unchanged_pane_for_the_next_launch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("prefs.json");
    let (_, mut a) = open(&path, 1, 1, 2, false);
    a.show(&ResourceId::local(2), "work");
    a.focus_changed(false);
    let (b_client, mut b) = open(&path, 1, 1, 2, false);
    b.show(&ResourceId::local(1), "work");
    b.remember_place(&b_client);

    let next_focus = || {
        let (client, mut fresh) = open(&path, 1, 1, 2, false);
        assert!(fresh.settle_home(&client));
        assert!(fresh.open_wanted(&client));
        fresh.connection.shown.as_ref().unwrap().resource.clone()
    };
    assert_eq!(next_focus(), ResourceId::local(1));
    b.focus_changed(false);
    a.focus_changed(true);
    assert_eq!(next_focus(), ResourceId::local(2));
}

#[test]
fn a_failed_save_is_retried_without_writing_on_every_frame() {
    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().join("blocked");
    std::fs::write(&parent, b"not a directory").unwrap();
    let path = parent.join("prefs.json");
    let (client, mut first) = open(&path, 1, 1, 2, false);
    first.show(&ResourceId::local(2), "work");
    first.remember_place(&client);
    assert!(first.link.saved_place.is_none());
    assert!(first.link.place_retry_at.is_some());
    std::fs::remove_file(&parent).unwrap();
    first.remember_place(&client);
    assert!(!parent.exists(), "a second frame observes the backoff");
    first.link.place_retry_at = Some(std::time::Instant::now());
    first.remember_place(&client);
    assert!(first.link.saved_place.is_some());
    let (client, mut fresh) = open(&path, 1, 1, 9, false);
    assert!(fresh.settle_home(&client));
    assert!(fresh.open_wanted(&client));
    assert_eq!(
        fresh.connection.shown.as_ref().unwrap().resource,
        ResourceId::local(9)
    );
}

/// New Window makes a session. The name it picked before this window knew
/// what the server has may be taken: it takes another, never that session.
#[test]
fn a_new_window_never_opens_an_existing_session() {
    let dir = tempfile::tempdir().unwrap();
    let (client, mut desk) = open(&dir.path().join("prefs.json"), 1, 1, 2, false);
    desk.launch.session = Some("work".into());
    desk.machines.makes_session = true;
    assert!(desk.settle_home(&client));
    assert_eq!(client.selected_session(), None);
    let made = (crate::wire_fixture::outbound(&client).into_iter()).find_map(|frame| match frame {
        phux_protocol::wire::frame::FrameKind::Command {
            command: Command::SessionCreate { name, .. },
            ..
        } => Some(name),
        _ => None,
    });
    assert!(made.is_some_and(|name| name != "work" && name != "newest"));
}

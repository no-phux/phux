//! A phone back on a restarted server brings its panes back by itself.

use std::sync::Arc;

use phux_client_runtime::Client;
use phux_client_runtime::control::{ControlOptions, Status, Topology};
use phux_protocol::caps::{ServerFeatureExt, ServerFeatureExt2, ServerFeatureExt2Set};
use phux_protocol::ids::{
    ActivationId, AuthorityId, ResourceId, ResourceKey, Revision, ServerInstance, SessionId,
    SessionKey, WindowId,
};
use phux_protocol::wire::frame::{
    ActivationInfo, AttachTarget, Command, CommandResult, CommandValue, ExecState, FrameKind,
    OrganizationPage, Outcome, ResourceRecord, SessionRecord,
};
use phux_protocol::wire::info::{SessionInfo, SessionSnapshot};
use rune::Tx;

use super::Standing;
use crate::desk::Desk;
use crate::wire_fixture::outbound as sent;

fn key() -> SessionKey {
    SessionKey::new([1; 16]).unwrap()
}

/// The selected session `work`, whose two terminals a server restart ended,
/// in the phone form when `phone`. No process or socket.
fn restarted(phone: bool) -> (Arc<Client>, Desk) {
    let (client, asked) = crate::wire_fixture::greeted(
        ControlOptions::default(),
        crate::wire_fixture::caps(&[ServerFeatureExt::Organization]).with_features_ext2(
            ServerFeatureExt2Set::with(&[ServerFeatureExt2::ArchivedLaunchAdmission]),
        ),
    );
    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(0))
        .with_sessions(vec![SessionInfo::new(SessionId::new(1), "work")]);
    let ended = |n: u8| {
        let activation = ActivationInfo::new(
            ActivationId::new(u64::from(n)),
            ServerInstance::new([2; 16]),
            ExecState::Completed,
        )
        .with_outcome(Some(Outcome::Unobserved));
        ResourceRecord::new(ResourceKey::new([n; 16]).unwrap(), key(), Revision::new(1))
            .with_activation(Some(activation))
    };
    let page = OrganizationPage::new(AuthorityId::new([1; 16]).unwrap(), Revision::new(1), 0)
        .with_sessions(vec![
            SessionRecord::new(key(), "work", Revision::new(1))
                .with_members(2)
                .with_live(Some(SessionId::new(1))),
        ])
        .with_resources(vec![ended(1), ended(2)]);
    for frame in asked {
        let FrameKind::Command {
            request_id,
            command,
        } = frame
        else {
            continue;
        };
        let result = match command {
            Command::GetState { .. } => {
                CommandResult::OkWith(CommandValue::State(snapshot.clone()))
            }
            Command::GetOrganization { .. } => {
                CommandResult::OkWith(CommandValue::OrganizationPage(Box::new(page.clone())))
            }
            _ => continue,
        };
        client
            .feed(FrameKind::CommandResult { request_id, result })
            .unwrap();
    }
    client.attach_session(AttachTarget::ByName("work".into()));
    let mut desk = crate::test_support::window().with_phone(phone);
    desk.connection.client = Some(client.clone());
    desk.connection.status = Status::Attached;
    desk.connection.topology = Some(Topology::from_snapshot(&snapshot));
    for session in &mut desk.connection.topology.as_mut().unwrap().sessions {
        session.key = Some(key());
    }
    let _ = sent(&client);
    (client, desk)
}

/// Organization operations waiting on the server: a relaunch is one.
fn relaunches(client: &Client) -> usize {
    client.with_control(|c| c.pending_organization_operations().count())
}

#[test]
fn a_phone_restores_what_a_restart_ended_without_a_tap() {
    let (client, mut desk) = restarted(true);
    assert_eq!(desk.standing(), Standing::Ended(2), "the server says so");
    desk.tend_link(&mut Tx::default());
    assert_eq!(relaunches(&client), 2, "both terminals start again");
    assert_eq!(desk.standing(), Standing::Restoring(2), "and it says so");

    desk.tend_link(&mut Tx::default());
    assert_eq!(relaunches(&client), 2, "once a connection");
}

#[test]
fn a_desktop_still_offers_restore() {
    let (client, mut desk) = restarted(false);
    desk.tend_link(&mut Tx::default());
    assert_eq!(relaunches(&client), 0);
    assert_eq!(desk.standing(), Standing::Ended(2));
}

#[test]
fn restoring_forgets_a_request_for_a_terminal_from_before_the_restart() {
    let (client, mut desk) = restarted(true);
    // The window was showing `@1` when the server went down; the restarted
    // server numbers its restored terminals from `@1` again.
    let old = ResourceId::local(1);
    let intent = crate::desk::view_intent::ViewIntent::new(&client, &old, Some(vec![9; 16]), 0);
    desk.connection.view_intents.insert(old.clone(), intent);
    desk.connection.wanted = Some((old.clone(), std::time::Instant::now()));
    desk.restore_session();
    assert!(!desk.connection.view_intents.contains_key(&old));
    assert_eq!(
        desk.connection.wanted, None,
        "the restored terminal is chosen afresh"
    );
}

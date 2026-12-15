use super::*;
use phux_client_runtime::control::ControlOptions;
use phux_protocol::{
    caps::{ServerFeature, ServerFeatureExt, ServerFeatureSet},
    ids::{
        ActivationId, AuthorityId, ResourceKey, Revision, ServerInstance, SessionId, SessionKey,
        WindowId,
    },
    wire::{
        frame::{
            ActivationInfo, AttachTarget, Command, CommandResult, CommandValue, ExecState,
            FrameKind, OrganizationPage, ResourceRecord,
        },
        info::{ResourceInfo, SessionSnapshot},
    },
};

use crate::test_support::window as desk;

fn connected(desk: &mut Desk) {
    let options = ControlOptions {
        attach: Some(AttachTarget::ByName("work".into())),
        viewport: (80, 24),
        ..ControlOptions::default()
    };
    let caps = crate::wire_fixture::caps(&[ServerFeatureExt::Organization]).with_features(
        ServerFeatureSet::with(&[ServerFeature::FileUpload, ServerFeature::AcknowledgedInput]),
    );
    let (client, frames) = crate::wire_fixture::greeted(options, caps);
    let attach = crate::wire_fixture::attach_id(&frames).unwrap();
    let session = SessionKey::new([1; 16]).unwrap();
    let records = [1, 3]
        .into_iter()
        .map(|n| {
            ResourceRecord::new(
                ResourceKey::new([n; 16]).unwrap(),
                session,
                Revision::new(1),
            )
            .with_live(Some(ResourceId::local(u32::from(n))))
            .with_activation(Some(ActivationInfo::new(
                ActivationId::new(1),
                ServerInstance::new([1; 16]),
                ExecState::Running,
            )))
        })
        .collect();
    let page = OrganizationPage::new(AuthorityId::new([1; 16]).unwrap(), Revision::new(1), 0)
        .with_resources(records);
    crate::wire_fixture::organization(&client, &frames, page);
    let resources = [1, 3].into_iter().map(|n| {
        ResourceInfo::new(ResourceId::local(n), WindowId::new(1), 80, 24)
            .with_session(Some(SessionId::new(1)))
    });
    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(1))
        .with_resources(resources.collect());
    crate::wire_fixture::attached(&client, attach, snapshot);
    for n in [1, 3] {
        let terminal = ResourceId::local(n);
        crate::wire_fixture::bootstrap(
            &client,
            &terminal,
            [u64::from(n), 1],
            [80, 24],
            b"test fixture",
        );
    }
    client
        .feed(FrameKind::AttachReady { attach_id: attach })
        .unwrap();
    desk.connection.client = Some(client);
}

fn taken(desk: &mut Desk, terminal: u32, shot: Shot) {
    if desk.connection.client.is_none() {
        connected(desk);
    }
    let destination = desk
        .connection
        .client
        .as_ref()
        .unwrap()
        .with_control(|control| {
            control
                .private_upload_destination(&ResourceId::local(terminal))
                .unwrap()
        });
    desk.connection.capture = Some(Capture {
        terminal: ResourceId::local(terminal),
        server: desk.link.server,
        destination,
        done: Arc::new(Mutex::new(Some(shot))),
        picker: screenshot::Picker::default(),
        worker: None,
    });
}

#[test]
fn a_screenshot_uploads_for_the_terminal_it_was_taken_for() {
    let mut desk = desk();
    connected(&mut desk);
    taken(&mut desk, 3, Shot::Taken(b"\x89PNG".to_vec()));
    assert!(desk.finish_screenshot());
    assert!(desk.connection.capture.is_none());
    assert_eq!(desk.connection.uploads.len(), 1);
    assert_eq!(desk.connection.uploads[0].terminal, ResourceId::local(3));
}

#[test]
fn a_cancel_says_nothing() {
    let mut desk = desk();
    connected(&mut desk);
    taken(&mut desk, 1, Shot::Cancelled);
    assert!(!desk.finish_screenshot());
    assert!(desk.connection.capture.is_none(), "the next one may start");
    assert!(desk.notice.is_none());
    assert!(desk.connection.uploads.is_empty());
}

#[test]
fn a_failure_is_heard() {
    let mut desk = desk();
    taken(&mut desk, 1, Shot::Failed("no picker".into()));
    assert!(desk.finish_screenshot());
    assert!(desk.notice.is_some());
}

#[test]
fn a_screenshot_never_follows_the_window_to_another_server() {
    let mut desk = desk();
    connected(&mut desk);
    taken(&mut desk, 1, Shot::Taken(b"\x89PNG".to_vec()));
    desk.left_server();
    assert!(desk.finish_screenshot());
    assert!(desk.connection.uploads.is_empty());
    assert!(desk.notice.is_some(), "the person hears why");
}

#[test]
fn an_unfinished_capture_waits() {
    let mut desk = desk();
    taken(&mut desk, 1, Shot::Cancelled);
    *desk
        .connection
        .capture
        .as_ref()
        .unwrap()
        .done
        .lock()
        .unwrap() = None;
    assert!(!desk.finish_screenshot());
    assert!(desk.connection.capture.is_some());
    desk.screenshot();
    assert!(desk.notice.is_some(), "one at a time, and said so");
}

#[test]
fn no_terminal_no_picker() {
    let mut desk = desk();
    desk.screenshot();
    assert!(desk.connection.capture.is_none());
    assert!(desk.notice.is_some());
}

#[test]
fn replacing_the_connection_drops_its_capture() {
    for policy in [
        crate::desk::link::Replacement::Retry,
        crate::desk::link::Replacement::Machine,
    ] {
        let mut desk = desk();
        taken(&mut desk, 1, Shot::Taken(b"\x89PNG".to_vec()));
        desk.replace_connection(policy);
        assert!(desk.connection.capture.is_none());
        assert!(!desk.finish_screenshot(), "nothing left to send");
        assert!(desk.connection.uploads.is_empty());
    }
}

#[test]
fn a_capture_finishing_after_disconnect_never_queues_private_bytes() {
    let mut desk = desk();
    taken(&mut desk, 1, Shot::Taken(vec![7]));
    let client = desk.connection.client.clone().unwrap();
    client.with_control(|control| control.connection_lost(None));
    let _ = client.take_outbound();
    assert!(desk.finish_screenshot());
    assert!(client.take_outbound().is_empty());
    let receipts =
        client.with_control(phux_client_runtime::control::ControlPlane::take_file_upload_receipts);
    assert_eq!(receipts.len(), 1);
    assert_eq!(
        receipts[0].outcome,
        phux_client_runtime::control::FileUploadOutcome::Refused
    );
}

#[test]
fn delayed_private_path_delivery_never_targets_another_connection() {
    let mut desk = desk();
    taken(&mut desk, 1, Shot::Cancelled);
    let capture = desk.connection.capture.take().unwrap();
    let client = desk.connection.client.clone().unwrap();
    client.with_control(|control| {
        control.connection_lost(None);
        control.connection_opened();
    });
    let _ = client.take_outbound();
    assert!(!desk.deliver_private_image(&capture.destination, "/private/image.png "));
    assert!(client.take_outbound().is_empty());
    assert!(desk.connection.pastes.is_empty());
}

#[test]
fn a_completed_upload_receipt_cannot_paste_after_the_connection_changes() {
    use phux_protocol::wire::frame::FileUploadAck;

    let mut desk = desk();
    taken(&mut desk, 1, Shot::Taken(vec![7]));
    let client = desk.connection.client.clone().unwrap();
    let _ = client.take_outbound();
    assert!(desk.finish_screenshot());
    let request = client
        .take_outbound()
        .iter()
        .find_map(|bytes| match FrameKind::decode(bytes).unwrap().0 {
            FrameKind::Command {
                request_id,
                command: Command::PutFile { .. },
            } => Some(request_id),
            _ => None,
        })
        .unwrap();
    client
        .feed(FrameKind::CommandResult {
            request_id: request,
            result: CommandResult::OkWith(CommandValue::FileUpload(FileUploadAck {
                next_offset: 1,
                path: Some("/private/image.png".into()),
            })),
        })
        .unwrap();
    client.with_control(|control| {
        control.connection_lost(None);
        control.connection_opened();
    });
    let _ = client.take_outbound();
    assert!(desk.finish_uploads(&client));
    assert!(client.take_outbound().is_empty());
    assert!(desk.connection.uploads.is_empty());
    assert!(desk.connection.pastes.is_empty());
    assert!(desk.notice.as_ref().unwrap().text.contains("not pasted"));
}

#[test]
fn a_success_types_once_to_the_original_pane_without_focus_or_replay() {
    let mut desk = desk();
    taken(&mut desk, 1, Shot::Cancelled);
    let capture = desk.connection.capture.take().unwrap();
    let client = desk.connection.client.clone().unwrap();
    let _ = client.take_outbound();
    assert!(client.input_ready(&ResourceId::local(1)));
    assert!(desk.deliver_private_image(&capture.destination, "/private/image.png "));
    let frames: Vec<_> = client
        .take_outbound()
        .iter()
        .map(|bytes| FrameKind::decode(bytes).unwrap().0)
        .collect();
    assert!(
        matches!(&frames[..], [FrameKind::InputPaste { terminal_id, .. }] if terminal_id == &ResourceId::local(1))
    );
    assert!(
        desk.connection.shown.is_none(),
        "delivery never takes focus"
    );
    assert!(
        desk.connection.pastes.is_empty(),
        "no private path in reconnect journal"
    );
    client.with_control(|control| {
        control.connection_lost(None);
        control.connection_opened();
    });
    assert!(client.take_outbound().iter().all(|bytes| !matches!(
        FrameKind::decode(bytes).unwrap().0,
        FrameKind::InputPaste { .. }
            | FrameKind::Command {
                command: Command::ApplyInput { .. },
                ..
            }
    )));
}

//! Refusals, detaches, unconsumed frames, and upload replay across reconnects.

use super::*;

#[test]
fn refusals_are_terminal_and_a_requested_detach_closes() {
    // Another major is a different compatibility line.
    let mut plane = ControlPlane::new(std::time::Instant::now(), ControlOptions::default());
    plane.connection_opened();
    plane.take_outbound();
    let mut other_major = hello_ok(PROTOCOL_VERSION.patch);
    if let FrameKind::HelloOk { protocol_major, .. } = &mut other_major {
        *protocol_major = PROTOCOL_VERSION.major.wrapping_add(1);
    }
    assert!(matches!(
        plane.feed(other_major),
        Err(ControlError::Refused(_))
    ));

    // An older or newer patch on the same major is the same line.
    let _interoperates = opened(
        ControlOptions::default(),
        hello_ok(PROTOCOL_VERSION.patch.wrapping_add(1)),
    );

    let mut plane = ControlPlane::new(std::time::Instant::now(), ControlOptions::default());
    plane.connection_opened();
    assert!(matches!(
        plane.feed(FrameKind::AttachReady { attach_id: 1 }),
        Err(ControlError::Protocol(_))
    ));

    let (mut plane, _) = negotiated();
    assert!(matches!(
        plane.feed(FrameKind::Detached {
            reason: Some(DetachReason::ProtocolError),
            message: "bad frame".to_owned(),
        }),
        Err(ControlError::Refused(_))
    ));

    // A refused HELLO stops retrying like a violation.
    let (mut plane, _) = negotiated();
    assert!(matches!(
        plane.feed(FrameKind::Detached {
            reason: Some(DetachReason::AuthenticationFailed),
            message: "policy denied".to_owned(),
        }),
        Err(ControlError::Refused(_))
    ));

    let (mut plane, _) = negotiated();
    assert!(matches!(
        plane.feed(FrameKind::Error {
            request_id: None,
            code: ErrorCode::VersionIncompatible,
            message: String::new(),
        }),
        Err(ControlError::Refused(_))
    ));
    assert!(plane.take_events().iter().any(|event| matches!(
        event,
        Event::ServerError {
            code: ErrorCode::VersionIncompatible,
            ..
        }
    )));

    let (mut plane, _) = negotiated();
    plane.detach();
    assert!(matches!(
        decode(&plane.take_outbound()[0]),
        FrameKind::Detach
    ));
    assert!(matches!(
        plane.feed(FrameKind::Detached {
            reason: Some(DetachReason::Requested),
            message: String::new(),
        }),
        Err(ControlError::Closed)
    ));
    assert_eq!(plane.status(), Status::Closed);
}

#[test]
fn frames_the_plane_does_not_consume_reach_a_binding_and_commands_correlate() {
    let (mut plane, _) = negotiated();
    plane
        .feed(FrameKind::MetadataValue {
            request_id: 5,
            value: None,
        })
        .expect("unconsumed frame");
    let events = plane.take_events();
    assert!(events.iter().any(|event| matches!(
        event,
        Event::Frame(frame) if matches!(**frame, FrameKind::MetadataValue { request_id: 5, .. })
    )));

    let request_id = plane.send_command(Command::GetState {
        scope: phux_protocol::wire::frame::StateScope::Server,
    });
    plane.reply(request_id, phux_protocol::wire::frame::CommandResult::Ok);
    assert!(plane.take_events().iter().any(|event| matches!(
        event,
        Event::CommandResult { request_id: id, .. } if *id == request_id
    )));
}

#[test]
fn file_upload_replays_the_same_chunk_after_a_reconnect() {
    let mut plane = opened(
        ControlOptions::default(),
        hello_ok_with(&[ServerFeature::FileUpload]),
    );
    plane.take_outbound();

    let transfer_id = plane.put_file(terminal(), "png".to_owned(), b"image".to_vec());
    let first = plane.take_outbound();
    let FrameKind::Command {
        request_id: first_request,
        command:
            Command::PutFile {
                upload_id,
                offset,
                data,
                final_chunk,
                ..
            },
    } = decode(&first[0])
    else {
        panic!("upload command");
    };
    assert_eq!(offset, 0);
    assert_eq!(&data[..], b"image");
    assert!(final_chunk);

    plane.connection_lost(Some("reset".to_owned()));
    reopen(&mut plane, hello_ok_with(&[ServerFeature::FileUpload]));
    let replay = plane.take_outbound();
    let FrameKind::Command {
        request_id: replay_request,
        command:
            Command::PutFile {
                upload_id: replay_id,
                offset: replay_offset,
                data: replay_data,
                ..
            },
    } = decode(replay.last().expect("replayed upload"))
    else {
        panic!("replayed upload command");
    };
    assert_ne!(first_request, replay_request);
    assert_eq!(upload_id, replay_id, "retry-stable secret upload id");
    assert_eq!(replay_offset, 0);
    assert_eq!(&replay_data[..], b"image");

    plane
        .feed(FrameKind::CommandResult {
            request_id: replay_request,
            result: CommandResult::OkWith(CommandValue::FileUpload(
                phux_protocol::wire::frame::FileUploadAck {
                    next_offset: 5,
                    path: Some("/tmp/image.png".to_owned()),
                },
            )),
        })
        .expect("upload ack");
    assert_eq!(
        plane.take_file_upload_receipts(),
        vec![phux_client_runtime::control::FileUploadReceipt {
            transfer_id,
            outcome: FileUploadOutcome::Completed,
            path: Some("/tmp/image.png".to_owned()),
            code: None,
            message: String::new(),
        }]
    );
}

fn hello_ok_from(server: [u8; 16], features: &[ServerFeature]) -> FrameKind {
    phux_wire_fixtures::HelloOk::new(server, phux_wire_fixtures::l3_caps())
        .features(ServerFeatureSet::with(features))
        .build()
}

fn put_file_commands(plane: &mut ControlPlane) -> Vec<Command> {
    commands(plane)
        .into_iter()
        .filter_map(|(_, command)| match command {
            command @ Command::PutFile { .. } => Some(command),
            _ => None,
        })
        .collect()
}

#[test]
fn an_ordinary_upload_replays_on_the_same_server_incarnation_only() {
    let features = [ServerFeature::FileUpload];
    let mut plane = opened(ControlOptions::default(), hello_ok_from([1; 16], &features));
    plane.take_outbound();
    let transfer_id = plane.put_file(terminal(), "png".to_owned(), b"image".to_vec());
    assert_eq!(put_file_commands(&mut plane).len(), 1);

    plane.connection_lost(Some("reset".to_owned()));
    reopen(&mut plane, hello_ok_from([1; 16], &features));
    assert_eq!(put_file_commands(&mut plane).len(), 1);
    assert!(plane.take_file_upload_receipts().is_empty());
    assert_ne!(transfer_id, 0);
}

#[test]
fn losing_upload_support_distinguishes_attempted_and_unsent_files() {
    let features = [ServerFeature::FileUpload];
    let mut plane = opened(ControlOptions::default(), hello_ok_from([1; 16], &features));
    plane.take_outbound();
    let attempted = plane.put_file(terminal(), "png".to_owned(), b"first".to_vec());
    assert_eq!(put_file_commands(&mut plane).len(), 1);
    plane.connection_lost(Some("reset".to_owned()));
    let unsent = plane.put_file(terminal(), "png".to_owned(), b"second".to_vec());

    reopen(&mut plane, hello_ok_from([1; 16], &[]));
    assert!(put_file_commands(&mut plane).is_empty());
    let receipts = plane.take_file_upload_receipts();
    assert_eq!(receipts.len(), 2);
    assert_eq!(receipts[0].transfer_id, attempted);
    assert_eq!(receipts[0].outcome, FileUploadOutcome::Unknown);
    assert_eq!(receipts[1].transfer_id, unsent);
    assert_eq!(receipts[1].outcome, FileUploadOutcome::Refused);
    assert!(receipts.iter().all(|receipt| receipt.path.is_none()));
}

#[test]
fn an_ordinary_upload_never_replays_against_a_restarted_server() {
    let features = [ServerFeature::FileUpload];
    let mut plane = opened(ControlOptions::default(), hello_ok_from([1; 16], &features));
    plane.take_outbound();
    let transfer_id = plane.put_file(terminal(), "png".to_owned(), b"image".to_vec());
    assert_eq!(put_file_commands(&mut plane).len(), 1);

    plane.connection_lost(Some("reset".to_owned()));
    reopen(&mut plane, hello_ok_from([2; 16], &features));
    assert!(
        put_file_commands(&mut plane).is_empty(),
        "a recycled terminal id on another incarnation is not the upload destination"
    );
    let receipts = plane.take_file_upload_receipts();
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0].transfer_id, transfer_id);
    assert_eq!(receipts[0].outcome, FileUploadOutcome::Unknown);
    assert!(receipts[0].path.is_none());
    assert!(receipts[0].message.contains("server restarted"));

    plane.put_file(terminal(), "png".to_owned(), b"new".to_vec());
    assert_eq!(put_file_commands(&mut plane).len(), 1);
}

#[test]
fn an_unsent_upload_is_refused_when_the_server_restarts() {
    let features = [ServerFeature::FileUpload];
    let mut plane = opened(ControlOptions::default(), hello_ok_from([1; 16], &features));
    plane.take_outbound();
    plane.connection_lost(Some("reset".to_owned()));
    let transfer_id = plane.put_file(terminal(), "png".to_owned(), b"image".to_vec());
    assert!(put_file_commands(&mut plane).is_empty());

    reopen(&mut plane, hello_ok_from([2; 16], &features));
    assert!(put_file_commands(&mut plane).is_empty());
    let receipts = plane.take_file_upload_receipts();
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0].transfer_id, transfer_id);
    assert_eq!(receipts[0].outcome, FileUploadOutcome::Refused);
    assert!(receipts[0].path.is_none());
}

#[test]
fn an_upload_admitted_before_the_first_hello_binds_to_the_first_server() {
    let features = [ServerFeature::FileUpload];
    let mut plane = ControlPlane::new(std::time::Instant::now(), ControlOptions::default());
    plane.connection_opened();
    plane.take_outbound();
    plane.put_file(terminal(), "png".to_owned(), b"image".to_vec());
    assert!(put_file_commands(&mut plane).is_empty());

    plane.feed(hello_ok_from([3; 16], &features)).unwrap();
    assert_eq!(put_file_commands(&mut plane).len(), 1);
    plane.connection_lost(Some("reset".to_owned()));
    reopen(&mut plane, hello_ok_from([3; 16], &features));
    assert_eq!(put_file_commands(&mut plane).len(), 1);
}

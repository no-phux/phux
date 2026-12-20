//! Phone session creation and cold-open responsiveness (`phux-4hqmt.3`):
//! instant switch cover on tap, fast seed-pane subscribe + resize from the
//! `SessionCreate` receipt without waiting for the topology reread, and
//! ahead-of-frame resize on a cold browsing attach.

use std::sync::Arc;

use phux_client_runtime::control::{ControlOptions, ControlPlane, Status};
use phux_client_runtime::{Client, Runtime};
use phux_protocol::caps::{
    ServerFeatureExt, ServerFeatureExt2, ServerFeatureExt2Set, ServerFeatureExtSet,
};
use phux_protocol::ids::{
    ActivationId, AuthorityId, OperationId, ResourceId, Revision, ServerInstance, SessionId,
    SessionKey, WindowId,
};
use phux_protocol::wire::frame::{
    AttachTarget, Command, CommandResult, CommandValue, Committed, FrameKind, LiveTarget,
    OrganizationPage, Refusal,
};
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};
use phux_wire_fixtures::{HelloOk, attached, bootstrap_frames, decode_one, l3_caps};

use super::*;

const SERVER: [u8; 16] = [0xAB; 16];

fn org_phone() -> (Arc<Client>, rune::Runtime<Desk>) {
    org_phone_with(&[])
}

/// [`org_phone`] on a server that also advertises `ext2`.
fn org_phone_with(ext2: &[ServerFeatureExt2]) -> (Arc<Client>, rune::Runtime<Desk>) {
    let client = Arc::new(Runtime::embedded(ControlOptions {
        attach: Some(AttachTarget::ByName("budget".into())),
        viewport: (0, 0),
        ..ControlOptions::default()
    }));
    client.with_control(ControlPlane::connection_opened);
    let _ = client.take_outbound();
    client
        .feed(
            HelloOk::new(SERVER, l3_caps())
                .features_ext(ServerFeatureExtSet::with(&[ServerFeatureExt::Organization]))
                .features_ext2(ServerFeatureExt2Set::with(
                    &[&[ServerFeatureExt2::SessionEnsure], ext2].concat(),
                ))
                .build(),
        )
        .expect("HELLO_OK");
    let frames = crate::wire_fixture::outbound(&client);
    let attach_id = frames
        .iter()
        .find_map(|frame| match frame {
            FrameKind::Attach { attach_id, .. } => Some(*attach_id),
            _ => None,
        })
        .expect("initial attach");
    let org_req = crate::wire_fixture::organization_request(&frames).expect("org seed");
    let phone = Phone {
        stage: [393.0, 760.0],
        ..Phone::default()
    };
    let mut desk = crate::test_support::window();
    let (init_cols, init_rows) = desk
        .metrics()
        .fit(crate::desk::phone::refit::pane_area(phone.stage));

    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(1))
        .with_sessions(vec![SessionInfo::new(SessionId::new(1), "budget")])
        .with_windows(vec![
            WindowInfo::new(WindowId::new(1), SessionId::new(1), "shell")
                .with_active_resource(Some(ResourceId::local(1))),
        ])
        .with_resources(vec![
            ResourceInfo::new(ResourceId::local(1), WindowId::new(1), init_cols, init_rows)
                .with_session(Some(SessionId::new(1))),
        ]);
    client
        .feed(attached(attach_id, snapshot, 1))
        .expect("attached");
    for frame in bootstrap_frames(
        &ResourceId::local(1),
        [1, 1],
        [init_cols, init_rows],
        b"budget prompt\r\n",
    ) {
        client.feed(frame).expect("bootstrap");
    }
    client
        .feed(FrameKind::AttachReady { attach_id })
        .expect("attach ready");
    crate::wire_fixture::answer(
        &client,
        org_req,
        CommandValue::OrganizationPage(Box::new(OrganizationPage::new(
            AuthorityId::new([1; 16]).expect("authority"),
            Revision::new(1),
            0,
        ))),
    );
    let _ = client.take_outbound();

    let source = client
        .view_source(&ResourceId::local(1), Some(&SERVER), 1)
        .expect("home view source");
    let view = client.create_view(&source).expect("view");
    desk.connection.client = Some(Arc::clone(&client));
    desk.connection.seed_view_sources(&SERVER, &[source]);
    desk.connection.status = client.status();
    desk.connection.topology = client.topology();
    desk.connection.layout = Some(phux_client_core::layout::LayoutNode::Leaf(
        ResourceId::local(1),
    ));
    desk.connection.shown = Some(crate::desk::Shown {
        resource: ResourceId::local(1),
        view: Some(view),
    });
    desk.phone = Some(phone);

    let mut rt = crate::test_support::live::live(
        desk,
        (393.0, 852.0),
        rune::Env::new(true, crate::test_support::SCALE),
    );
    settle_ticks(&mut rt);
    poll_once(&mut rt);
    let _ = client.take_outbound();
    (client, rt)
}

fn poll_once(rt: &mut rune::Runtime<Desk>) {
    rt.update(|desk, tx| {
        let clock = desk.app_clock() + 1.0 / 60.0;
        desk.poll(clock, tx);
    });
    rt.frame(1.0 / 60.0);
}

fn outbound_frames(client: &Client) -> Vec<FrameKind> {
    client
        .take_outbound()
        .iter()
        .map(|bytes| decode_one(bytes))
        .collect()
}

fn take_session_create(client: &Client, expected_name: &str) -> (u32, OperationId) {
    outbound_frames(client)
        .iter()
        .find_map(|frame| match frame {
            FrameKind::Command {
                request_id,
                command:
                    Command::SessionCreate {
                        operation, name, ..
                    },
            } if name == expected_name => Some((*request_id, *operation)),
            _ => None,
        })
        .expect("RTT 1 sends SessionCreate")
}

/// Extract the pipelined RTT 2 batch: `GetState`, `AttachResource(seed)`, and
/// the phone's `ResizeTerminal(seed)` queued together on receipt.
fn take_rtt2_pipelined(client: &Client, seed: &ResourceId) -> (u32, u32, [u16; 2]) {
    let rtt2 = outbound_frames(client);
    let get_state_req = rtt2
        .iter()
        .find_map(|frame| match frame {
            FrameKind::Command {
                request_id,
                command: Command::GetState { .. },
            } => Some(*request_id),
            _ => None,
        })
        .expect("RTT 2 refreshes topology");
    let attach_req = rtt2
        .iter()
        .find_map(|frame| match frame {
            FrameKind::Command {
                request_id,
                command: Command::AttachResource { terminal_id, .. },
            } if terminal_id == seed => Some(*request_id),
            _ => None,
        })
        .expect("RTT 2 subscribes to seed pane immediately from receipt");
    let size = rtt2
        .iter()
        .find_map(|frame| match frame {
            FrameKind::ResizeTerminal {
                terminal_id,
                cols,
                rows,
                cell_px: Some(_),
            } if terminal_id == seed => Some([*cols, *rows]),
            _ => None,
        })
        .expect("RTT 2 sends phone resize with subscription");
    (get_state_req, attach_req, size)
}

fn answer_created_receipt(
    client: &Client,
    request_id: u32,
    operation: OperationId,
    key: SessionKey,
    seed: &ResourceId,
    instance: [u8; 16],
) {
    let receipt = Committed::new(operation, Revision::new(2))
        .with_session(Some(key))
        .with_target(Some(LiveTarget {
            resource: seed.clone(),
            instance: ServerInstance::new(instance),
            activation: ActivationId::new(1),
        }));
    crate::wire_fixture::answer(
        client,
        request_id,
        CommandValue::Committed(Box::new(receipt)),
    );
}

fn created_snapshot(session_key: SessionKey) -> SessionSnapshot {
    let four = ResourceId::local(4);
    SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(1))
        .with_sessions(vec![
            SessionInfo::new(SessionId::new(1), "budget"),
            SessionInfo::new(SessionId::new(4), "rune-1").with_key(Some(session_key)),
        ])
        .with_windows(vec![
            WindowInfo::new(WindowId::new(1), SessionId::new(1), "shell")
                .with_active_resource(Some(ResourceId::local(1))),
            WindowInfo::new(WindowId::new(4), SessionId::new(4), "shell")
                .with_active_resource(Some(four.clone())),
        ])
        .with_resources(vec![
            ResourceInfo::new(ResourceId::local(1), WindowId::new(1), 80, 24)
                .with_session(Some(SessionId::new(1))),
            ResourceInfo::new(four, WindowId::new(4), 80, 24).with_session(Some(SessionId::new(4))),
        ])
}

#[test]
fn phone_create_session_covers_at_tap_and_lands_in_two_round_trips() {
    let (client, mut rt) = org_phone();
    rt.update(|d, _| d.open_phone_sessions());
    settle_ticks(&mut rt);
    let _ = client.take_outbound();

    // Tap New session: Sessions closes immediately onto the switch cover naming
    // the new session on frame 1, and RTT 1 sends SessionCreate.
    rt.update(|d, _| d.phone_create_session());
    rt.frame(0.0);
    assert!(rt.state.phone_page().is_none());
    assert!(rt.state.switch_covers(), "cover is up on frame 1");
    assert_eq!(rt.state.phone_current_session().as_deref(), Some("rune-1"));
    assert!(!rt.state.phone_touches(&ResourceId::local(1)));

    let (create_req, operation) = take_session_create(&client, "rune-1");
    poll_once(&mut rt);
    assert!(rt.state.switch_covers());

    // Server answers RTT 1 with Committed carrying session key and live seed.
    let key = SessionKey::new([7; 16]).expect("session key");
    let seed = ResourceId::local(4);
    answer_created_receipt(&client, create_req, operation, key, &seed, SERVER);
    poll_once(&mut rt);
    assert!(rt.state.switch_covers());

    // RTT 2 pipelines GetState, AttachResource(@4), and ResizeTerminal(@4).
    let (get_state_req, attach_req, size) = take_rtt2_pipelined(&client, &seed);

    // Server answers RTT 2: StateSnapshot + AttachResource Ok + phone-sized
    // bootstrap frame for @4.
    crate::wire_fixture::answer(
        &client,
        get_state_req,
        CommandValue::State(created_snapshot(key)),
    );
    client
        .feed(FrameKind::CommandResult {
            request_id: attach_req,
            result: CommandResult::Ok,
        })
        .expect("attach ok");
    for frame in bootstrap_frames(&seed, [4, 4], size, b"rune-1 prompt\r\n") {
        client.feed(frame).expect("seed bootstrap");
    }
    poll_once(&mut rt);
    poll_once(&mut rt);

    assert_eq!(rt.state.shown_resource(), Some(&seed));
    assert_eq!(client.selected_session(), Some(4));
    assert!(
        !rt.state.switch_covers(),
        "cover lowers once seed pane lands"
    );
    assert!(rt.state.connection.pending_session.is_none());
    assert!(rt.state.link.creating.is_none());
    assert!(rt.state.link.created.is_none());
    assert_eq!(rt.state.phone_current_session().as_deref(), Some("rune-1"));

    // No duplicate AttachResource after StateSnapshot selects session 4.
    let followup = outbound_frames(&client);
    assert!(
        !followup.iter().any(|frame| matches!(
            frame,
            FrameKind::Command {
                command: Command::AttachResource { terminal_id, .. },
                ..
            } if *terminal_id == seed
        )),
        "must not re-attach an already subscribed seed pane: {followup:?}"
    );
}

/// `features_ext2.ATTACH_SIZE` (`phux-4hqmt.5`): the seed pane's attach
/// carries the phone's size, so the server's one screen of it is already
/// the phone's and no `RESIZE_TERMINAL` follows it.
#[test]
fn phone_create_session_sends_the_seed_size_with_its_attach() {
    let (client, mut rt) = org_phone_with(&[ServerFeatureExt2::AttachSize]);
    rt.update(|d, _| d.phone_create_session());
    rt.frame(0.0);
    let (create_req, operation) = take_session_create(&client, "rune-1");
    poll_once(&mut rt);
    let key = SessionKey::new([7; 16]).expect("session key");
    let seed = ResourceId::local(4);
    answer_created_receipt(&client, create_req, operation, key, &seed, SERVER);
    poll_once(&mut rt);

    let rtt2 = outbound_frames(&client);
    let size = rtt2
        .iter()
        .find_map(|frame| match frame {
            FrameKind::Command {
                command:
                    Command::AttachResource {
                        terminal_id, size, ..
                    },
                ..
            } if *terminal_id == seed => Some(*size),
            _ => None,
        })
        .expect("RTT 2 subscribes to the seed pane");
    // The size the phone fitted the seed to, sent ahead of its first frame.
    let ((cols, rows), cell) = rt.state.connection.fitted[&seed];
    assert_eq!(
        size,
        Some(phux_protocol::wire::frame::AttachSize {
            cols,
            rows,
            cell_px: Some(cell),
        })
    );
    assert!(
        !rtt2
            .iter()
            .any(|frame| matches!(frame, FrameKind::ResizeTerminal { .. })),
        "the attach carries the size: {rtt2:?}"
    );
}

#[test]
fn phone_create_session_refusal_clears_cover_and_restores_old_terminal() {
    let (client, mut rt) = org_phone();
    rt.update(|d, _| {
        d.open_phone_sessions();
        d.phone.as_mut().unwrap().query = rune::TextEdit::new("budget");
    });
    settle_ticks(&mut rt);
    let _ = client.take_outbound();

    rt.update(|d, _| d.phone_create_session());
    assert!(rt.state.switch_covers());
    assert_eq!(rt.state.phone_current_session().as_deref(), Some("budget"));

    let (create_req, _) = take_session_create(&client, "budget");
    client
        .feed(FrameKind::CommandResult {
            request_id: create_req,
            result: CommandResult::Refused(Refusal::NameTaken),
        })
        .expect("refusal");
    poll_once(&mut rt);

    assert!(
        !rt.state.switch_covers(),
        "refusal clears cover immediately"
    );
    assert!(rt.state.connection.error.is_some());
    assert!(rt.state.phone_touches(&ResourceId::local(1)));
}

#[test]
fn fast_attach_ignores_foreign_server_incarnation_target() {
    let (client, mut rt) = org_phone();
    rt.update(|d, _| d.phone_create_session());
    let (create_req, operation) = take_session_create(&client, "rune-1");

    let key = SessionKey::new([8; 16]).expect("key");
    let foreign = ResourceId::local(9);
    answer_created_receipt(&client, create_req, operation, key, &foreign, [0xCD; 16]);
    poll_once(&mut rt);

    let frames = outbound_frames(&client);
    assert!(
        frames.iter().any(|frame| matches!(
            frame,
            FrameKind::Command {
                command: Command::GetState { .. },
                ..
            }
        )),
        "still refreshes topology"
    );
    assert!(
        !frames.iter().any(|frame| matches!(
            frame,
            FrameKind::Command {
                command: Command::AttachResource { terminal_id, .. },
                ..
            } | FrameKind::ResizeTerminal { terminal_id, .. }
            if *terminal_id == foreign
        )),
        "foreign incarnation target must never be subscribed or resized: {frames:?}"
    );
}

#[test]
fn fast_attach_bootstrap_before_state_snapshot_keeps_name_and_selects_on_snapshot() {
    let (client, mut rt) = org_phone();
    rt.update(|d, _| d.phone_create_session());
    let (create_req, operation) = take_session_create(&client, "rune-1");

    let key = SessionKey::new([9; 16]).expect("key");
    let seed = ResourceId::local(4);
    answer_created_receipt(&client, create_req, operation, key, &seed, SERVER);
    poll_once(&mut rt);

    let (get_state_req, attach_req, size) = take_rtt2_pipelined(&client, &seed);

    // Deliver AttachResource Ok + bootstrap BEFORE StateSnapshot arrives.
    client
        .feed(FrameKind::CommandResult {
            request_id: attach_req,
            result: CommandResult::Ok,
        })
        .expect("attach ok");
    for frame in bootstrap_frames(&seed, [4, 4], size, b"early prompt\r\n") {
        client.feed(frame).expect("bootstrap");
    }
    poll_once(&mut rt);
    poll_once(&mut rt);

    assert_eq!(rt.state.shown_resource(), Some(&seed));
    assert!(!rt.state.switch_covers());
    assert_eq!(
        rt.state.phone_current_session().as_deref(),
        Some("rune-1"),
        "keeps new session name before topology arrives"
    );

    // StateSnapshot arrives later: selects session 4 and clears pending markers.
    crate::wire_fixture::answer(
        &client,
        get_state_req,
        CommandValue::State(created_snapshot(key)),
    );
    poll_once(&mut rt);

    assert_eq!(client.selected_session(), Some(4));
    assert_eq!(rt.state.shown_resource(), Some(&seed));
    assert!(rt.state.connection.pending_session.is_none());
    assert!(rt.state.link.created.is_none());
}

#[test]
fn cold_open_on_browsing_connection_covers_at_tap_and_resizes_with_attach() {
    let client = Arc::new(Runtime::embedded(ControlOptions {
        attach: None,
        viewport: (0, 0),
        ..ControlOptions::default()
    }));
    client.with_control(ControlPlane::connection_opened);
    let _ = client.take_outbound();
    client
        .feed(HelloOk::new(SERVER, l3_caps()).build())
        .expect("HELLO_OK");
    let get_state_req = outbound_frames(&client)
        .iter()
        .find_map(|frame| match frame {
            FrameKind::Command {
                request_id,
                command: Command::GetState { .. },
            } => Some(*request_id),
            _ => None,
        })
        .expect("browsing GetState");
    let two = ResourceId::local(2);
    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(1))
        .with_sessions(vec![
            SessionInfo::new(SessionId::new(1), "budget"),
            SessionInfo::new(SessionId::new(2), "website"),
        ])
        .with_windows(vec![
            WindowInfo::new(WindowId::new(1), SessionId::new(1), "shell")
                .with_active_resource(Some(ResourceId::local(1))),
            WindowInfo::new(WindowId::new(2), SessionId::new(2), "shell")
                .with_active_resource(Some(two.clone())),
        ])
        .with_resources(vec![
            ResourceInfo::new(ResourceId::local(1), WindowId::new(1), 120, 40)
                .with_session(Some(SessionId::new(1))),
            ResourceInfo::new(two.clone(), WindowId::new(2), 120, 40)
                .with_session(Some(SessionId::new(2))),
        ]);
    crate::wire_fixture::answer(&client, get_state_req, CommandValue::State(snapshot));
    let _ = client.take_outbound();
    assert_eq!(client.status(), Status::Attached);
    assert_eq!(client.selected_session(), None);

    let mut desk = crate::test_support::window();
    desk.connection.client = Some(Arc::clone(&client));
    desk.connection.seed_view_sources(&SERVER, &[]);
    desk.connection.status = client.status();
    desk.connection.topology = client.topology();
    desk.phone = Some(Phone {
        stage: [393.0, 760.0],
        ..Phone::default()
    });
    desk.open_phone_sessions();
    assert!(desk.connection.shown.is_none());

    // Cold open from Sessions: closes immediately onto the cover and queues
    // ResizeTerminal right behind the promoted session ATTACH in one flush.
    desk.phone_pick_pane(&two, "website");
    assert!(desk.phone_page().is_none(), "Sessions closes on tap");
    assert!(
        desk.phone_picking().is_none(),
        "no pick-hold delay over empty stage"
    );
    assert!(desk.switch_covers(), "cover is up on frame 1");
    assert_eq!(desk.phone_current_session().as_deref(), Some("website"));

    let sent = outbound_frames(&client);
    let attach_pos = sent
        .iter()
        .position(|frame| {
            matches!(
                frame,
                FrameKind::Attach {
                    target: AttachTarget::ById(id),
                    ..
                } if *id == SessionId::new(2)
            )
        })
        .expect("promoted session ATTACH");
    let resize_pos = sent
        .iter()
        .position(|frame| {
            matches!(
                frame,
                FrameKind::ResizeTerminal {
                    terminal_id,
                    cell_px: Some(_),
                    ..
                } if *terminal_id == two
            )
        })
        .expect("ahead-of-frame ResizeTerminal sent with promoted ATTACH");
    assert!(
        attach_pos < resize_pos,
        "ResizeTerminal follows ATTACH on the ordered stream: {sent:?}"
    );
}

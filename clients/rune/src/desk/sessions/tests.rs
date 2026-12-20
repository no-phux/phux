//! Native actions use host-owned create/ensure and retain original uncertainty.
use super::*;
use phux_client_core::org_ops::OrgOutcome;
use phux_client_runtime::control::{ControlPlane, Event};
use phux_protocol::caps::{ServerFeatureExt, ServerFeatureExtSet};
use phux_protocol::ids::{AuthorityId, OperationId, Revision};
use phux_protocol::wire::frame::{
    Command, CommandResult, CommandValue, FrameKind, OrganizationPage, Refusal,
};
use std::sync::Arc;

fn window() -> (Arc<Client>, Desk) {
    let client = Arc::new(Runtime::embedded(ControlOptions::default()));
    client.with_control(ControlPlane::connection_opened);
    let _ = client.take_outbound();
    client
        .feed(
            phux_wire_fixtures::HelloOk::new([0xAB; 16], phux_wire_fixtures::l3_caps())
                .features_ext(ServerFeatureExtSet::with(&[ServerFeatureExt::Organization]))
                .features_ext2(phux_protocol::caps::ServerFeatureExt2Set::with(&[
                    phux_protocol::caps::ServerFeatureExt2::SessionEnsure,
                ]))
                .build(),
        )
        .expect("HELLO_OK");
    // The handshake's own follow-ups (the event subscription, the inventory
    // read) are connection work, not workflow work; only find the seed.
    let request =
        crate::wire_fixture::organization_request(&crate::wire_fixture::outbound(&client))
            .expect("seed");
    client
        .feed(FrameKind::CommandResult {
            request_id: request,
            result: CommandResult::OkWith(CommandValue::OrganizationPage(Box::new(
                OrganizationPage::new(
                    AuthorityId::new([1; 16]).expect("authority"),
                    Revision::new(1),
                    0,
                ),
            ))),
        })
        .expect("seed response");
    let _ = client.take_events();
    let _ = client.take_outbound();
    let mut desk = crate::test_support::window();
    desk.connection.client = Some(Arc::clone(&client));
    desk.connection.status = Status::Negotiated;
    (client, desk)
}

fn sent(client: &Client) -> Vec<(u32, Command)> {
    client
        .take_outbound()
        .iter()
        .map(|bytes| match FrameKind::decode(bytes).expect("frame").0 {
            FrameKind::Command {
                request_id,
                command,
            } => (request_id, command),
            other => panic!("unexpected non-command workflow work: {other:?}"),
        })
        .collect()
}

fn settle(desk: &mut Desk, client: &Client) {
    for event in client.take_events() {
        if let Event::OrganizationOperation { operation, outcome } = event {
            assert!(desk.session_creation_outcome(client, operation, &outcome));
        }
    }
}

#[test]
fn native_new_session_is_exact_create_and_a_collision_does_not_attach() {
    let (client, mut desk) = window();
    desk.create_session("collision".into());
    let outgoing = sent(&client);
    let [
        (
            request,
            Command::SessionCreate {
                operation,
                lifetime,
                ..
            },
        ),
    ] = outgoing.as_slice()
    else {
        panic!("exact create: {outgoing:?}");
    };
    assert_eq!(
        *lifetime,
        phux_protocol::wire::frame::SessionLifetime::Persistent
    );
    assert_eq!(desk.link.creating, Some(*operation));
    client
        .feed(FrameKind::CommandResult {
            request_id: *request,
            result: CommandResult::Refused(Refusal::NameTaken),
        })
        .expect("collision receipt");
    settle(&mut desk, &client);
    assert!(desk.link.creating.is_none());
    assert!(desk.connection.pending_session.is_none());
    assert!(desk.connection.error.is_some());
    assert!(
        sent(&client).is_empty(),
        "collision must not select or attach the existing session"
    );
}

#[test]
fn native_home_ensure_is_not_a_local_existence_create_and_unknown_blocks_automatic_retry() {
    let (client, mut desk) = window();
    desk.ensure_session("work".into());
    let outgoing = sent(&client);
    let [(_, Command::SessionEnsure { operation, .. })] = outgoing.as_slice() else {
        panic!("host ensure: {outgoing:?}");
    };
    let original: OperationId = *operation;
    assert!(desk.session_creation_outcome(
        &client,
        original,
        &OrgOutcome::Unknown {
            reason: "receipt expired".into()
        }
    ));
    assert_eq!(
        desk.link.uncertain_session,
        Some(crate::desk::link::SessionUncertainty::Operation(original))
    );
    desk.connection.topology = Some(crate::desk::topology(Vec::new(), Vec::new()));
    desk.launch.session = Some("work".into());
    desk.connection.status = Status::Attached;
    assert!(!desk.settle_home(&client));
    assert!(
        sent(&client).is_empty(),
        "unknown never authorizes a fresh ensure/create"
    );
}

#[test]
fn deferred_refusal_retires_the_create_before_the_next_hello() {
    let (client, mut desk) = window();
    desk.create_session("collision".into());
    let request = sent(&client)[0].0;
    client
        .feed(FrameKind::CommandResult {
            request_id: request,
            result: CommandResult::Refused(Refusal::NameTaken),
        })
        .unwrap();
    client.with_control(ControlPlane::connection_opened);
    desk.observe(&client, client.take_activity(), &mut Tx::default());
    assert!(desk.link.creating.is_none());
    assert!(desk.connection.pending_session_origin.is_none());
    assert!(desk.connection.pending_session.is_none());
    assert!(
        desk.connection
            .error
            .as_deref()
            .unwrap()
            .contains("another session has that name")
    );
}

#[test]
fn deferred_commit_selects_its_key_only_on_the_original_server() {
    use phux_protocol::ids::{SessionId, WindowId};
    use phux_protocol::wire::{frame::Committed, info::SessionSnapshot};
    for server in [0xAB, 0xCD] {
        let (client, mut desk) = window();
        desk.connection.seed_view_sources(&[0xAB; 16], &[]);
        desk.connection.topology = Some(crate::desk::topology(Vec::new(), Vec::new()));
        desk.create_session("work".into());
        let request = sent(&client)[0].0;
        let operation = desk.link.creating.unwrap();
        let key = SessionKey::new([7; 16]);
        crate::wire_fixture::answer(
            &client,
            request,
            CommandValue::Committed(Box::new(
                Committed::new(operation, Revision::new(2)).with_session(key),
            )),
        );
        client.with_control(ControlPlane::connection_opened);
        desk.observe(&client, client.take_activity(), &mut Tx::default());
        assert_eq!(desk.link.creating, Some(operation));
        assert!(desk.target(&client).is_none());
        assert_eq!(desk.connection.pending_session.as_deref(), Some("work"));
        client
            .feed(crate::wire_fixture::hello(server, true))
            .unwrap();
        let frames = crate::wire_fixture::outbound(&client);
        let request =
            crate::wire_fixture::request(&frames, |c| matches!(c, Command::GetState { .. }))
                .unwrap();
        crate::wire_fixture::answer(
            &client,
            request,
            CommandValue::State(SessionSnapshot::new(
                SessionId::new(1),
                WindowId::new(1),
                ResourceId::local(1),
            )),
        );
        desk.observe(&client, client.take_activity(), &mut Tx::default());
        assert!(desk.link.creating.is_none());
        assert_eq!(desk.link.created, if server == 0xAB { key } else { None });
        assert_eq!(desk.connection.pending_session.is_some(), server == 0xAB);
        assert_eq!(
            desk.connection
                .pending_session_origin
                .as_ref()
                .is_some_and(|origin| origin.is_current(&desk.connection)),
            server == 0xAB
        );
        assert!(
            crate::wire_fixture::request(&crate::wire_fixture::outbound(&client), |c| matches!(
                c,
                Command::SessionCreate { .. } | Command::SessionEnsure { .. }
            ))
            .is_none()
        );
    }
}

#[test]
fn replacing_runtime_retires_pending_committed_and_unknown_creations() {
    let key = SessionKey::new([7; 16]);
    for receipt in [None, Some(Ok(key)), Some(Err("lost"))] {
        let (client, mut desk) = window();
        desk.create_session("retired".into());
        let _ = sent(&client);
        let operation = desk.link.creating.unwrap();
        if let Some(receipt) = receipt {
            let outcome = match receipt {
                Ok(key) => OrgOutcome::Committed(Box::new(
                    phux_protocol::wire::frame::Committed::new(operation, Revision::new(2))
                        .with_session(key),
                )),
                Err(reason) => OrgOutcome::Unknown {
                    reason: reason.into(),
                },
            };
            desk.session_creation_outcome(&client, operation, &outcome);
        }
        desk.replace_connection(crate::desk::link::Replacement::Retry);
        let replica = crate::test_support::terminal::Replica::new(20, 4, 1);
        let replacement = replica.client;
        let _ = replacement.take_outbound();
        desk.connection.client = Some(replacement.clone());
        desk.connection.status = replacement.status();
        desk.connection.topology = replacement.topology();
        desk.connection
            .seed_view_sources(&[1; 16], &replica.sources);
        assert!(desk.link.creating.is_none() && desk.link.created.is_none());
        assert!(desk.link.uncertain_session.is_none());
        assert!(desk.connection.pending_session.is_none());
        assert!(!desk.session_creation_outcome(&replacement, operation, &OrgOutcome::Accepted));
        desk.settle_home(&replacement);
        assert_eq!(
            desk.link.home.as_ref().map(|(name, _)| name.as_str()),
            Some("budget")
        );
        assert!(sent(&replacement).is_empty());
    }
}

#[test]
fn a_terminal_connection_retires_creation_without_waiting_for_another_socket() {
    let (client, mut desk) = window();
    desk.ensure_session("work".into());
    let operation = desk.link.creating.unwrap();
    let _ = sent(&client);
    client.with_control(|control| control.fail("server unavailable"));
    desk.observe(&client, client.take_activity(), &mut Tx::default());
    assert!(desk.connection.status.is_terminal());
    assert!(desk.link.creating.is_none());
    assert!(desk.connection.pending_session.is_none());
    assert!(!desk.session_creation_outcome(&client, operation, &OrgOutcome::Accepted));
    assert!(sent(&client).is_empty());
}

/// phux-61lu0.4: Restore used to relaunch only the selected session, so the
/// others stayed empty until visited.
#[test]
fn restore_relaunches_every_session_the_selected_one_first() {
    use phux_protocol::ResourceKind;
    use phux_protocol::ids::{ActivationId, ResourceKey, ServerInstance};
    use phux_protocol::wire::frame::{ActivationInfo, ExecState, Outcome, ResourceRecord};
    let session = |n: u8| SessionKey::new([n; 16]).unwrap();
    let record = |n: u8, s: u8, kind: ResourceKind, state: ExecState, outcome| {
        let mut activation =
            ActivationInfo::new(ActivationId::new(1), ServerInstance::new([1; 16]), state);
        activation.outcome = outcome;
        ResourceRecord::new(
            ResourceKey::new([n; 16]).unwrap(),
            session(s),
            Revision::new(1),
        )
        .with_kind(kind)
        .with_activation(Some(activation))
    };
    let ended = |n, s| {
        record(
            n,
            s,
            ResourceKind::Terminal,
            ExecState::Completed,
            Some(Outcome::Unobserved),
        )
    };
    let records = [
        ended(1, 1),
        ended(2, 2),
        record(
            3,
            2,
            ResourceKind::Terminal,
            ExecState::Completed,
            Some(Outcome::Exited(0)),
        ),
        record(
            4,
            2,
            ResourceKind::AccessibilityTree,
            ExecState::Completed,
            Some(Outcome::Unobserved),
        ),
        ended(5, 3),
        ended(6, 2),
    ];
    let keys = |ns: &[u8]| {
        ns.iter()
            .map(|&n| ResourceKey::new([n; 16]).unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        restore::restart_order(&records, Some(session(2))),
        keys(&[2, 6, 1, 5])
    );
    assert_eq!(restore::restart_order(&records, None), keys(&[1, 2, 5, 6]));
}

/// phux-61lu0.2: a pane the server refuses to restore says why where Restore
/// was pressed; a race with the server's own restore says nothing.
#[test]
fn a_refused_restore_says_why_and_a_race_is_silent() {
    use phux_protocol::wire::frame::Refusal;
    let why = restore::refusal_words(&Refusal::InvalidArgument {
        field: "archived_recipe".into(),
        reason: "phux won't run this saved command again until you approve it".into(),
    });
    assert_eq!(
        why.as_deref(),
        Some("phux won't run this saved command again until you approve it")
    );
    assert_eq!(
        restore::refusal_words(&Refusal::Conflict {
            current: Revision::new(2)
        }),
        None
    );
}

#[test]
fn restores_own_refusal_is_shown_and_others_are_left_alone() {
    use phux_protocol::wire::frame::Refusal;
    let mut desk = crate::test_support::window();
    let ours = OperationId::new([7; 16]).unwrap();
    let theirs = OperationId::new([8; 16]).unwrap();
    desk.link.restore_ops.insert(ours);
    let refused = OrgOutcome::Refused(Refusal::InvalidArgument {
        field: "archived_recipe".into(),
        reason: "opencode session ses_1 can't resume".into(),
    });
    assert!(!desk.restore_outcome(theirs, &refused));
    assert!(desk.restore_outcome(ours, &refused));
    assert!(
        crate::test_support::notice(&desk).contains("opencode session ses_1 can't resume"),
        "{}",
        crate::test_support::notice(&desk)
    );
    assert!(desk.link.restore_ops.is_empty());
}

/// Start Agent's words: a new session of its own, running Claude Code on
/// them, once the computer's sessions are known.
#[test]
fn start_agent_runs_claude_on_the_words_in_a_new_session() {
    let (client, mut desk) = window();
    desk.phone = Some(crate::desk::phone::Phone::default());
    desk.talk(crate::desk::phone::talk::Talk {
        words: " fix the flaky test, don't skip it \n".into(),
        ..Default::default()
    });
    assert!(
        sent(&client).is_empty(),
        "nothing before the sessions are known"
    );
    desk.connection.topology = Some(crate::desk::topology(Vec::new(), Vec::new()));
    assert!(!desk.follow_dictation(), "started, not waiting");
    let outgoing = sent(&client);
    let [(_, Command::SessionCreate { launch, .. })] = outgoing.as_slice() else {
        panic!("one create: {outgoing:?}");
    };
    let argv = launch.as_ref().map_or_else(Vec::new, |l| l.command.clone());
    assert_eq!(
        argv.last().map(String::as_str),
        Some(r"claude 'fix the flaky test, don'\''t skip it'"),
        "Claude Code on the words, quoted for the login shell"
    );
    assert!(!desk.follow_dictation(), "started once");
    assert!(sent(&client).is_empty());
}

/// Talk to Phux remembers the folder last used on a host and starts there
/// next time; a session named in the sheet gets dictation, not an agent.
#[test]
fn talk_starts_in_the_folder_last_used_there() {
    use crate::desk::phone::talk::Talk;
    let (client, mut desk) = window();
    desk.phone = Some(crate::desk::phone::Phone::default());
    desk.connection.topology = Some(crate::desk::topology(Vec::new(), Vec::new()));
    let cwd = |desk: &mut Desk, talk: Talk| {
        desk.talk(talk);
        let outgoing = sent(&client);
        let [(_, Command::SessionCreate { launch, .. })] = outgoing.as_slice() else {
            panic!("one create: {outgoing:?}");
        };
        launch.as_ref().and_then(|l| l.cwd.clone())
    };
    let first = cwd(
        &mut desk,
        Talk {
            words: "add a login screen".into(),
            folder: Some("/srv/tennis".into()),
            ..Talk::default()
        },
    );
    assert_eq!(first.as_deref(), Some("/srv/tennis"));
    let menu = desk.talk_menu();
    assert_eq!(
        menu["hosts"][0]["folders"][0], "/srv/tennis",
        "the menu leads with it"
    );
    let again = cwd(
        &mut desk,
        Talk {
            words: "now the signup screen".into(),
            ..Talk::default()
        },
    );
    assert_eq!(
        again.as_deref(),
        Some("/srv/tennis"),
        "the last folder, unasked"
    );
}

/// Dictation for a session that isn't there (the old shortcut's
/// `commander`) starts an agent on the words instead of failing.
#[test]
fn talk_to_a_missing_session_starts_an_agent() {
    use crate::desk::phone::talk::Talk;
    let (client, mut desk) = window();
    desk.phone = Some(crate::desk::phone::Phone::default());
    desk.connection.topology = Some(crate::desk::topology(Vec::new(), Vec::new()));
    desk.talk(Talk {
        words: "summarize the soak failures".into(),
        session: Some("commander".into()),
        ..Talk::default()
    });
    let outgoing = sent(&client);
    assert!(
        matches!(outgoing.as_slice(), [(_, Command::SessionCreate { .. })]),
        "a new agent: {outgoing:?}"
    );
}

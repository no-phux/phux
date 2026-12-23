use std::collections::VecDeque;

use super::*;

const TREE_CHANGED: &str = "upgrade failed: server state changed while collecting upgrade \
                            handoffs; retry the upgrade";
const PANE_EXITING: &str =
    "upgrade failed: pane ResourceId(3v1) is exiting and not yet reaped; retry the upgrade";
const DEADLINE: &str =
    "upgrade failed: pane upgrade handoffs did not complete within the aggregate deadline";
const LEGACY: &str = "upgrade failed: pane ResourceId(20v11) did not provide an upgrade \
                      handoff: actor mailbox closed";
const VALIDATION: &str = "upgrade failed: new binary failed validation: config check failed";

#[allow(
    clippy::unnecessary_wraps,
    reason = "a scripted reply, beside the transport failures it is mixed with"
)]
fn refused(message: &str) -> Result<UpgradeAck, AttachError> {
    Ok(UpgradeAck::Refused(message.to_owned()))
}

fn local(id: u32) -> ResourceId {
    ResourceId::local(id)
}

/// A scripted server and person; records every side effect.
struct Fake {
    replies: VecDeque<Result<UpgradeAck, AttachError>>,
    sessions: Result<Vec<ResourceId>, ()>,
    answer: bool,
    requests: usize,
    sleeps: Vec<Duration>,
    closed: Vec<ResourceId>,
    asked: usize,
    said: usize,
}

impl Fake {
    fn new(replies: impl IntoIterator<Item = Result<UpgradeAck, AttachError>>) -> Self {
        Self {
            replies: replies.into_iter().collect(),
            sessions: Ok(Vec::new()),
            answer: false,
            requests: 0,
            sleeps: Vec::new(),
            closed: Vec::new(),
            asked: 0,
            said: 0,
        }
    }

    fn with_sessions(mut self, sessions: Vec<ResourceId>) -> Self {
        self.sessions = Ok(sessions);
        self
    }
}

impl UpgradeEnv for Fake {
    fn send_upgrade(&mut self) -> Result<UpgradeAck, AttachError> {
        self.requests += 1;
        self.replies
            .pop_front()
            .expect("the driver asked more often than the script allows")
    }

    fn agent_sessions(&mut self) -> Result<Vec<ResourceId>, AttachError> {
        self.sessions
            .clone()
            .map_err(|()| AttachError::Disconnected)
    }

    fn close_agent_session(&mut self, session: &ResourceId) -> Result<(), String> {
        self.closed.push(session.clone());
        Ok(())
    }

    fn sleep(&mut self, delay: Duration) {
        self.sleeps.push(delay);
    }

    fn say(&mut self, _severity: Severity, _line: &str) {
        self.said += 1;
    }

    fn hint(&mut self, _line: &str) {
        self.said += 1;
    }

    fn confirm(&mut self, _action: &str) -> bool {
        self.asked += 1;
        self.answer
    }
}

#[test]
fn refusals_classify_by_what_a_retry_can_change() {
    assert_eq!(classify(TREE_CHANGED), RefusalClass::Transient);
    assert_eq!(classify(PANE_EXITING), RefusalClass::Transient);
    assert_eq!(classify(DEADLINE), RefusalClass::Transient);
    assert_eq!(classify(LEGACY), RefusalClass::LegacyAgentSessions);
    assert_eq!(classify(VALIDATION), RefusalClass::Fatal);
    // Current servers' remaining pane failures are not the legacy one.
    assert_eq!(
        classify(
            "upgrade failed: pane ResourceId(2v1) did not provide an upgrade handoff: \
             actor dropped its reply"
        ),
        RefusalClass::Fatal
    );
    assert_eq!(
        classify("upgrade failed: server not ready for upgrade (no listener context)"),
        RefusalClass::Fatal
    );
}

#[test]
fn a_transient_refusal_is_retried_on_the_bounded_backoff_until_it_clears() {
    let mut env = Fake::new([
        refused(TREE_CHANGED),
        refused(PANE_EXITING),
        Ok(UpgradeAck::Upgrading),
    ]);
    let ack = request_with_retry(&mut env).unwrap();
    assert_eq!(ack, UpgradeAck::Upgrading);
    assert_eq!(env.requests, 3);
    assert_eq!(env.sleeps, TRANSIENT_BACKOFF[..2]);
    assert_eq!(env.said, 1, "one progress line, not one per attempt");
}

#[test]
fn transient_retries_stop_after_four_attempts_within_five_seconds() {
    let mut env = Fake::new((0..4).map(|_| refused(DEADLINE)));
    let ack = request_with_retry(&mut env).unwrap();
    assert_eq!(ack, UpgradeAck::Refused(DEADLINE.to_owned()));
    assert_eq!(env.requests, 4);
    assert_eq!(env.sleeps, TRANSIENT_BACKOFF);
    assert!(env.sleeps.iter().sum::<Duration>() <= Duration::from_secs(5));
}

#[test]
fn fatal_and_legacy_refusals_and_transport_failures_are_never_retried() {
    for reply in [refused(VALIDATION), refused(LEGACY)] {
        let mut env = Fake::new([reply]);
        request_with_retry(&mut env).unwrap();
        assert_eq!(env.requests, 1);
        assert!(env.sleeps.is_empty());
    }

    let mut env = Fake::new([refused(TREE_CHANGED), Err(AttachError::Disconnected)]);
    assert!(request_with_retry(&mut env).is_err());
    assert_eq!(env.requests, 2);
}

#[test]
fn granted_consent_closes_every_agent_session_and_retries_once() {
    let mut env = Fake::new([
        refused(LEGACY),
        refused(TREE_CHANGED),
        Ok(UpgradeAck::Upgrading),
    ])
    .with_sessions(vec![local(3), local(7)]);
    let ack = drive(&mut env, Consent::Granted, None).unwrap();
    assert_eq!(ack, UpgradeAck::Upgrading);
    assert_eq!(env.closed, [local(3), local(7)]);
    assert_eq!(env.asked, 0, "the flag never prompts");
    assert_eq!(
        env.sleeps,
        TRANSIENT_BACKOFF[..1],
        "the retry keeps the transient policy"
    );
}

#[test]
fn a_declined_prompt_closes_nothing_and_keeps_the_refusal() {
    let mut env = Fake::new([refused(LEGACY)]).with_sessions(vec![local(3)]);
    let ack = drive(&mut env, Consent::Ask, None).unwrap();
    assert_eq!(ack, UpgradeAck::Refused(LEGACY.to_owned()));
    assert_eq!(env.asked, 1);
    assert!(env.closed.is_empty());
    assert_eq!(env.requests, 1);
}

#[test]
fn an_accepted_prompt_closes_and_retries() {
    let mut env =
        Fake::new([refused(LEGACY), Ok(UpgradeAck::Upgrading)]).with_sessions(vec![local(3)]);
    env.answer = true;
    let ack = drive(&mut env, Consent::Ask, None).unwrap();
    assert_eq!(ack, UpgradeAck::Upgrading);
    assert_eq!(env.closed, [local(3)]);
    assert_eq!(env.requests, 2);
}

#[test]
fn without_a_terminal_the_driver_only_advises() {
    let mut env = Fake::new([refused(LEGACY)]).with_sessions(vec![local(3)]);
    let ack = drive(&mut env, Consent::Advise, None).unwrap();
    assert_eq!(ack, UpgradeAck::Refused(LEGACY.to_owned()));
    assert_eq!(env.asked, 0);
    assert!(env.closed.is_empty());
}

#[test]
fn a_legacy_refusal_with_no_listed_session_or_no_listing_closes_nothing() {
    let mut env = Fake::new([refused(LEGACY)]);
    let ack = drive(&mut env, Consent::Granted, None).unwrap();
    assert_eq!(ack, UpgradeAck::Refused(LEGACY.to_owned()));
    assert!(env.closed.is_empty());
    assert_eq!(env.requests, 1);

    let mut env = Fake::new([refused(LEGACY)]);
    env.sessions = Err(());
    drive(&mut env, Consent::Granted, None).unwrap();
    assert!(env.closed.is_empty());
    assert_eq!(env.requests, 1);
}

#[test]
fn a_legacy_refusal_after_closing_is_not_retried_again() {
    let mut env = Fake::new([refused(LEGACY), refused(LEGACY)]).with_sessions(vec![local(3)]);
    let ack = drive(&mut env, Consent::Granted, None).unwrap();
    assert_eq!(ack, UpgradeAck::Refused(LEGACY.to_owned()));
    assert_eq!(env.requests, 2);
    assert_eq!(env.closed, [local(3)]);
}

#[test]
fn a_fatal_refusal_never_lists_or_closes_agent_sessions() {
    let mut env = Fake::new([refused(VALIDATION)]).with_sessions(vec![local(3)]);
    drive(&mut env, Consent::Granted, None).unwrap();
    assert!(env.closed.is_empty());
    assert_eq!(env.requests, 1);
}

#[test]
fn printed_commands_target_the_same_socket() {
    let ids = ["@3".to_owned(), "@7".to_owned()];
    let lines = close_commands(&ids, Some(Path::new("/tmp/x y/phux.sock")));
    let commands: Vec<&str> = lines
        .iter()
        .filter_map(|line| line.strip_prefix("  "))
        .collect();
    assert_eq!(
        commands,
        [
            "phux --socket '/tmp/x y/phux.sock' upgrade --close-agent-sessions",
            "phux --socket '/tmp/x y/phux.sock' agent session close @3",
            "phux --socket '/tmp/x y/phux.sock' agent session close @7",
            "phux --socket '/tmp/x y/phux.sock' upgrade",
        ]
    );
    assert!(
        close_commands(&ids, None)
            .iter()
            .any(|line| line == "  phux agent session close @3")
    );
}

/// The live environment against a scripted server, with the clock
/// recorded instead of waited on.
struct NoWait<'a> {
    live: LiveUpgrade<'a>,
    sleeps: Vec<Duration>,
}

impl UpgradeEnv for NoWait<'_> {
    fn send_upgrade(&mut self) -> Result<UpgradeAck, AttachError> {
        self.live.send_upgrade()
    }

    fn agent_sessions(&mut self) -> Result<Vec<ResourceId>, AttachError> {
        self.live.agent_sessions()
    }

    fn close_agent_session(&mut self, session: &ResourceId) -> Result<(), String> {
        self.live.close_agent_session(session)
    }

    fn sleep(&mut self, delay: Duration) {
        self.sleeps.push(delay);
    }

    fn say(&mut self, severity: Severity, line: &str) {
        self.live.say(severity, line);
    }

    fn hint(&mut self, line: &str) {
        self.live.hint(line);
    }

    fn confirm(&mut self, _action: &str) -> bool {
        panic!("a granted or advised run never prompts");
    }
}

/// Serve `phux.sock` in `dir` from its own thread, one connection at a
/// time; connection `n` is answered from `spec_for(n)`. Returns the
/// socket and a channel carrying each finished connection's client
/// frames.
fn scripted_server(
    dir: &Path,
    spec_for: impl Fn(usize) -> phux_client::testkit::ScriptSpec + Send + 'static,
) -> (
    PathBuf,
    std::sync::mpsc::Receiver<Vec<phux_protocol::wire::frame::FrameKind>>,
) {
    let socket = dir.join("phux.sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    let (record, seen) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async move {
            let listener = tokio::net::UnixListener::from_std(listener).unwrap();
            for connection in 0.. {
                let frames =
                    phux_client::testkit::ScriptedServer::accept(&listener, spec_for(connection))
                        .await;
                if record.send(frames).is_err() {
                    return;
                }
            }
        });
    });
    (socket, seen)
}

/// Every `KILL_RESOURCE` target the client sent on a finished connection.
/// Connections are served one at a time, so each one before the last
/// request has already been recorded.
fn kills(
    seen: &std::sync::mpsc::Receiver<Vec<phux_protocol::wire::frame::FrameKind>>,
) -> Vec<ResourceId> {
    use phux_protocol::wire::frame::{Command, FrameKind};
    seen.try_iter()
        .flatten()
        .filter_map(|frame| match frame {
            FrameKind::Command {
                command: Command::KillResource { terminal_id, .. },
                ..
            } => Some(terminal_id),
            _ => None,
        })
        .collect()
}

#[test]
fn a_legacy_server_is_upgraded_after_its_agent_sessions_close() {
    use phux_protocol::caps::{ServerFeature, ServerFeatureSet};
    use phux_protocol::ids::{ResourceKind, SessionId, WindowId};
    use phux_protocol::wire::info::{ResourceInfo, SessionSnapshot};

    let dir = tempfile::tempdir().unwrap();
    let (socket, seen) = scripted_server(dir.path(), |connection| {
        let mut agent = ResourceInfo::resource(local(3), ResourceKind::AgentSession);
        agent.parent = Some(local(1));
        let snapshot =
            SessionSnapshot::new(SessionId::new(1), WindowId::new(1), local(1)).with_resources(
                vec![ResourceInfo::new(local(1), WindowId::new(1), 80, 24), agent],
            );
        let spec = phux_client::testkit::ScriptSpec::new()
            .server_features(ServerFeatureSet::with(&[ServerFeature::ResourceKinds]))
            .state(snapshot);
        // Only the first ask meets the old refusal; the retry is clear.
        if connection == 0 {
            spec.refuse_upgrade(LEGACY)
        } else {
            spec
        }
    });
    let mut env = NoWait {
        live: LiveUpgrade::new(&socket, true).unwrap(),
        sleeps: Vec::new(),
    };

    let ack = drive(&mut env, Consent::Granted, None).unwrap();

    assert_eq!(ack, UpgradeAck::Upgrading);
    assert_eq!(kills(&seen), [local(3)], "only the agent session closes");
    assert!(env.sleeps.is_empty());
}

#[test]
fn the_restart_line_names_the_replaced_and_running_versions() {
    let said = |previous, version| verb::restart_line(previous, version);
    assert_eq!(
        said(Some("0.186.0"), Some("0.187.0")),
        (
            "server restarted on the binary installed on disk: phux 0.186.0 -> 0.187.0; \
             sessions preserved"
                .to_owned(),
            false
        )
    );
    assert_eq!(
        said(Some("0.186.0"), Some("0.186.0")),
        (
            "server restarted on the binary installed on disk, still phux 0.186.0 \
             (no newer binary was installed); sessions preserved"
                .to_owned(),
            true
        )
    );
    assert_eq!(
        said(None, Some("0.187.0")).0,
        "server restarted on the binary installed on disk, now phux 0.187.0; sessions preserved"
    );
    assert_eq!(
        said(Some("0.186.0"), None).0,
        "server restarting on the binary installed on disk (was phux 0.186.0); \
         sessions preserved"
    );
    assert_eq!(
        said(None, None).0,
        "server restarting on the binary installed on disk; sessions preserved"
    );
}

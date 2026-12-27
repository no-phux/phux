use std::collections::VecDeque;

use super::*;

const TREE_CHANGED: &str = "upgrade failed: server state changed while collecting upgrade \
                            handoffs; retry the upgrade";
const PANE_EXITING: &str =
    "upgrade failed: pane ResourceId(3v1) is exiting and not yet reaped; retry the upgrade";
const DEADLINE: &str =
    "upgrade failed: pane upgrade handoffs did not complete within the aggregate deadline";
const VALIDATION: &str = "upgrade failed: new binary failed validation: config check failed";

/// A scripted server; records every side effect.
struct Fake {
    replies: VecDeque<Result<UpgradeAck, AttachError>>,
    requests: usize,
    sleeps: Vec<Duration>,
    said: usize,
}

impl Fake {
    fn new(replies: impl IntoIterator<Item = Result<UpgradeAck, AttachError>>) -> Self {
        Self {
            replies: replies.into_iter().collect(),
            requests: 0,
            sleeps: Vec::new(),
            said: 0,
        }
    }
}

impl UpgradeEnv for Fake {
    fn send_upgrade(&mut self) -> Result<UpgradeAck, AttachError> {
        self.requests += 1;
        self.replies
            .pop_front()
            .expect("asked more often than the script allows")
    }

    fn sleep(&mut self, delay: Duration) {
        self.sleeps.push(delay);
    }

    fn say(&mut self, _severity: Severity, _line: &str) {
        self.said += 1;
    }
}

#[allow(
    clippy::unnecessary_wraps,
    reason = "a scripted reply, beside the transport failures it is mixed with"
)]
fn refused(message: &str) -> Result<UpgradeAck, AttachError> {
    Ok(UpgradeAck::Refused(message.to_owned()))
}

#[test]
fn refusals_classify_by_what_a_retry_can_change() {
    assert_eq!(classify(TREE_CHANGED), RefusalClass::Transient);
    assert_eq!(classify(PANE_EXITING), RefusalClass::Transient);
    assert_eq!(classify(DEADLINE), RefusalClass::Transient);
    assert_eq!(classify(VALIDATION), RefusalClass::Fatal);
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
fn fatal_refusals_and_transport_failures_are_never_retried() {
    let mut env = Fake::new([refused(VALIDATION)]);
    request_with_retry(&mut env).unwrap();
    assert_eq!(env.requests, 1);
    assert!(env.sleeps.is_empty());

    let mut env = Fake::new([refused(TREE_CHANGED), Err(AttachError::Disconnected)]);
    assert!(request_with_retry(&mut env).is_err());
    assert_eq!(env.requests, 2);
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

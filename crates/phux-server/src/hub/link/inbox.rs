//! What a link's supervisor serves while no connection is up: relay requests
//! that fail fast, and the wait for a satellite of another protocol major.

use super::{
    CancellationToken, Duration, HubLinkStatuses, LinkConn, LinkStatus, PROTOCOL_VERSION,
    SatelliteHost, warn,
};

/// How long the hub leaves a satellite of another protocol major alone, even
/// when it is asked for.
const RECHECK_AFTER: Duration = Duration::from_secs(60);
/// When it looks again though nobody asked, so an updated machine comes back.
const RECHECK_ANYWAY: Duration = Duration::from_secs(600);

/// What to tell people when `error` is `host` turning this hub away for its
/// protocol major: which side is older and how to update it.
pub(super) fn other_major_reason(host: &SatelliteHost, error: &str) -> Option<String> {
    let (_, requires) = error.split_once("server requires ")?;
    let theirs: u16 = requires.split_once('.')?.0.parse().ok()?;
    let ours = PROTOCOL_VERSION.major;
    let (behind, there) = match theirs.cmp(&ours) {
        std::cmp::Ordering::Greater => ("this hub".to_owned(), "here".to_owned()),
        std::cmp::Ordering::Less => (host.to_string(), format!("on {host}")),
        std::cmp::Ordering::Equal => return None,
    };
    Some(format!(
        "{behind} needs updating: {host} speaks protocol {theirs} and this hub {ours}. Run \
         `phux update` {there}. Everything on {host} keeps running"
    ))
}

/// A link whose plan was refused is never dialed: publish the refusal,
/// then fail relay requests fast until the supervisor exits.
pub(super) async fn refuse_link(
    statuses: &HubLinkStatuses,
    refusal: &impl std::fmt::Display,
    inbox: &mut LinkInbox<'_>,
) {
    warn!(
        satellite = %inbox.host,
        refusal = %refusal,
        "hub link refused (fail closed); not dialing"
    );
    statuses.set(
        inbox.host,
        LinkStatus::Refused {
            reason: refusal.to_string(),
        },
    );
    let _never = inbox
        .drain_until(
            std::future::pending::<()>(),
            "link refused (fail closed); fix the registry entry",
        )
        .await;
}

/// A link supervisor's relay mailbox and cancel token: what it serves
/// between connections, and hands to [`run_relay_session`](super::session::run_relay_session) during one.
pub(super) struct LinkInbox<'a> {
    pub(super) host: &'a SatelliteHost,
    pub(super) relay_rx: tokio::sync::mpsc::Receiver<crate::hub::relay::QueuedRelayRequest>,
    pub(super) unsub_rx: tokio::sync::mpsc::UnboundedReceiver<crate::hub::relay::QueuedUnsubscribe>,
    pub(super) cancel: &'a CancellationToken,
    /// What the last connection left the next one.
    pub(super) resume: crate::hub::relay::RelayResume,
}

impl LinkInbox<'_> {
    /// Serve `conn` until it is lost, and why. `None` when the supervisor is
    /// done: cancelled, or every handle dropped.
    pub(super) async fn relay<C: LinkConn>(
        &mut self,
        conn: C,
        journal: Option<&crate::state::SharedState>,
        operations: &crate::hub::operation_fence::OperationFence,
        resource_kinds: crate::hub::relay::ResourceKindCatalog,
    ) -> Option<String> {
        let reason = super::session::run_relay_session(
            self.host,
            conn,
            &mut self.relay_rx,
            &mut self.unsub_rx,
            &mut self.resume,
            self.cancel,
            journal,
            operations,
            resource_kinds,
        )
        .await?;
        warn!(satellite = %self.host, reason = %reason, "hub link lost; scheduling redial");
        Some(reason)
    }

    /// Say that the satellite needs `reason`, and return once a new look at it
    /// is worth it. An inbound satellite dials by itself; no other is dialed
    /// again before someone asks for it or [`RECHECK_ANYWAY`]. `None` ends the
    /// link.
    pub(super) async fn leave_alone(
        &mut self,
        statuses: &HubLinkStatuses,
        reason: &str,
        news: bool,
        inbound: bool,
    ) -> Option<()> {
        if news {
            warn!(satellite = %self.host, %reason, "satellite speaks another protocol");
        }
        let reason = reason.to_owned();
        statuses.set(
            self.host,
            LinkStatus::NeedsUpdating {
                reason: reason.clone(),
            },
        );
        if inbound {
            return Some(());
        }
        self.drain_until_asked(RECHECK_AFTER, &reason).await
    }

    /// [`Self::drain_until`] a relay request comes in after `quiet` has passed,
    /// or [`RECHECK_ANYWAY`] has. The request still fails with `why`; it is what
    /// makes a new look worth it sooner.
    pub(super) async fn drain_until_asked(&mut self, quiet: Duration, why: &str) -> Option<()> {
        let anyway = tokio::time::sleep(RECHECK_ANYWAY);
        tokio::pin!(anyway);
        self.drain_until(tokio::time::sleep(quiet), why).await?;
        loop {
            tokio::select! {
                () = &mut anyway => return Some(()),
                () = self.cancel.cancelled() => return None,
                request = self.relay_rx.recv() => {
                    crate::hub::relay::fail_fast(request?.request, self.host, why);
                    return Some(());
                }
                unsubscribe = self.unsub_rx.recv() => {
                    self.resume.withdraw(&unsubscribe?.unsubscribe);
                }
            }
        }
    }

    /// Await `until` while no link is up to carry relay traffic: every
    /// relay request fails fast with `why`, and unsubscribes withdraw what
    /// the next connection would resume. `None` means the supervisor
    /// should exit: `cancel` fired, or every relay or unsubscribe handle was
    /// dropped.
    pub(super) async fn drain_until<F: std::future::Future>(
        &mut self,
        until: F,
        why: &str,
    ) -> Option<F::Output> {
        tokio::pin!(until);
        loop {
            tokio::select! {
                () = self.cancel.cancelled() => return None,
                request = self.relay_rx.recv() => {
                    crate::hub::relay::fail_fast(request?.request, self.host, why);
                }
                unsubscribe = self.unsub_rx.recv() => {
                    // Removal only, so a withdrawal pinned to any link applies.
                    self.resume.withdraw(&unsubscribe?.unsubscribe);
                }
                output = &mut until => return Some(output),
            }
        }
    }
}

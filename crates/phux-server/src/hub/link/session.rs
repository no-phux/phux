//! One link's supervisor and its relay session: dial, negotiate, serve, reconnect.

use super::{
    AbortOnDrop, Arc, BACKOFF_BASE, BACKOFF_CAP, Backoff, CancellationToken, Cell, DialSpec,
    Duration, FramingError, HubEntry, HubLinkStatuses, LINK_KEEPALIVE_INTERVAL, LINK_SEND_TIMEOUT,
    LINK_WRITE_QUEUE, LinkConn, LinkReader, LinkStatus, LinkTransport, LinkWrite, PROTOCOL_VERSION,
    QueuedLinkWrite, RELAY_DELIVERY_RETRY_INTERVAL, Rc, SatelliteHost, drive_link_writer,
    encode_frame_too_large, info, plan_link, queue_link_write, read_link_token, warn,
};

/// Supervise one satellite link: plan, dial, relay, redial, until `cancel`
/// or every relay handle is dropped. A refused link still drains its
/// mailbox with typed errors.
pub(crate) async fn run_link<T: LinkTransport>(
    host: SatelliteHost,
    entry: HubEntry,
    transport: T,
    statuses: HubLinkStatuses,
    mailbox: crate::hub::relay::RelayMailbox,
    cancel: CancellationToken,
) {
    let crate::hub::relay::RelayMailbox {
        requests: relay_rx,
        unsubscribes: unsub_rx,
        journal,
        operations,
        resource_kinds,
    } = mailbox;
    let mut inbox = LinkInbox {
        host: &host,
        relay_rx,
        unsub_rx,
        cancel: &cancel,
        resume: crate::hub::relay::RelayResume::default(),
    };
    let spec = match plan_link(&entry) {
        Ok(spec) => spec,
        Err(refusal) => return refuse_link(&statuses, &refusal, &mut inbox).await,
    };

    let mut backoff = Backoff::new(BACKOFF_BASE, BACKOFF_CAP);
    // Which side to update, while the satellite speaks another major.
    let mut other_major: Option<String> = None;
    loop {
        let attempt = backoff.failures().saturating_add(1);
        let inbound = matches!(spec, DialSpec::Inbound);
        if other_major.is_none() {
            statuses.set(&host, dialing(inbound, attempt));
        }
        let connect = async {
            // Re-read the token every attempt (rotation).
            let token = read_link_token(spec.token_file())?;
            transport.connect(&host, &spec, token).await
        };
        // Fail relay requests fast while the dial is in flight.
        let why = other_major.as_deref().unwrap_or("link is connecting");
        let Some(outcome) = inbox.drain_until(connect, why).await else {
            return;
        };
        let known = std::mem::take(&mut other_major);
        if let Err(error) = &outcome
            && let Some(reason) = other_major_reason(&host, error)
        {
            let news = known.as_ref() != Some(&reason);
            if inbox
                .leave_alone(&statuses, &reason, news, inbound)
                .await
                .is_none()
            {
                return;
            }
            other_major = Some(reason);
            continue;
        }

        let (failed_attempt, last_error) = match outcome {
            Ok(conn) => {
                info!(satellite = %host, target = %spec, "hub link established");
                statuses.set(&host, LinkStatus::Connected);
                let connected_at = tokio::time::Instant::now();
                let Some(reason) = inbox
                    .relay(
                        conn,
                        journal.as_ref(),
                        &operations,
                        Arc::clone(&resource_kinds),
                    )
                    .await
                else {
                    return;
                };
                // A fast death is a failed attempt (`settle_after_loss`).
                (backoff.settle_after_loss(connected_at.elapsed()), reason)
            }
            Err(error) => {
                warn!(
                    satellite = %host,
                    target = %spec,
                    attempt,
                    error = %error,
                    "hub link attempt failed"
                );
                (attempt, error)
            }
        };

        // An inbound satellite redials on its own backoff; waiting here too
        // would only leave its new connection idle.
        let retry_in = if inbound {
            Duration::ZERO
        } else {
            backoff.next_delay()
        };
        statuses.set(
            &host,
            LinkStatus::Backoff {
                attempt: failed_attempt,
                retry_in,
                last_error,
            },
        );
        let why = "link is backing off before redial";
        let slept = inbox.drain_until(tokio::time::sleep(retry_in), why).await;
        if slept.is_none() {
            return;
        }
    }
}

/// The status of a link that is being dialed, or that waits to be.
const fn dialing(inbound: bool, attempt: u32) -> LinkStatus {
    if inbound {
        LinkStatus::Awaiting
    } else {
        LinkStatus::Connecting { attempt }
    }
}

/// How long the hub leaves a satellite of another protocol major alone, even
/// when it is asked for.
const RECHECK_AFTER: Duration = Duration::from_secs(60);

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
/// between connections, and hands to [`run_relay_session`] during one.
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
    async fn relay<C: LinkConn>(
        &mut self,
        conn: C,
        journal: Option<&crate::state::SharedState>,
        operations: &crate::hub::operation_fence::OperationFence,
        resource_kinds: crate::hub::relay::ResourceKindCatalog,
    ) -> Option<String> {
        let reason = run_relay_session(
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
    /// again before someone asks for it. `None` ends the link.
    async fn leave_alone(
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

    /// [`Self::drain_until`] a relay request comes in after `quiet` has passed.
    /// That one still fails with `why`; it is what makes a new look worth it.
    async fn drain_until_asked(&mut self, quiet: Duration, why: &str) -> Option<()> {
        self.drain_until(tokio::time::sleep(quiet), why).await?;
        loop {
            tokio::select! {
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

/// Drive one established connection's relay session. `Some(reason)` means
/// the connection was lost (redial); `None` means exit. Session teardown
/// runs on every path.
#[allow(
    clippy::too_many_arguments,
    reason = "ADR-0014: one LocalSet session receives its connection, queues, and incarnation-scoped shared facts"
)]
pub(super) async fn run_relay_session<C: LinkConn>(
    host: &SatelliteHost,
    conn: C,
    relay_rx: &mut tokio::sync::mpsc::Receiver<crate::hub::relay::QueuedRelayRequest>,
    unsub_rx: &mut tokio::sync::mpsc::UnboundedReceiver<crate::hub::relay::QueuedUnsubscribe>,
    resume: &mut crate::hub::relay::RelayResume,
    cancel: &CancellationToken,
    journal: Option<&crate::state::SharedState>,
    operations: &crate::hub::operation_fence::OperationFence,
    resource_kinds: crate::hub::relay::ResourceKindCatalog,
) -> Option<String> {
    if cancel.is_cancelled() {
        return None;
    }
    let mut session = match negotiated_relay_session(host, &conn) {
        Ok(session) => session,
        Err(error) => return Some(error),
    };
    session.set_resource_kinds(resource_kinds);
    session.set_journal(journal.cloned());
    if resume.satellite_restarted(session.incarnation()) {
        forget_restarted_satellite(host, relay_rx, journal);
    }
    session.set_operation_fence(operations.clone());
    session.resume(std::mem::take(resume));
    let (mut reader, writer) = conn.into_parts();
    let (write_tx, write_rx) = tokio::sync::mpsc::channel(LINK_WRITE_QUEUE);
    let queued_write_bytes = Rc::new(Cell::new(0usize));
    let (write_error_tx, mut write_error_rx) = tokio::sync::mpsc::channel(1);
    let _writer_task = AbortOnDrop(tokio::task::spawn_local(drive_link_writer(
        writer,
        write_rx,
        write_error_tx,
    )));
    // First housekeeping tick one interval out.
    let mut keepalive = tokio::time::interval_at(
        tokio::time::Instant::now() + LINK_KEEPALIVE_INTERVAL,
        LINK_KEEPALIVE_INTERVAL,
    );
    keepalive.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut delivery_retry = tokio::time::interval(RELAY_DELIVERY_RETRY_INTERVAL);
    delivery_retry.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let (lost, reason) = loop {
        tokio::select! {
            () = cancel.cancelled() => break (false, "hub is shutting down".to_owned()),
            error = write_error_rx.recv() => {
                break (true, error.unwrap_or_else(|| "satellite writer stopped".to_owned()));
            }
            request = relay_rx.recv() => {
                let Some(request) = request else {
                    break (false, "relay handles dropped".to_owned());
                };
                let frames = session.handle_queued_request(request);
                if let Err(error) = queue_link_write(&write_tx, &queued_write_bytes, LinkWrite::Frames(frames)) {
                    break (true, error);
                }
            }
            unsubscribe = unsub_rx.recv() => {
                // Apply the withdrawal and detach upstream where the last
                // proxy left.
                let Some(unsubscribe) = unsubscribe else {
                    break (false, "relay handles dropped".to_owned());
                };
                let frames = session.handle_queued_unsubscribe(unsubscribe);
                if let Err(error) = queue_link_write(&write_tx, &queued_write_bytes, LinkWrite::Frames(frames)) {
                    break (true, error);
                }
            }
            inbound = reader.recv_frame() => {
                if let Err(error) = handle_relay_inbound(
                    &mut reader,
                    inbound,
                    &mut session,
                    &write_tx,
                    &queued_write_bytes,
                ).await {
                    break (true, error);
                }
            },
            _ = keepalive.tick() => {
                if let Err(error) = maintain_relay_session(&mut session) {
                    break (true, error);
                }
                if let Err(error) = queue_link_write(&write_tx, &queued_write_bytes, LinkWrite::Keepalive) {
                    break (true, error);
                }
            }
            _ = delivery_retry.tick() => {
                session.flush_pending_snapshots();
                let mut frames = session.take_delivery_detaches();
                frames.extend(session.settle_undrawn());
                if let Err(error) = queue_link_write(&write_tx, &queued_write_bytes, LinkWrite::Frames(frames)) {
                    break (true, error);
                }
            }
        }
    };
    drop(write_tx);
    *resume = session.teardown(&reason);
    lost.then_some(reason)
}

/// The satellite is another process: its terminal ids name other panes. Typing
/// a consumer attached under the old ids must land in none of them, queued or
/// still to come.
fn forget_restarted_satellite(
    host: &SatelliteHost,
    relay_rx: &mut tokio::sync::mpsc::Receiver<crate::hub::relay::QueuedRelayRequest>,
    journal: Option<&crate::state::SharedState>,
) {
    while let Ok(queued) = relay_rx.try_recv() {
        crate::hub::relay::fail_fast(queued.request, host, "the satellite restarted");
    }
    if let Some(journal) = journal {
        journal.with_mut(|s| s.federation_mut().forget_satellite_proxy_attaches(host));
    }
}

pub(super) fn negotiated_relay_session<C: LinkConn>(
    host: &SatelliteHost,
    conn: &C,
) -> Result<crate::hub::relay::RelaySession, String> {
    let profile = conn.bootstrap_profile()?;
    let limits = conn.bootstrap_limits()?;
    let features = conn.server_features()?;
    let features_ext = conn.server_features_ext()?;
    let features_ext2 = conn.server_features_ext2()?;
    info!(satellite = %host, ?profile, "hub relay using negotiated bootstrap profile");
    let mut session =
        crate::hub::relay::RelaySession::new_negotiated(host.clone(), limits, profile, features);
    session.set_satellite_features_ext(features_ext);
    session.set_satellite_features_ext2(features_ext2);
    session.set_incarnation(conn.satellite_incarnation());
    Ok(session)
}

pub(super) async fn handle_relay_inbound<R: LinkReader>(
    reader: &mut R,
    inbound: Result<Option<Vec<u8>>, String>,
    session: &mut crate::hub::relay::RelaySession,
    write_tx: &tokio::sync::mpsc::Sender<QueuedLinkWrite>,
    queued_write_bytes: &Rc<Cell<usize>>,
) -> Result<(), String> {
    match inbound {
        Ok(Some(frame)) => {
            handle_satellite_frame(session, &frame)?;
            queue_link_write(
                write_tx,
                queued_write_bytes,
                LinkWrite::Frames(session.take_delivery_detaches()),
            )
        }
        Ok(None) => Err("connection closed by satellite".to_owned()),
        Err(error) => {
            if let Some(violation) = reader.take_framing_violation() {
                send_framing_goodbye(write_tx, queued_write_bytes, violation).await;
            }
            Err(error)
        }
    }
}

/// Dispatch one satellite frame. A newer 1.x satellite may send a value
/// this build does not know (an unknown frame type, tag, or enum value);
/// that frame is skipped, not fatal, and a request it answered is settled
/// `UNREADABLE_REPLY` (outcome not stated) so its waiter does not hang.
/// Malformed bytes and every other relay failure still end the link.
///
/// The frame is re-decoded only after the relay refused it, so the hot
/// path decodes once.
pub(super) fn handle_satellite_frame(
    session: &mut crate::hub::relay::RelaySession,
    framed: &[u8],
) -> Result<(), String> {
    let Err(error) = session.handle_inbound(framed) else {
        return Ok(());
    };
    let Err(decode) = phux_protocol::wire::frame::FrameKind::decode(framed) else {
        return Err(error);
    };
    // `UNREADABLE_REPLY`, never `UNSUPPORTED`: the satellite may have acted,
    // so the request settles with the outcome not stated (a retry could
    // repeat input, a spawn may have created a pane).
    let Ok(settle) = phux_protocol::wire::decode::newer_server_fallback(framed, decode) else {
        return Err(error);
    };
    warn!("satellite sent a frame this hub cannot read; skipping it");
    let Some(settle) = settle else {
        return Ok(());
    };
    let mut encoded = bytes::BytesMut::new();
    settle.encode(&mut encoded);
    session.handle_inbound(&encoded)
}

pub(super) async fn send_framing_goodbye(
    write_tx: &tokio::sync::mpsc::Sender<QueuedLinkWrite>,
    queued_write_bytes: &Rc<Cell<usize>>,
    violation: FramingError,
) {
    let (sent, received) = tokio::sync::oneshot::channel();
    if queue_link_write(
        write_tx,
        queued_write_bytes,
        LinkWrite::Final(encode_frame_too_large(violation), sent),
    )
    .is_ok()
    {
        let _ = tokio::time::timeout(LINK_SEND_TIMEOUT, received).await;
    }
}

/// Bound reply retention and retry slow snapshots before probing the transport.
pub(super) fn maintain_relay_session(
    session: &mut crate::hub::relay::RelaySession,
) -> Result<(), String> {
    session.check_detach_deadlines()?;
    session.prune_abandoned();
    Ok(())
}

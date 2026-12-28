//! The producer handle a consumer path uses to reach one satellite relay.

use super::{
    Arc, AtomicU64, ClientId, Command, CommandResult, DirectoryListingResult, ErrorCode, FrameKind,
    Mutex, Ordering, Outbound, PathQueryResult, ProxySubscription, RELAY_COMMAND_TIMEOUT,
    RELAY_INVENTORY_DEADLINE, RELAY_LIST_DEADLINE, RELAY_MAILBOX, RelayCatalog, RelayHandle,
    RelayMailbox, RelayRequest, SatelliteHost, SatelliteSpawn, SpawnError, SpawnResult, StateScope,
    Unsubscribe, WithdrawalReceipt, debug, listing_refusal, lock_withdrawal_outcome, mpsc, oneshot,
    path_refusal, trace, warn,
};

mod catalog;

/// A dropped waiter owns withdrawal, including an already queued registration.
struct PendingSubscription {
    unsub_tx: mpsc::UnboundedSender<super::QueuedUnsubscribe>,
    client: ClientId,
    terminal: u32,
    seq: u64,
    epoch: u64,
    armed: bool,
}

impl Drop for PendingSubscription {
    fn drop(&mut self) {
        if self.armed {
            let _ = self.unsub_tx.send(super::QueuedUnsubscribe {
                epoch: self.epoch,
                unsubscribe: Unsubscribe::Terminal {
                    client: self.client,
                    terminal: self.terminal,
                    seq: self.seq,
                    reply: None,
                },
            });
        }
    }
}

impl RelayHandle {
    /// Pair a fresh handle with the mailbox its link supervisor drains.
    pub(crate) fn new(host: SatelliteHost) -> (Self, RelayMailbox) {
        let (tx, rx) = mpsc::channel(RELAY_MAILBOX);
        let (unsub_tx, unsub_rx) = mpsc::unbounded_channel();
        let resource_kinds = Arc::new(Mutex::new(RelayCatalog::default()));
        (
            Self {
                host,
                tx,
                unsub_tx,
                seq: Arc::new(AtomicU64::new(1)),
                resource_kinds: Arc::clone(&resource_kinds),
                epoch: None,
                owner: None,
            },
            RelayMailbox {
                requests: rx,
                unsubscribes: unsub_rx,
                journal: None,
                operations: crate::hub::operation_fence::OperationFence::default(),
                resource_kinds,
            },
        )
    }

    /// Bind a routing decision to its observed link, never a later redial.
    pub(crate) fn pinned(&self) -> Self {
        let mut handle = self.clone();
        handle.epoch = Some(self.link_epoch());
        handle
    }
    pub(crate) fn for_consumer(&self, owner: tokio_util::sync::CancellationToken) -> Self {
        let mut handle = self.pinned();
        if handle.owner.is_none() {
            handle.owner = Some(owner);
        }
        handle
    }

    pub(crate) fn link_epoch(&self) -> u64 {
        self.epoch.unwrap_or_else(|| {
            self.resource_kinds
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .epoch
        })
    }

    fn link_is_current(&self) -> bool {
        self.epoch.is_none_or(|epoch| {
            self.resource_kinds
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .epoch
                == epoch
        })
    }

    fn expired_link(&self) -> CommandResult {
        CommandResult::error(
            ErrorCode::SatelliteUnreachable,
            format!("satellite {} link changed during the request", self.host),
        )
    }

    /// Rejected payloads are not retried; callers need only full versus closed
    /// to settle their retained receipt, path, or consumer mailbox.
    fn try_send(&self, request: RelayRequest) -> Result<(), mpsc::error::TrySendError<()>> {
        let queued = super::QueuedRelayRequest {
            epoch: self.link_epoch(),
            owner: self.owner.clone(),
            request,
        };
        self.tx.try_send(queued).map_err(|error| match error {
            mpsc::error::TrySendError::Full(_) => mpsc::error::TrySendError::Full(()),
            mpsc::error::TrySendError::Closed(_) => mpsc::error::TrySendError::Closed(()),
        })
    }

    /// Next issue-order token. `Relaxed` suffices on the single-threaded hub.
    fn next_seq(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::Relaxed)
    }

    /// The satellite host this handle relays to.
    pub(crate) const fn host(&self) -> &SatelliteHost {
        &self.host
    }

    /// Relay `command` and await the result. Fails fast with a typed error on
    /// a full mailbox or dead link, and is bounded by
    /// [`RELAY_COMMAND_TIMEOUT`], because callers await this inline in a
    /// consumer's read loop.
    pub(crate) async fn command(&self, command: Command) -> CommandResult {
        self.command_inner(command, None).await
    }

    /// Relay a whole-server `GET_STATE`, bounded at
    /// [`RELAY_INVENTORY_DEADLINE`].
    pub(crate) async fn inventory(&self) -> CommandResult {
        let command = self.command(Command::GetState {
            scope: StateScope::Server,
        });
        tokio::time::timeout(RELAY_INVENTORY_DEADLINE, command)
            .await
            .unwrap_or_else(|_| {
                CommandResult::error(
                    ErrorCode::SatelliteUnreachable,
                    format!(
                        "satellite {} did not answer within {}s",
                        self.host,
                        RELAY_INVENTORY_DEADLINE.as_secs()
                    ),
                )
            })
    }

    /// Relay `command` and register `subscription` atomically with the
    /// enqueue (for `SUBSCRIBE_RESOURCE_EVENTS` and `ATTACH_RESOURCE`).
    pub(crate) async fn command_subscribing(
        &self,
        command: Command,
        subscription: ProxySubscription,
    ) -> CommandResult {
        self.command_inner(command, Some(subscription)).await
    }

    /// Relay `command` from consumer `actor`. Keyed commands go through the
    /// capability check and incarnation fence; others relay as
    /// [`Self::command`].
    pub(crate) async fn command_from(&self, command: Command, actor: ClientId) -> CommandResult {
        if crate::hub::operation_fence::fenced_key(&command).is_none() {
            return self.command(command).await;
        }
        let (reply, rx) = oneshot::channel();
        self.send_and_await(
            RelayRequest::Keyed {
                command,
                actor,
                reply,
            },
            rx,
            None,
        )
        .await
    }

    async fn command_inner(
        &self,
        command: Command,
        subscribe: Option<ProxySubscription>,
    ) -> CommandResult {
        // Stamp the issue-order token before it can race a later detach.
        let subscribe = subscribe.map(|mut sub| {
            sub.seq = self.next_seq();
            sub
        });
        let (reply, rx) = oneshot::channel();
        let mut registration = subscribe.as_ref().map(|sub| PendingSubscription {
            unsub_tx: self.unsub_tx.clone(),
            client: sub.client,
            terminal: sub.terminal,
            seq: sub.seq + 1,
            epoch: self.link_epoch(),
            armed: true,
        });
        self.send_and_await(
            RelayRequest::Command {
                command,
                reply,
                subscribe,
            },
            rx,
            registration.as_mut(),
        )
        .await
    }

    /// Enqueue a correlated relay request and await its reply, failing fast
    /// on a saturated or dead link and bounded by [`RELAY_COMMAND_TIMEOUT`].
    async fn send_and_await(
        &self,
        request: RelayRequest,
        rx: oneshot::Receiver<CommandResult>,
        registration: Option<&mut PendingSubscription>,
    ) -> CommandResult {
        match self.try_send(request) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(())) => {
                if let Some(registration) = registration {
                    registration.armed = false;
                }
                return CommandResult::error(
                    ErrorCode::ResourceExhausted,
                    format!("satellite {} link is saturated; retry", self.host),
                );
            }
            Err(mpsc::error::TrySendError::Closed(())) => {
                if let Some(registration) = registration {
                    registration.armed = false;
                }
                return CommandResult::error(
                    ErrorCode::SatelliteUnreachable,
                    format!("satellite {} link is down", self.host),
                );
            }
        }
        match tokio::time::timeout(RELAY_COMMAND_TIMEOUT, rx).await {
            Ok(Ok(result)) => {
                if let Some(registration) = registration {
                    registration.armed = false;
                }
                result
            }
            Ok(Err(_)) => CommandResult::error(
                ErrorCode::SatelliteUnreachable,
                format!("satellite {} link dropped before the reply", self.host),
            ),
            Err(_) => CommandResult::Error {
                code: ErrorCode::SatelliteUnreachable,
                message: format!(
                    "satellite {} did not answer within {}s",
                    self.host,
                    RELAY_COMMAND_TIMEOUT.as_secs()
                ),
            },
        }
    }

    /// Relay a `SPAWN_RESOURCE` with the same fail-fast, bounded contract as
    /// [`Self::command`]: a full mailbox is `SpawnFailed` (retryable), a dead
    /// or silent link `SatelliteUnreachable`.
    pub(crate) async fn spawn(&self, spawn: SatelliteSpawn) -> SpawnResult {
        let (reply, rx) = oneshot::channel();
        match self.try_send(RelayRequest::Spawn { spawn, reply }) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(())) => {
                return SpawnResult::Err(SpawnError::SpawnFailed(format!(
                    "satellite {} link is saturated; retry",
                    self.host
                )));
            }
            Err(mpsc::error::TrySendError::Closed(())) => {
                return SpawnResult::Err(SpawnError::SatelliteUnreachable(format!(
                    "satellite {} link is down",
                    self.host
                )));
            }
        }
        match tokio::time::timeout(RELAY_COMMAND_TIMEOUT, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => SpawnResult::Err(SpawnError::SatelliteUnreachable(format!(
                "satellite {} link dropped before the spawn reply",
                self.host
            ))),
            Err(_) => SpawnResult::Err(SpawnError::SatelliteUnreachable(format!(
                "satellite {} did not answer the spawn within {}s",
                self.host,
                RELAY_COMMAND_TIMEOUT.as_secs()
            ))),
        }
    }

    /// Relay a `LIST_DIRECTORY`, fail-fast and bounded at
    /// [`RELAY_LIST_DEADLINE`]; every failure names the host.
    pub(crate) async fn list_directory(&self, path: String) -> DirectoryListingResult {
        let attempted = path.clone();
        let (reply, rx) = oneshot::channel();
        if let Err(err) = self.try_send(RelayRequest::ListDirectory { path, reply }) {
            let why = match err {
                mpsc::error::TrySendError::Full(()) => "link is saturated; retry",
                mpsc::error::TrySendError::Closed(()) => "link is down",
            };
            return Err(listing_refusal(
                &attempted,
                format!("satellite {} {why}", self.host),
            ));
        }
        match tokio::time::timeout(RELAY_LIST_DEADLINE, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(listing_refusal(
                &attempted,
                format!("satellite {} link dropped before the listing", self.host),
            )),
            Err(_) => Err(listing_refusal(
                &attempted,
                format!(
                    "satellite {} did not answer the listing within {}s",
                    self.host,
                    RELAY_LIST_DEADLINE.as_secs()
                ),
            )),
        }
    }

    /// Query paths on this satellite, with a bounded typed refusal on failure.
    pub(crate) async fn path_query(
        &self,
        root: String,
        query: String,
        recursive: bool,
    ) -> PathQueryResult {
        let attempted = root.clone();
        let (reply, rx) = oneshot::channel();
        if let Err(err) = self.try_send(RelayRequest::PathQuery {
            root,
            query,
            recursive,
            reply,
        }) {
            let why = match err {
                mpsc::error::TrySendError::Full(()) => "link is saturated; retry",
                mpsc::error::TrySendError::Closed(()) => "link is down",
            };
            return Err(path_refusal(
                &attempted,
                format!("satellite {} {why}", self.host),
            ));
        }
        match tokio::time::timeout(RELAY_LIST_DEADLINE, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(path_refusal(
                &attempted,
                format!(
                    "satellite {} link dropped before the path results",
                    self.host
                ),
            )),
            Err(_) => Err(path_refusal(
                &attempted,
                format!(
                    "satellite {} did not answer the path query within {}s",
                    self.host,
                    RELAY_LIST_DEADLINE.as_secs()
                ),
            )),
        }
    }

    /// Relay `command` without awaiting (`KILL_RESOURCES` tolerates a skip).
    pub(crate) fn command_detached(&self, command: Command) {
        let (reply, _rx) = oneshot::channel();
        if self
            .try_send(RelayRequest::Command {
                command,
                reply,
                subscribe: None,
            })
            .is_err()
        {
            debug!(satellite = %self.host, "detached satellite command dropped (link down or saturated)");
        }
    }

    /// Relay an uncorrelated frame; drops are logged by semantic class and
    /// never retried.
    pub(crate) fn forward(&self, frame: FrameKind) {
        let category = forward_drop_category(&frame);
        if let Err(err) = self.try_send(RelayRequest::Forward { frame }) {
            warn!(
                satellite = %self.host,
                reason = %trysend_reason(err),
                category,
                disposition = "dropped_before_satellite",
                retry = false,
                "satellite relay frame was not forwarded"
            );
        }
    }

    /// Register a proxy subscription and forward `forward` atomically. On a
    /// full or dead link nothing is registered, the consumer gets a typed
    /// `ERROR` push, and this returns `false` so the caller rolls back.
    pub(crate) fn subscribe(
        &self,
        mut subscription: ProxySubscription,
        forward: FrameKind,
    ) -> bool {
        subscription.seq = self.next_seq();
        let consumer = subscription.out_tx.clone();
        let terminal = subscription.terminal;
        let Err(err) = self.try_send(RelayRequest::Subscribe {
            subscription,
            forward,
        }) else {
            return true;
        };
        {
            let (code, message) = match err {
                mpsc::error::TrySendError::Full(()) => (
                    ErrorCode::ResourceExhausted,
                    format!("satellite {} link is saturated; retry", self.host),
                ),
                mpsc::error::TrySendError::Closed(()) => (
                    ErrorCode::SatelliteUnreachable,
                    format!("satellite {} link is down", self.host),
                ),
            };
            warn!(
                satellite = %self.host,
                terminal,
                %message,
                "satellite proxy subscription refused; notifying consumer"
            );
            let _ = consumer.try_send(Outbound::Frame(FrameKind::Error {
                request_id: None,
                code,
                message,
            }));
        }
        false
    }

    /// Ask the link to mirror `terminal`'s agent metadata (ADR-0136). A full
    /// or dead mailbox drops the request; the next inventory retries.
    pub(crate) fn mirror_terminal(&self, terminal: u32) {
        if let Err(err) = self.try_send(RelayRequest::MirrorTerminal { terminal }) {
            trace!(
                satellite = %self.host,
                terminal,
                reason = %trysend_reason(err),
                "agent metadata mirror was not queued"
            );
        }
    }

    /// Drop every proxy subscription `client` holds on this link, via the
    /// undroppable unsubscribe channel.
    pub(crate) fn unsubscribe_client(&self, client: ClientId) {
        let _ = self.unsub_tx.send(super::QueuedUnsubscribe {
            epoch: self.link_epoch(),
            unsubscribe: Unsubscribe::Client(client),
        });
    }

    /// Drop `client`'s subscription to one terminal and wait for the proxy
    /// withdrawal, bounded by [`RELAY_COMMAND_TIMEOUT`].
    pub(crate) async fn unsubscribe_resource(
        &self,
        client: ClientId,
        terminal: u32,
    ) -> CommandResult {
        let seq = self.next_seq();
        let (reply, received) = oneshot::channel();
        let reply = WithdrawalReceipt::new(reply);
        let outcome = Arc::clone(&reply.outcome);
        let _ = self.unsub_tx.send(super::QueuedUnsubscribe {
            epoch: self.link_epoch(),
            unsubscribe: Unsubscribe::Terminal {
                client,
                terminal,
                seq,
                reply: Some(reply),
            },
        });
        // A dropped receipt means no live session, hence no proxy. A timeout
        // cancels an unapplied withdrawal; if it already applied, report that.
        match tokio::time::timeout(RELAY_COMMAND_TIMEOUT, received).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => CommandResult::Ok,
            Err(_) => lock_withdrawal_outcome(&outcome).get_or_insert_with(|| CommandResult::Error {
                code: ErrorCode::SatelliteUnreachable,
                message: format!(
                    "satellite {} proxy withdrawal cancelled before application after {}s; subscription preserved",
                    self.host,
                    RELAY_COMMAND_TIMEOUT.as_secs()
                ),
            }).clone(),
        }
    }
}

pub(super) const fn trysend_reason(err: mpsc::error::TrySendError<()>) -> &'static str {
    match err {
        mpsc::error::TrySendError::Full(()) => "mailbox full",
        mpsc::error::TrySendError::Closed(()) => "link task gone",
    }
}

pub(super) const fn forward_drop_category(frame: &FrameKind) -> &'static str {
    match frame {
        FrameKind::InputKey { .. }
        | FrameKind::InputMouse { .. }
        | FrameKind::InputFocus { .. }
        | FrameKind::InputPaste { .. } => "input_unacknowledged",
        FrameKind::FrameAck { .. } => "state_ack",
        _ => "uncorrelated_control",
    }
}

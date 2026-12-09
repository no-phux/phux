//! Session lifetime, reconnect policy, and the control-plane pump.

use std::pin::Pin;
use std::time::Duration;

use bytes::Bytes;
use phux_dial::DialError;
use tokio::sync::watch;
use tokio::time::Instant;

use super::establish::dial;
use super::io::{Io, LinkError};
use super::trace::{self, AttemptTrace};
use super::{ConnectOptions, ConnectionEnd, Shared, Signals, Target, Transport, Wake, lock};
use crate::reconnect::{earned_immediate, ladder_for};

use crate::control::{ControlError, Status};

pub(crate) mod frames;
mod ping;
mod silence;

/// How long an attached session may sit with no inbound bytes before a probe.
/// A busy session never reaches it: any inbound frame pushes the deadline out.
const QUIET_PROBE: Duration = Duration::from_secs(10);

enum Decision {
    Stop,
    RetryNow,
    RetryBackoff,
}

struct Attempt {
    end: ConnectionEnd,
    was_attached: bool,
    elapsed: Duration,
}

fn attempt(end: ConnectionEnd, was_attached: bool, started: std::time::Instant) -> Attempt {
    Attempt {
        end,
        was_attached,
        elapsed: started.elapsed(),
    }
}

/// A local socket inherits the upgrade poll unless the caller chose a ladder.
fn options_for(target: &Target, options: ConnectOptions) -> ConnectOptions {
    let local_socket = matches!(target.transport, Transport::Uds(_) | Transport::Wsl { .. });
    ConnectOptions {
        ladder: ladder_for(local_socket, options.ladder),
        ..options
    }
}

/// Run one session to its end: connect, then reconnect with backoff on
/// drops, until the consumer closes it or a refusal ends it.
pub async fn run_session(
    target: Target,
    options: ConnectOptions,
    shared: Shared,
    mut signals: Signals,
    wake: Wake,
) {
    let options = options_for(&target, options);
    let mut backoff = options.ladder.floor;
    let mut attempts: u32 = 0;
    let mut ladder_deadline = None;
    let connection_id = AttemptTrace::connection();
    loop {
        attempts += 1;
        // A person's time, so before the budget below.
        if let Some(end) = super::ssh::sign_in(&target, &mut signals.close).await {
            finish_attempt(&shared, end, attempts, options.initial_attempts);
            wake();
            return;
        }
        // The never-attached deadline: armed from the first dial, moot once
        // a handshake lands. It bounds how long a session may spend having
        // never attached, never how long an attached session may run.
        let ladder_deadline = *ladder_deadline
            .get_or_insert_with(|| tokio::time::Instant::now() + options.initial_budget);
        let trace = AttemptTrace::new(connection_id, attempts);
        trace.record("attempt_started");
        let Some(tried) = trace
            .scope(run_attempt(
                &target,
                options,
                &shared,
                &mut signals,
                &wake,
                ladder_deadline,
            ))
            .await
        else {
            fail(&shared, None, &wake);
            trace.record("session_ended");
            return;
        };
        // Attached at the moment the connection ended means it was
        // healthy until the drop: the next ladder starts from the floor.
        if tried.was_attached {
            backoff = options.ladder.floor;
        }
        trace.record(end_phase(&tried.end));
        let end = silence::explain(&target, tried.end).await;
        match finish_attempt(&shared, end, attempts, options.initial_attempts) {
            Decision::Stop => {
                trace.record("session_ended");
                wake();
                return;
            }
            Decision::RetryNow => wake(),
            // A settled session redials before sleeping. The floor still
            // applies when that redial never attaches.
            Decision::RetryBackoff if earned_immediate(tried.was_attached, tried.elapsed) => {
                wake();
            }
            Decision::RetryBackoff => {
                wake();
                if wait_to_retry(backoff, &shared, &mut signals, &wake).await {
                    trace.record("session_ended");
                    return;
                }
                backoff = options.ladder.next(backoff);
            }
        }
    }
}

const fn end_phase(end: &ConnectionEnd) -> &'static str {
    match end {
        ConnectionEnd::Closed => "end_closed",
        ConnectionEnd::Dropped(_) => "end_dropped",
        ConnectionEnd::Refused(_) => "end_refused",
        ConnectionEnd::Resync => "end_resync",
    }
}

async fn wait_to_retry(
    backoff: Duration,
    shared: &Shared,
    signals: &mut Signals,
    wake: &Wake,
) -> bool {
    let retry = tokio::time::sleep(backoff);
    tokio::pin!(retry);
    loop {
        let expiry = expiry_wait(shared);
        tokio::select! {
            () = &mut retry => return false,
            () = signal(&mut signals.nudge) => return false,
            () = signal(&mut signals.resync) => return false,
            // No socket to migrate while waiting: a new path is a reason to
            // dial now rather than finish the backoff the old one earned.
            () = signal(&mut signals.rebind) => return false,
            () = tokio::time::sleep(expiry) => expire_operations(shared, wake),
            () = closed(&mut signals.close) => {
                lock(shared).close();
                wake();
                return true;
            }
        }
    }
}

fn expiry_wait(shared: &Shared) -> Duration {
    lock(shared)
        .next_operation_deadline()
        .map_or_else(crate::control::max_expiry_wait, |deadline| {
            deadline.saturating_duration_since(std::time::Instant::now())
        })
}

fn expire_operations(shared: &Shared, wake: &Wake) {
    let expired = {
        let mut control = lock(shared);
        control.observe_time(std::time::Instant::now());
        control.expire_operations()
    };
    if expired {
        wake();
    }
}

/// One attempt under the never-attached budget. `None` means the budget
/// ran out before any attach.
async fn run_attempt(
    target: &Target,
    options: ConnectOptions,
    shared: &Shared,
    signals: &mut Signals,
    wake: &Wake,
    ladder_deadline: tokio::time::Instant,
) -> Option<Attempt> {
    let connection = run_connection(target, options, shared, signals, wake);
    within_initial_budget(connection, shared, ladder_deadline).await
}

async fn within_initial_budget(
    connection: impl std::future::Future<Output = Attempt>,
    shared: &Shared,
    ladder_deadline: tokio::time::Instant,
) -> Option<Attempt> {
    if lock(shared).attached_once() {
        return Some(connection.await);
    }
    tokio::pin!(connection);
    let budget = tokio::time::sleep_until(ladder_deadline);
    tokio::pin!(budget);
    let mut armed = true;
    loop {
        tokio::select! {
            end = &mut connection => return Some(end),
            () = &mut budget, if armed => {
                if lock(shared).attached_once() {
                    armed = false;
                    continue;
                }
                trace::phase("initial_deadline");
                return None;
            }
        }
    }
}

fn fail(shared: &Shared, message: Option<String>, wake: &Wake) {
    let mut control = lock(shared);
    control.observe_time(std::time::Instant::now());
    let message = message
        .or_else(|| control.last_error().map(str::to_owned))
        .unwrap_or_else(|| "connect: no answer within the initial budget".to_owned());
    control.fail(message);
    drop(control);
    wake();
}

fn finish_attempt(
    shared: &Shared,
    end: ConnectionEnd,
    attempts: u32,
    initial_attempts: u32,
) -> Decision {
    let mut control = lock(shared);
    control.observe_time(std::time::Instant::now());
    match end {
        ConnectionEnd::Closed => {
            control.close();
            Decision::Stop
        }
        ConnectionEnd::Resync => {
            control.connection_lost(None);
            Decision::RetryNow
        }
        ConnectionEnd::Refused(message) => {
            control.fail(message);
            Decision::Stop
        }
        ConnectionEnd::Dropped(message) => {
            if control.attached_once() || attempts < initial_attempts {
                control.connection_lost(message);
                Decision::RetryBackoff
            } else {
                control.fail(message.unwrap_or_else(|| "server closed".to_owned()));
                Decision::Stop
            }
        }
    }
}

/// Wait for a watch signal; a dropped sender parks forever rather than
/// busy-spinning on the closed-channel error.
async fn signal(rx: &mut watch::Receiver<u64>) {
    if rx.changed().await.is_err() {
        std::future::pending::<()>().await;
    }
}

async fn closed(rx: &mut watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    if rx.changed().await.is_err() {
        std::future::pending::<()>().await;
    }
}

/// One connection: dial, handshake, then pump frames until it ends.
/// Returns how it ended, whether it was attached, and how long it lasted.
async fn run_connection(
    target: &Target,
    options: ConnectOptions,
    shared: &Shared,
    signals: &mut Signals,
    wake: &Wake,
) -> Attempt {
    let name = target.name.as_str();
    let started = std::time::Instant::now();
    trace::phase("dial_started");
    // Debug: a redial repeats both lines; the status reports the outcome.
    tracing::debug!(host = name, transport = target.transport.label(), "dialing");
    // A dial runs to `dial_timeout` against a host that accepts and then says
    // nothing. Racing the close signal is what keeps teardown bounded by the
    // consumer rather than by that timeout: a binding that joins this thread
    // on drop would otherwise block a UI for the whole dial.
    let mut io = tokio::select! {
        dialed = dial(target, options) => match dialed {
            Ok(io) => io,
            Err(end) => return attempt(end, false, started),
        },
        () = closed(&mut signals.close) => {
            lock(shared).close();
            return attempt(ConnectionEnd::Closed, false, started);
        }
    };
    trace::phase("dial_connected");
    tracing::debug!(
        host = name,
        transport = target.transport.label(),
        elapsed_ms = started.elapsed().as_millis(),
        "connected"
    );
    let end = Pump::new(name, &mut io, options, shared, signals, wake)
        .run()
        .await;
    let was_attached = lock(shared).status() == Status::Attached;
    io.close();
    attempt(end, was_attached, started)
}

struct Pump<'a> {
    name: &'a str,
    io: &'a mut Io,
    options: ConnectOptions,
    shared: &'a Shared,
    signals: &'a mut Signals,
    wake: &'a Wake,
    probe_deadline: Option<Pin<Box<tokio::time::Sleep>>>,
    /// When the in-flight probe went out.
    probe_sent: Instant,
    /// When a quiet attached session should send its next liveness probe.
    quiet_probe_at: Instant,
}

impl<'a> Pump<'a> {
    fn new(
        name: &'a str,
        io: &'a mut Io,
        options: ConnectOptions,
        shared: &'a Shared,
        signals: &'a mut Signals,
        wake: &'a Wake,
    ) -> Self {
        Self {
            name,
            io,
            options,
            shared,
            signals,
            wake,
            probe_deadline: None,
            probe_sent: Instant::now(),
            quiet_probe_at: Instant::now() + QUIET_PROBE,
        }
    }

    async fn run(&mut self) -> ConnectionEnd {
        // Writes may wait indefinitely when a peer stops reading. Observe
        // close around the whole pump, including the opening HELLO and the
        // writes inside step's selected branches, so joining the driver on
        // teardown never waits for that peer. Cancellation is safe here:
        // this connection is discarded, never resumed after a partial write.
        let mut close = self.signals.close.clone();
        tokio::select! {
            () = closed(&mut close) => ConnectionEnd::Closed,
            end = self.pump() => end,
        }
    }

    async fn pump(&mut self) -> ConnectionEnd {
        if let Err(end) = self.open().await {
            return end;
        }
        loop {
            if let Err(end) = self.step().await {
                return end;
            }
        }
    }

    async fn open(&mut self) -> Result<(), ConnectionEnd> {
        let opening = {
            let mut control = lock(self.shared);
            control.observe_time(std::time::Instant::now());
            control.connection_opened();
            *self
                .signals
                .trace
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = AttemptTrace::current();
            control.take_outbound()
        };
        self.write_all(opening).await?;
        trace::phase("hello_sent");
        // Signals raised while opening are satisfied by this dial and the
        // snapshots it is about to replay.
        self.signals.resync.mark_unchanged();
        self.signals.nudge.mark_unchanged();
        self.signals.rebind.mark_unchanged();
        Ok(())
    }

    async fn step(&mut self) -> Result<(), ConnectionEnd> {
        let expiry = self.expiry_wait();
        tokio::select! {
            () = self.signals.outbound.notified() => self.flush_outbound().await,
            () = signal(&mut self.signals.resync) => {
                trace::phase("resync_requested");
                Err(ConnectionEnd::Resync)
            },
            () = signal(&mut self.signals.nudge) => {
                trace::phase("nudge_requested");
                self.start_probe().await
            },
            () = signal(&mut self.signals.rebind) => {
                trace::phase("path_changed");
                self.rebind().await
            },
            () = wait_for_probe(&mut self.probe_deadline), if self.probe_deadline.is_some() => {
                trace::phase("probe_deadline");
                Err(ConnectionEnd::Dropped(Some("liveness probe timed out".to_owned())))
            }
            () = tokio::time::sleep(expiry) => self.expire_inputs().await,
            inbound = self.io.read_frames() => self.accept_inbound(inbound).await,
            // Re-checked every loop, so a session that attaches while this
            // select is parked starts its quiet clock on the next wake.
            () = tokio::time::sleep_until(self.quiet_probe_at), if self.quiet_probe_due() => {
                self.arm_quiet_probe().await
            }
        }
    }

    /// An attached session with no probe already in flight.
    fn quiet_probe_due(&self) -> bool {
        self.probe_deadline.is_none() && self.session_attached()
    }

    fn session_attached(&self) -> bool {
        lock(self.shared).status() == Status::Attached
    }

    fn note_inbound(&mut self) {
        self.quiet_probe_at = Instant::now() + QUIET_PROBE;
    }

    async fn arm_quiet_probe(&mut self) -> Result<(), ConnectionEnd> {
        self.quiet_probe_at = Instant::now() + QUIET_PROBE;
        self.start_probe().await
    }

    fn expiry_wait(&self) -> Duration {
        expiry_wait(self.shared)
    }

    async fn flush_outbound(&mut self) -> Result<(), ConnectionEnd> {
        let frames = lock(self.shared).take_outbound();
        self.write_all(frames).await
    }

    async fn start_probe(&mut self) -> Result<(), ConnectionEnd> {
        self.io
            .probe()
            .await
            .map_err(|error| self.dropped(&error))?;
        if self.probe_deadline.is_none() {
            self.probe_sent = Instant::now();
            self.probe_deadline = Some(Box::pin(tokio::time::sleep(self.options.probe_timeout)));
        }
        Ok(())
    }

    /// The path changed: migrate a QUIC connection onto a fresh socket,
    /// then probe, so a path the peer cannot validate drops into the
    /// ladder instead of hanging on a silent socket. A failed rebind is
    /// a drop too: the redial binds afresh, which is the fallback.
    async fn rebind(&mut self) -> Result<(), ConnectionEnd> {
        let migrated = self
            .io
            .rebind(self.name)
            .map_err(|error| ConnectionEnd::Dropped(Some(error)))?;
        if migrated {
            tracing::info!(host = self.name, "migrated to a fresh socket");
        }
        self.start_probe().await
    }

    async fn expire_inputs(&mut self) -> Result<(), ConnectionEnd> {
        let (expired, frames) = {
            let mut control = lock(self.shared);
            control.observe_time(std::time::Instant::now());
            let expired = control.expire_operations();
            (expired, control.take_outbound())
        };
        self.write_all(frames).await?;
        if expired {
            (self.wake)();
        }
        Ok(())
    }

    async fn accept_inbound(
        &mut self,
        inbound: Result<Option<Vec<Bytes>>, LinkError>,
    ) -> Result<(), ConnectionEnd> {
        self.note_inbound();
        let mut frames = inbound
            .map_err(|error| self.dropped(&error))?
            .ok_or_else(|| {
                ConnectionEnd::Dropped(Some(format!("{} closed the connection", self.name)))
            })?;
        self.settle_probe(&frames);
        frames.retain(|frame| !frame.is_empty());
        if frames.is_empty() {
            return Ok(());
        }
        // The lock is released across engine round trips: a reconnect
        // replays a snapshot per terminal, and holding it through that
        // apply stalled every reader, a consumer's UI thread included.
        let fed = frames::feed_shared_unlocked(self.shared, frames);
        let outbound = lock(self.shared).take_outbound();
        self.write_all(outbound).await?;
        // Edge-triggered: a frame flood costs one callback, not one per
        // frame, and the callback runs with no lock held.
        (self.wake)();
        // A retired or mismatched generation is visible to the
        // embedder as InvalidState; it must not tear the socket down.
        fed.or_else(|error| match error {
            ControlError::InvalidState(_) => Ok(()),
            error => Err(error),
        })
        .map_err(control_error)
    }

    async fn write_all(&mut self, frames: Vec<Vec<u8>>) -> Result<(), ConnectionEnd> {
        self.io
            .write_frames(&frames)
            .await
            .map_err(|error| self.dropped(&error))
    }

    /// A link failure ends this connection; the ladder decides what next,
    /// except for a refused token, which no redial can satisfy.
    fn dropped(&self, error: &LinkError) -> ConnectionEnd {
        link_end(self.name, error)
    }
}

async fn wait_for_probe(deadline: &mut Option<Pin<Box<tokio::time::Sleep>>>) {
    if let Some(deadline) = deadline.as_mut() {
        deadline.await;
    }
}

/// How a link failure ends the connection: a QUIC close refusing the
/// bearer token, or ssh refusing the sign-in or the host key, is final, so
/// a key that needs a touch is not asked again until someone retries;
/// everything else walks the ladder.
fn link_end(name: &str, error: &LinkError) -> ConnectionEnd {
    let message = error.describe(name);
    match error {
        LinkError::Closed(DialError::AuthRefused(_)) => ConnectionEnd::Refused(message),
        LinkError::Read(_) if super::ssh::needs_person(&message) => ConnectionEnd::Refused(message),
        _ => ConnectionEnd::Dropped(Some(message)),
    }
}

fn control_error(error: ControlError) -> ConnectionEnd {
    match error {
        ControlError::Protocol(message) | ControlError::InvalidState(message) => {
            ConnectionEnd::Dropped(Some(message))
        }
        ControlError::Refused(message) => ConnectionEnd::Refused(message),
        ControlError::Resync => ConnectionEnd::Resync,
        ControlError::Closed => ConnectionEnd::Closed,
    }
}

#[cfg(test)]
mod tests;

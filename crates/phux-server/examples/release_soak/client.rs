//! One soak client: attach, verify every frame, walk the whole history,
//! reconnect on a schedule (each time after cutting a throwaway attach at a
//! bootstrap milestone), and, for the stalled role, stop reading with a
//! history request outstanding and then prove it recovers.

use std::rc::Rc;
use std::time::Duration;

use phux_protocol::BootstrapId;
use phux_protocol::wire::frame::{DetachReason, FrameKind};
use tokio::time::{Instant, sleep_until};

use crate::Limits;
use crate::cut::{MILESTONES, attach_frame, cut_at};
use crate::fleet::{Fleet, State};
use crate::link::{Link, Transport, brief};
use crate::stream::Generation;

mod history;
use history::Walk;

#[derive(Debug, Clone)]
pub(crate) struct Plan {
    pub(crate) index: usize,
    pub(crate) transport: Transport,
    pub(crate) stalled: bool,
    pub(crate) reconnect_every: Duration,
    pub(crate) stall: Duration,
    pub(crate) limits: Limits,
}

impl Plan {
    fn resync(&self) -> Duration {
        ms(self.limits.resync_ms)
    }
}

fn ms(n: u128) -> Duration {
    Duration::from_millis(u64::try_from(n).unwrap_or(u64::MAX))
}

pub(crate) async fn run(plan: Plan, fleet: Rc<Fleet>) {
    if let Err(message) = drive(&plan, &fleet).await {
        fleet.fail(format!(
            "client {} ({}): {message}",
            plan.index,
            plan.transport.label()
        ));
    }
}

async fn drive(plan: &Plan, fleet: &Rc<Fleet>) -> Result<(), String> {
    let mut high = 0;
    for cycle in 0_usize.. {
        if cycle > 0 {
            let milestone = (cycle + plan.index) % MILESTONES.len();
            cut_at(&plan.transport, plan.index, milestone, plan.resync()).await?;
            fleet.milestone_cut(plan.index, milestone);
        }
        let mut conn = Conn::open(plan, fleet, high).await?;
        if plan.stalled {
            conn.stall_and_recover().await?;
            conn.pump_until(Instant::now() + plan.stall).await?;
        } else {
            // Spread reconnects so the fleet never cycles in lockstep.
            let n = u32::try_from(plan.index).unwrap_or(0);
            conn.pump_until(Instant::now() + plan.reconnect_every * (16 + n) / 16)
                .await?;
        }
        if cycle % 2 == 0 {
            conn.detach().await?;
        }
        high = conn.high;
    }
    Ok(())
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "independent per-connection flags"
)]
struct Conn<'a> {
    plan: &'a Plan,
    fleet: &'a Fleet,
    link: Link,
    terminal: Option<phux_protocol::ResourceId>,
    generation: Option<Generation>,
    retired: Vec<BootstrapId>,
    walk: Walk,
    walked: bool,
    /// The stalled role starts its first walk only as the stall begins, so
    /// a request is certainly outstanding while it stops reading.
    defer_walk: bool,
    /// Live output must reach this token by this time: set on connect, on a
    /// tombstone, and when a stall ends.
    catch_up: Option<(u64, Instant, Instant)>,
    resync_since: Instant,
    high: u64,
    detaching: bool,
    detached: bool,
}

impl<'a> Conn<'a> {
    async fn open(plan: &'a Plan, fleet: &'a Fleet, high: u64) -> Result<Self, String> {
        fleet.update(plan.index, |s| s.state = State::Connecting);
        let mut link = Link::connect(&plan.transport).await?;
        link.hello(&format!("phux-soak-{}", plan.index)).await?;
        link.send(&attach_frame()).await?;
        let now = Instant::now();
        let mut conn = Self {
            plan,
            fleet,
            link,
            terminal: None,
            generation: None,
            retired: Vec::new(),
            walk: Walk::default(),
            walked: false,
            defer_walk: plan.stalled,
            catch_up: Some((fleet.front(), now + plan.resync(), now)),
            resync_since: now,
            high,
            detaching: false,
            detached: false,
        };
        fleet.update(plan.index, |s| {
            s.state = State::Bootstrapping;
            s.caught_up = false;
            s.connects += 1;
        });
        conn.pump_until_caught_up().await?;
        Ok(conn)
    }

    async fn pump_until_caught_up(&mut self) -> Result<(), String> {
        while self.catch_up.is_some() {
            self.step(Instant::now() + Duration::from_secs(1)).await?;
        }
        Ok(())
    }

    async fn pump_until(&mut self, until: Instant) -> Result<(), String> {
        while Instant::now() < until {
            self.step(until).await?;
        }
        Ok(())
    }

    /// Send the deferred first history request, read nothing for `stall`,
    /// then resume: live output must converge and the outstanding history
    /// request must resolve (pages to FINISH, or a tombstone).
    async fn stall_and_recover(&mut self) -> Result<(), String> {
        let i = self.plan.index;
        self.defer_walk = false;
        if let Some(cursor) = self.walk.deferred.take() {
            self.walk.next_page = 1;
            self.request(cursor).await?;
        }
        self.fleet.update(i, |s| s.state = State::Stalled);
        tokio::time::sleep(self.plan.stall).await;
        let now = Instant::now();
        if let Some((cursor, _)) = self.walk.pending.take() {
            // Page latency counts from the resume, not from the stall.
            self.walk.pending = Some((cursor, now));
        }
        self.catch_up = Some((self.fleet.front(), now + self.plan.resync(), now));
        self.fleet.update(i, |s| {
            s.state = State::Live;
            s.caught_up = false;
        });
        self.pump_until_caught_up().await?;
        // The page deadline in `check_deadlines` bounds this.
        while self.walk.pending.is_some() {
            self.step(Instant::now() + Duration::from_secs(1)).await?;
        }
        self.fleet.update(i, |s| s.stall_cycles += 1);
        Ok(())
    }

    /// Graceful `DETACH`, acknowledged with `DETACHED { REQUESTED }`.
    async fn detach(&mut self) -> Result<(), String> {
        self.fleet
            .update(self.plan.index, |s| s.state = State::Detaching);
        self.detaching = true;
        self.link.send(&FrameKind::Detach).await?;
        let deadline = Instant::now() + self.plan.resync();
        while !self.detached {
            if Instant::now() >= deadline {
                return Err("DETACH was never acknowledged".to_owned());
            }
            self.step(deadline).await?;
        }
        self.fleet
            .update(self.plan.index, |s| s.graceful_detaches += 1);
        Ok(())
    }

    /// One frame or one 250 ms tick, then the deadline checks.
    async fn step(&mut self, until: Instant) -> Result<(), String> {
        let wake = until.min(Instant::now() + Duration::from_millis(250));
        let frame = tokio::select! {
            frame = self.link.recv() => Some(frame?),
            () = sleep_until(wake) => None,
        };
        match frame {
            Some(Some((type_byte, frame))) => self.on_frame(type_byte, frame).await?,
            Some(None) if self.detached => {}
            Some(None) => return Err("server closed the connection".to_owned()),
            None => {}
        }
        self.check_deadlines()
    }

    fn check_deadlines(&self) -> Result<(), String> {
        let now = Instant::now();
        if let Some((target, deadline, since)) = self.catch_up
            && now > deadline
        {
            return Err(format!(
                "stuck resync: no live output at or past SQ{target} {:?} after {} (generation ready: {})",
                now - since,
                if self.generation.is_some() {
                    "BEGIN"
                } else {
                    "connect"
                },
                self.generation.as_ref().is_some_and(|g| g.ready),
            ));
        }
        if let Some((_, at)) = &self.walk.pending
            && now - *at > ms(self.plan.limits.history_page_ms)
        {
            return Err(format!(
                "history page {} unanswered after {:?}",
                self.walk.next_page,
                now - *at
            ));
        }
        Ok(())
    }

    fn current(
        &mut self,
        stream_id: phux_protocol::StreamId,
        id: BootstrapId,
    ) -> Result<&mut Generation, String> {
        self.generation
            .as_mut()
            .filter(|g| g.is(stream_id, id))
            .ok_or_else(|| format!("frame for unknown generation {id:?}"))
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one flat match over the stream frames"
    )]
    async fn on_frame(&mut self, type_byte: u8, frame: FrameKind) -> Result<(), String> {
        let i = self.plan.index;
        match frame {
            FrameKind::Attached { snapshot, .. } => {
                self.terminal = snapshot.resources.first().map(|pane| pane.id.clone());
            }
            FrameKind::BootstrapBegin {
                terminal_id,
                stream_id,
                bootstrap_id,
                base_seq,
                ..
            } => {
                if let Some(old) = self.generation.take() {
                    return Err(format!(
                        "replacement BEGIN without a tombstone for {:?}",
                        old.bootstrap_id
                    ));
                }
                if self.terminal.as_ref() != Some(&terminal_id) {
                    return Err("BEGIN names a terminal ATTACHED did not".to_owned());
                }
                self.walk = Walk::default();
                self.generation = Some(Generation::begin(
                    terminal_id,
                    stream_id,
                    bootstrap_id,
                    base_seq,
                    self.high,
                )?);
                self.fleet.update(i, |s| s.generations += 1);
            }
            FrameKind::BootstrapChunk {
                stream_id,
                bootstrap_id,
                chunk_seq,
                ..
            } => self.current(stream_id, bootstrap_id)?.chunk(chunk_seq)?,
            FrameKind::BootstrapReady {
                stream_id,
                bootstrap_id,
                history_cursor,
                ..
            } => {
                let latency = self.resync_since.elapsed();
                self.current(stream_id, bootstrap_id)?.ready = true;
                if latency > self.plan.resync() {
                    return Err(format!("stuck resync: READY took {latency:?}"));
                }
                self.fleet.update(i, |s| {
                    s.max_ready_ms = s.max_ready_ms.max(latency.as_millis());
                });
                let cursor = history_cursor.ok_or("warm pane READY without a history cursor")?;
                self.walk.issued.push(cursor.clone());
                if self.defer_walk {
                    self.walk.deferred = Some(cursor);
                } else if !self.walked {
                    self.walk.next_page = 1;
                    self.request(cursor).await?;
                }
            }
            FrameKind::ResourceOutput {
                stream_id,
                bootstrap_id,
                seq,
                bytes,
                ..
            } => self.on_output(stream_id, bootstrap_id, seq, &bytes)?,
            FrameKind::HistoryPage {
                stream_id,
                bootstrap_id,
                page_seq,
                cursor,
                next_cursor,
                payload,
                rows,
                ..
            } => {
                if self.retired.contains(&bootstrap_id) {
                    return Ok(());
                }
                self.current(stream_id, bootstrap_id)?;
                self.on_page(page_seq, &cursor, next_cursor, payload.is_empty(), rows)
                    .await?;
            }
            FrameKind::HistoryTombstone {
                stream_id,
                bootstrap_id,
                cursor,
                reason,
                ..
            } => self.on_history_tombstone(stream_id, bootstrap_id, &cursor, reason)?,
            FrameKind::HistoryRejected {
                cursor,
                required_bytes,
                required_rows,
                ..
            } => {
                if self
                    .walk
                    .pending
                    .as_ref()
                    .is_some_and(|(c, _)| *c == cursor)
                {
                    // Retryable by contract; the page deadline still runs
                    // from the original request.
                    self.walk.rejects += 1;
                    self.fleet.update(i, |s| s.history_rejects += 1);
                    if self.walk.rejects > 50 {
                        return Err("history request rejected 50 times".to_owned());
                    }
                    let at = self.walk.pending.take().map(|(_, at)| at);
                    self.send_request(cursor.clone(), required_bytes, required_rows)
                        .await?;
                    self.walk.pending = at.map(|at| (cursor, at));
                }
            }
            FrameKind::BootstrapTombstone {
                stream_id,
                bootstrap_id,
                ..
            } => {
                let old = self.current(stream_id, bootstrap_id)?;
                self.high = old.high();
                self.retired.push(bootstrap_id);
                self.generation = None;
                self.walk.pending = None;
                let now = Instant::now();
                self.resync_since = now;
                self.catch_up = Some((self.fleet.front(), now + self.plan.resync(), now));
                self.fleet.update(i, |s| {
                    s.tombstones += 1;
                    s.caught_up = false;
                    if s.state == State::Live {
                        s.state = State::Bootstrapping;
                    }
                });
            }
            FrameKind::AttachReady { .. } | FrameKind::Pong { .. } => {}
            FrameKind::Ping { nonce } => self.link.send(&FrameKind::Pong { nonce }).await?,
            FrameKind::Detached {
                reason: Some(DetachReason::Requested),
                ..
            } if self.detaching => self.detached = true,
            frame @ (FrameKind::Error { .. } | FrameKind::Detached { .. }) => {
                return Err(format!("server ended the attach: {}", brief(&frame)));
            }
            _ => self.fleet.update(i, |s| s.note_other(type_byte)),
        }
        Ok(())
    }

    fn on_output(
        &mut self,
        stream_id: phux_protocol::StreamId,
        bootstrap_id: BootstrapId,
        seq: u64,
        bytes: &[u8],
    ) -> Result<(), String> {
        let token = self.current(stream_id, bootstrap_id)?.output(seq, bytes)?;
        let i = self.plan.index;
        self.fleet.update(i, |s| {
            s.output_frames += 1;
            s.output_bytes += bytes.len() as u64;
        });
        let Some(token) = token else {
            return Ok(());
        };
        if token > self.high {
            self.high = token;
            self.fleet.saw(i, token);
        }
        if let Some((target, _, since)) = self.catch_up
            && token >= target
        {
            self.catch_up = None;
            let waited = since.elapsed().as_millis();
            self.fleet.update(i, |s| {
                s.caught_up = true;
                if s.state == State::Bootstrapping {
                    s.state = State::Live;
                }
                s.max_catch_up_ms = s.max_catch_up_ms.max(waited);
            });
        }
        Ok(())
    }
}

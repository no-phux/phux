//! Carrying Terminals across a graceful upgrade (ADR-0032): each live pane's
//! PTY and replay snapshot at the cut, an engine that re-adopts them in the
//! resumed image. The tree around the panes is the host's.

use std::collections::HashMap;
use std::os::fd::{AsRawFd, RawFd};
use std::path::PathBuf;
use std::time::Duration;

use futures_util::FutureExt as _;
use futures_util::future::LocalBoxFuture;
use futures_util::stream::{FuturesUnordered, StreamExt as _};
use phux_agent_session::asked::{AskedSource, AskedState};
use phux_core::ids::ResourceId;
use phux_protocol::ids::ResourceId as WireResourceId;
use phux_terminal_api::actor::TerminalResource as _;
use phux_terminal_api::handoff::{ProcessHandoff, UpgradeHandleRequest};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

#[cfg(test)]
use phux_terminal::{TerminalActor, TerminalActorBundle};

use super::{KindResume, UpgradeCut};

#[path = "terminal_agent_record.rs"]
mod agent_record;
use crate::resource::ResourceHandle;
use crate::runtime::connections::pane_events::PaneEvents;
use crate::runtime::upgrade::UpgradeError;
use crate::state::upgrade_blob::{KindRebuild, RebuildError, ResumeCx};
use crate::state::{ServerState, SharedState};
use crate::upgrade::blob::{PaneBlob, RetainedExitBlob, StateBlob};

/// The PTY handoff of every pane one upgrade carries. Dropping it closes
/// the duplicated masters; the running engines keep their own.
#[derive(Debug, Default)]
pub(crate) struct TerminalCut {
    handoffs: HashMap<ResourceId, ProcessHandoff>,
}

impl TerminalCut {
    /// A cut that already holds `handoffs`.
    #[cfg(test)]
    pub(crate) fn holding(handoffs: HashMap<ResourceId, ProcessHandoff>) -> Box<dyn UpgradeCut> {
        Box::new(Self { handoffs })
    }
}

impl UpgradeCut for TerminalCut {
    fn cut<'a>(
        &'a mut self,
        state: &SharedState,
        deadline: Duration,
    ) -> LocalBoxFuture<'a, Result<(), UpgradeError>> {
        let panes = state.with(pane_senders);
        async move {
            self.handoffs = collect_pane_handoffs(panes, deadline).await?;
            Ok(())
        }
        .boxed_local()
    }

    fn carry(&self, state: &ServerState, blob: &mut StateBlob) -> Result<(), UpgradeError> {
        carry_handoffs(state, blob, &self.handoffs);
        Ok(())
    }

    /// The masters this cut duplicated that `blob` names: a retained pane's
    /// or a closed one's stays behind.
    fn inherited_fds(&self, blob: &StateBlob) -> Vec<RawFd> {
        self.handoffs
            .values()
            .filter_map(|handoff| handoff.master_fd.as_ref().map(AsRawFd::as_raw_fd))
            .filter(|fd| blob.panes.iter().any(|pane| pane.master_fd == Some(*fd)))
            .collect()
    }

    fn lift(&mut self) -> LocalBoxFuture<'_, ()> {
        // The engines never stopped; there is nothing to reopen.
        Box::pin(std::future::ready(()))
    }
}

/// The upgrade mailbox of every pane a re-exec carries
/// ([`ServerState::upgrade_handles`]).
pub(crate) fn pane_senders(
    s: &ServerState,
) -> Vec<(ResourceId, mpsc::Sender<UpgradeHandleRequest>)> {
    s.upgrade_handles()
        .into_iter()
        .filter_map(|(pane, handle)| Some((pane, handle.terminal().ok()?.upgrade.clone())))
        .collect()
}

mod painted_blanks;
use painted_blanks::drop_painted_blanks;

/// Ask one pane's actor for its handoff. Only live tree Terminals are asked,
/// so a closed upgrade mailbox means a pane whose engine already exited and
/// whose exit watcher has not reaped it yet: [`UpgradeError::PaneExiting`],
/// which a retry clears. Carrying it would resurrect a killed pane as a
/// blank one that never exits. Any failure after the request was accepted
/// (a dropped reply, a half PTY pair, the deadline) means a live actor could
/// not hand off.
pub(crate) async fn request_pane_handoff(
    pane: ResourceId,
    upgrade: &mpsc::Sender<UpgradeHandleRequest>,
) -> Result<ProcessHandoff, UpgradeError> {
    let (reply, rx) = oneshot::channel();
    if upgrade.send(UpgradeHandleRequest { reply }).await.is_err() {
        tracing::warn!(
            ?pane,
            "upgrade: pane engine already exited and is awaiting its reap; aborting for retry"
        );
        return Err(UpgradeError::PaneExiting { pane });
    }
    rx.await.map_err(|_| UpgradeError::PaneHandoff {
        pane,
        reason: "actor dropped its reply",
    })
}

/// Every pane's handoff within one aggregate `deadline`. A pane that cannot
/// hand off fails the upgrade: its PTY would be stranded.
pub(crate) async fn collect_pane_handoffs(
    handles: Vec<(ResourceId, mpsc::Sender<UpgradeHandleRequest>)>,
    deadline: Duration,
) -> Result<HashMap<ResourceId, ProcessHandoff>, UpgradeError> {
    tokio::time::timeout(deadline, async move {
        let pane_count = handles.len();
        let mut pending = handles
            .into_iter()
            .map(|(pane, sender)| async move {
                request_pane_handoff(pane, &sender)
                    .await
                    .map(|handoff| (pane, handoff))
            })
            .collect::<FuturesUnordered<_>>();
        let mut handoffs = HashMap::with_capacity(pane_count);
        while let Some(result) = pending.next().await {
            let (pane, handoff) = result?;
            let pair_is_valid = matches!(
                (&handoff.master_fd, handoff.child_pid),
                (Some(_), Some(1..)) | (None, None)
            );
            if !pair_is_valid {
                return Err(UpgradeError::InvalidPaneHandoff { pane });
            }
            handoffs.insert(pane, handoff);
        }
        Ok(handoffs)
    })
    .await
    .map_err(|_| UpgradeError::HandoffDeadline)?
}

/// Fill each live pane in `blob` with its engine's handoff: live size,
/// PTY, replay, and the program's title; and with its open question. A
/// retained pane's PTY does not cross (ADR-0124 §6), and a pane without a
/// handoff keeps the registry's values.
pub(crate) fn carry_handoffs(
    s: &ServerState,
    blob: &mut StateBlob,
    handoffs: &HashMap<ResourceId, ProcessHandoff>,
) {
    for pane in blob.panes.iter_mut().filter(|p| p.retained_exit.is_none()) {
        let core = s
            .idspace
            .resource_from_wire(&WireResourceId::local(pane.wire_id));
        pane.asked = core.and_then(|id| s.asked_observation(id)).cloned();
        pane.agent_record = agent_record::carry(s, pane.wire_id);
        if let Some(handoff) = core.and_then(|id| handoffs.get(&id)) {
            apply_handoff(pane, handoff);
        }
    }
}

fn apply_handoff(pane: &mut PaneBlob, h: &ProcessHandoff) {
    (pane.cols, pane.rows) = (h.cols, h.rows);
    pane.cell_px = h.cell_px;
    if let Some(cwd) = h.cwd.as_deref() {
        pane.cwd = PathBuf::from(cwd);
    }
    pane.osc_title.clone_from(&h.osc_title);
    pane.child_pid = h.child_pid;
    pane.master_fd = h.master_fd.as_ref().map(AsRawFd::as_raw_fd);
    pane.vt_replay_bytes.clone_from(&h.vt_replay_bytes);
    pane.scrollback_bytes.clone_from(&h.scrollback_bytes);
    pane.blanks_erased = true;
    pane.program_resume_token
        .clone_from(&h.program_resume_token);
}

/// One pane rebuilt around its inherited state, ready to register.
pub(crate) struct RebuiltPane<W> {
    pub(crate) handle: ResourceHandle,
    pub(crate) token: CancellationToken,
    /// The engine, not yet running.
    pub(crate) engine: std::pin::Pin<Box<dyn std::future::Future<Output = ()>>>,
    /// Fires when the engine's child exits.
    pub(crate) exit_notify: Option<oneshot::Receiver<phux_core::ExitOutcome>>,
    /// What the caller's wiring returned.
    pub(crate) wired: W,
}

/// What a rebuilt pane needs once the tree is committed.
pub(crate) trait PaneStart {
    /// Start the pane's runtime wiring, handing back its events.
    fn start(self, state: &SharedState, wire: &WireResourceId) -> Option<PaneEvents>;
}

impl PaneStart for crate::runtime::commands::terminal::PaneWiring {
    fn start(self, state: &SharedState, wire: &WireResourceId) -> Option<PaneEvents> {
        Some(Self::start(self, state, wire))
    }
}

impl PaneStart for () {
    fn start(self, _state: &SharedState, _wire: &WireResourceId) -> Option<PaneEvents> {
        None
    }
}

/// Rebuilds every carried pane through `build`, keeping what it wired.
pub(crate) struct TerminalResume<B, W> {
    build: B,
    /// Each rebuilt pane and its wiring, until [`KindResume::start`].
    pub(crate) wired: Vec<(ResourceId, W)>,
}

impl<B, W> TerminalResume<B, W>
where
    B: FnMut(
        ResourceId,
        &PaneBlob,
        phux_config::ScrollbackLimits,
    ) -> Result<RebuiltPane<W>, RebuildError>,
{
    pub(crate) const fn new(build: B) -> Self {
        Self {
            build,
            wired: Vec::new(),
        }
    }
}

/// The resume a server runs: each pane wired as a fresh spawn is.
pub(crate) fn resume(state: &SharedState) -> Box<dyn KindResume> {
    Box::new(TerminalResume::new(wired(state.clone())))
}

impl<B, W> KindRebuild for TerminalResume<B, W>
where
    B: FnMut(
        ResourceId,
        &PaneBlob,
        phux_config::ScrollbackLimits,
    ) -> Result<RebuiltPane<W>, RebuildError>,
{
    /// Bind every carried pane's wire id to its record's new handle and
    /// spawn the engine that re-adopts its PTY. A pane is the tree's own, so
    /// one that cannot be rebuilt fails the resume.
    fn rebuild(&mut self, cx: &mut ResumeCx<'_>) -> Result<(), RebuildError> {
        let scrollback = cx.state.config().scrollback;
        let blob = cx.blob;
        for p in &blob.panes {
            let core = cx.record(p.wire_id).ok_or(RebuildError::DanglingRef {
                kind: "pane record",
                id: p.wire_id,
            })?;
            if let Some(desc) = cx.state.registry_mut().terminal_mut(core) {
                desc.dims = (p.cols, p.rows);
                desc.cwd.clone_from(&p.cwd);
                desc.title.clone_from(&p.title);
                // The engine is seeded with this title without emitting a
                // change, so the registry takes it from the blob directly.
                desc.program_title.clone_from(&p.osc_title);
            }
            let RebuiltPane {
                handle,
                token,
                engine,
                exit_notify,
                wired,
            } = (self.build)(core, p, scrollback)?;
            self.wired.push((core, wired));
            cx.spawn(core, p.wire_id, handle, token, engine, exit_notify)?;
            // ADR-0124: what the old image knew about this pane's retention.
            if let Some(secs) = p.retain_secs {
                cx.state.retained_mut().note_request(core, secs);
            }
            if let Some(exit) = p.retained_exit {
                cx.state.retained_mut().restore_exit(core, exit_facet(exit));
            }
        }
        Ok(())
    }

    /// Pane metadata does not cross an upgrade; the notify mode and parent
    /// live on the record, and the open question and agent record on the
    /// pane, so put them back before any client attaches.
    fn restore(&mut self, state: &mut ServerState, blob: &StateBlob) {
        for p in &blob.panes {
            let wire = WireResourceId::local(p.wire_id);
            crate::runtime::apps::terminal::resume::reinstall_launch_metadata(state, &wire);
            if let Some(record) = &p.agent_record {
                agent_record::restore(state, &wire, record);
            }
            if let Some(held) = p.asked.as_ref().filter(|held| still_held(blob, p, held)) {
                restore_ask(state, &wire, held);
            }
        }
    }
}

/// Whether what asked still exists to take the question back: a streamed
/// question belongs to a session that has to have crossed too.
fn still_held(blob: &StateBlob, pane: &PaneBlob, held: &AskedState) -> bool {
    held.source != AskedSource::Stream
        || (blob.agent_sessions.iter())
            .any(|session| session.parent_wire_id == pane.wire_id && !session.ended)
}

/// Hold the carried question again, with its asked flag. Emits no event: it
/// was announced when it was asked.
fn restore_ask(state: &mut ServerState, wire: &WireResourceId, held: &AskedState) {
    if let Some(core) = state.idspace.resource_from_wire(wire) {
        state.report_agent_asked(core, held.source, held.payload.clone());
        crate::hub::metadata_mirror::publish_asked_flag(state, wire, true);
    }
}

impl<B, W> KindResume for TerminalResume<B, W>
where
    B: FnMut(
        ResourceId,
        &PaneBlob,
        phux_config::ScrollbackLimits,
    ) -> Result<RebuiltPane<W>, RebuildError>,
    W: PaneStart,
{
    fn start(&mut self, state: &SharedState) -> Vec<(ResourceId, PaneEvents)> {
        std::mem::take(&mut self.wired)
            .into_iter()
            .filter_map(|(pane, wiring)| {
                let wire = state.with_mut(|s| s.idspace.intern_resource(pane));
                Some((pane, wiring.start(state, &wire)?))
            })
            .collect()
    }
}

/// The exit facet a resumed image restores from the blob.
const fn exit_facet(blob: RetainedExitBlob) -> phux_protocol::wire::info::ExitFacet {
    phux_protocol::wire::info::ExitFacet::new(blob.exited_at_ms, blob.retained_until_ms)
        .with_exit_status(blob.exit_status)
        .with_signal(blob.signal)
}

/// Concatenate a pane's scrollback then viewport replay — the order a client
/// applies them, so seeding a fresh `Terminal` reproduces the same grid —
/// then the program's OSC title as an `OSC 2`, so the rebuilt engine reports
/// the title the program set rather than none.
fn pane_seed(p: &PaneBlob) -> Vec<u8> {
    let mut seed = Vec::with_capacity(p.scrollback_bytes.len() + p.vt_replay_bytes.len());
    seed.extend_from_slice(&p.scrollback_bytes);
    seed.extend_from_slice(&p.vt_replay_bytes);
    if !p.blanks_erased {
        seed = drop_painted_blanks(&seed);
    }
    if let Some(title) = p.osc_title.as_deref() {
        seed.extend_from_slice(&osc_title_sequence(title));
    }
    seed
}

/// `OSC 2 ; title ST`, with control characters dropped so a title can
/// neither terminate the sequence early nor smuggle another one in.
fn osc_title_sequence(title: &str) -> Vec<u8> {
    let clean: String = title.chars().filter(|c| !c.is_control()).collect();
    let mut seq = Vec::with_capacity(clean.len() + 6);
    seq.extend_from_slice(b"\x1b]2;");
    seq.extend_from_slice(clean.as_bytes());
    seq.extend_from_slice(b"\x1b\\");
    seq
}

/// Build a pane actor around its inherited PTY, or a PTY-less actor that
/// replays its snapshot. Only one of the two PTY ids is corruption.
#[cfg(test)]
fn pane_actor_bundle(
    p: &PaneBlob,
    scrollback: phux_config::ScrollbackLimits,
) -> Result<TerminalActorBundle, RebuildError> {
    let seed = pane_seed(p);
    let boxed = |error| RebuildError::Actor(Box::new(error));
    Ok(match (p.master_fd, p.child_pid) {
        (Some(master_fd), Some(child_pid)) => TerminalActor::new_with_adopted_pty(
            master_fd,
            child_pid,
            p.cols,
            p.rows,
            scrollback,
            CancellationToken::new(),
            &seed,
        )
        .map_err(boxed)?,
        (None, None) => TerminalActor::new_with_seed(p.cols, p.rows, &seed).map_err(boxed)?,
        _ => {
            return Err(RebuildError::InvalidPtyPair { wire_id: p.wire_id });
        }
    })
}

/// Rebuild one pane, letting `wire` install its sinks before the actor runs.
#[cfg(test)]
pub(crate) fn rebuild_pane<W>(
    core: ResourceId,
    p: &PaneBlob,
    scrollback: phux_config::ScrollbackLimits,
    wire: impl FnOnce(ResourceId, &mut TerminalActor) -> W,
) -> Result<RebuiltPane<W>, RebuildError> {
    let TerminalActorBundle {
        mut actor,
        handle,
        token,
        exit_notify,
        ..
    } = pane_actor_bundle(p, scrollback)?;
    let wired = wire(core, &mut actor);
    Ok(RebuiltPane {
        handle,
        token,
        engine: Box::pin(actor.run()),
        exit_notify,
        wired,
    })
}

/// A resumed pane is wired exactly as a fresh spawn is (event sink, agent
/// detector), so it keeps its events and agent-state feed. The engine
/// factory is read here, before the rebuild takes the state lock.
fn wired(
    state: SharedState,
) -> impl FnMut(
    ResourceId,
    &PaneBlob,
    phux_config::ScrollbackLimits,
) -> Result<RebuiltPane<crate::runtime::commands::terminal::PaneWiring>, RebuildError>
+ 'static {
    let engine = state.terminal_engine();
    let keeper = crate::runtime::apps::terminal::scrollback::keeper(&state);
    move |core, p, scrollback| {
        let source = match (p.master_fd, p.child_pid) {
            (Some(master_fd), Some(child_pid)) => phux_terminal_api::EngineSource::Adopt {
                master_fd,
                child_pid,
                seed: pane_seed(p),
            },
            (None, None) => phux_terminal_api::EngineSource::Replay(pane_seed(p)),
            _ => return Err(RebuildError::InvalidPtyPair { wire_id: p.wire_id }),
        };
        let mut reports =
            crate::runtime::commands::terminal::spawn::engine_reports(&state, core, keeper.clone());
        reports.program_resume_token = p
            .program_resume_token
            .as_ref()
            .map(|token| token.as_str().to_owned());
        let engine = engine.as_ref().ok_or_else(|| {
            RebuildError::Actor(Box::new(phux_terminal_api::TerminalActorError::Refused(
                "no Terminal engine supplied".into(),
            )))
        })?;
        let bundle = engine
            .build(phux_terminal_api::EngineBuild {
                cols: p.cols,
                rows: p.rows,
                source,
                scrollback,
                token: CancellationToken::new(),
                default_colors: None,
                reports,
            })
            .map_err(|error| RebuildError::Actor(Box::new(error)))?;
        Ok(RebuiltPane {
            handle: bundle.handle,
            token: bundle.token,
            engine: bundle.run,
            exit_notify: bundle.exit_notify,
            wired: crate::runtime::commands::terminal::PaneWiring::new(
                bundle.events,
                bundle.agent_state,
                bundle.program_status,
                bundle.resume,
                bundle.program_resume,
                bundle.program_note,
            ),
        })
    }
}

/// A rebuild with no wiring, for tests of the tree alone.
#[cfg(test)]
pub(crate) fn unwired(
    core: ResourceId,
    p: &PaneBlob,
    scrollback: phux_config::ScrollbackLimits,
) -> Result<RebuiltPane<()>, RebuildError> {
    rebuild_pane(core, p, scrollback, |_, _| ())
}

#[cfg(test)]
mod tests {
    /// A replayed title cannot break out of its `OSC 2`.
    #[test]
    fn the_replayed_title_drops_control_characters() {
        assert_eq!(
            super::osc_title_sequence("a\x07b\x1b]0;c"),
            b"\x1b]2;ab]0;c\x1b\\".to_vec()
        );
    }

    /// Only what an older image wrote is mended: a program's own spaces
    /// cannot be told apart there, but the newer image keeps them.
    #[test]
<<<<<<< HEAD
    fn only_an_older_replay_loses_the_spaces_at_the_end_of_a_row() {
        let mut stored = serde_json::json!({
            "wire_id": 1, "window_wire_id": 1, "cols": 6, "rows": 2, "cwd": "/", "term": "t",
            "vt_replay_bytes": b"ab    \x1b[2;1Hcd    \x1b[0m\x1b[2;3H",
        });
        let seed = |stored: &serde_json::Value| {
            let pane = serde_json::from_value(stored.clone()).expect("a pane");
            String::from_utf8(super::pane_seed(&pane)).expect("text")
        };
        assert_eq!(seed(&stored), "ab\x1b[2;1Hcd\x1b[0m\x1b[2;3H");
        stored["blanks_erased"] = true.into();
        assert_eq!(seed(&stored), "ab    \x1b[2;1Hcd    \x1b[0m\x1b[2;3H");
||||||| bc7a24c38
=======
    fn only_an_older_replay_loses_the_spaces_at_the_end_of_a_row()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut stored = serde_json::json!({
            "wire_id": 1, "window_wire_id": 1, "cols": 6, "rows": 2, "cwd": "/", "term": "t",
            "vt_replay_bytes": b"ab    \x1b[2;1Hcd    \x1b[0m\x1b[2;3H",
        });
        let seed = |stored: &serde_json::Value| {
            serde_json::from_value(stored.clone()).map(|pane| super::pane_seed(&pane))
        };
        assert_eq!(seed(&stored)?, b"ab\x1b[2;1Hcd\x1b[0m\x1b[2;3H");
        stored["blanks_erased"] = true.into();
        assert_eq!(seed(&stored)?, b"ab    \x1b[2;1Hcd    \x1b[0m\x1b[2;3H");
        Ok(())
>>>>>>> origin/BLOOD
    }
}

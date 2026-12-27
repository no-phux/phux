//! Per-pane frontend state and the client-local indices built over it,
//! shared by the driver and its siblings; it reads nothing back from them.

use std::borrow::Cow;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use libghostty_vt::Terminal as GhosttyTerminal;
use libghostty_vt::mode::Mode;
use phux_client_core::engine::ghostty::GhosttyAdapter;
#[cfg(test)]
use phux_client_core::session::EffectBuffer as KernelEffectBuffer;
use phux_client_core::session::SessionKernel;
#[cfg(test)]
use phux_protocol::caps::BootstrapLimits;
use phux_protocol::ids::{ClientId, ResourceId};
use phux_protocol::wire::frame::ResourceLifecycle;

use super::outcome::AttachError;
use super::render::{ReplicaWalk, TerminalRenderer};

/// Fallback per-cell pixel size for client mirrors: nonzero, or Kitty
/// placements without `c/r` skip their first render.
#[cfg(test)]
pub(super) const FALLBACK_CELL_PX: (u32, u32) = (8, 16);

/// An isolated, Kitty-ready terminal for renderer tests that need one
/// outside the session kernel.
#[cfg(test)]
pub(super) fn fixture_terminal(
    cols: u16,
    rows: u16,
) -> Result<GhosttyTerminal<'static>, AttachError> {
    let mut terminal = GhosttyTerminal::new(cols.max(1), rows.max(1))?;
    terminal.set_scrollback_max_lines(Some(10_000))?;
    phux_vt::kitty_replay::configure_terminal_for_kitty_graphics(&mut terminal)?;
    terminal.resize(
        cols.max(1),
        rows.max(1),
        FALLBACK_CELL_PX.0,
        FALLBACK_CELL_PX.1,
    )?;
    Ok(terminal)
}

/// Replay `bytes` into a fresh fixture terminal and project its cells.
#[cfg(test)]
pub(super) fn probe_frame(
    bytes: &[u8],
    (cols, rows): (u16, u16),
) -> phux_core::screen::RenderedFrame {
    let mut terminal = fixture_terminal(cols, rows).expect("probe terminal");
    terminal.vt_write(bytes);
    let mut frame = phux_core::screen::RenderedFrame::blank(cols, rows);
    TerminalRenderer::new()
        .expect("probe renderer")
        .render_at_cells(
            ReplicaWalk::for_test(&terminal),
            &mut frame,
            (0, 0),
            (cols, rows),
        )
        .expect("project probe cells");
    frame
}

pub(super) type AttachKernel = SessionKernel<GhosttyAdapter>;

pub(super) fn published_terminal<'a>(
    kernel: &'a AttachKernel,
    terminal_id: &ResourceId,
) -> Option<&'a GhosttyTerminal<'static>> {
    kernel.published_engine(terminal_id)?.terminal()
}

/// A pane's published replica `Terminal` with its generation token, for
/// every renderer walk. Read-only inspection may use [`published_terminal`].
pub(super) fn published_replica<'a>(
    kernel: &'a AttachKernel,
    terminal_id: &ResourceId,
) -> Option<ReplicaWalk<'a, 'static>> {
    let replica = kernel.published(terminal_id)?;
    let terminal = replica.engine().terminal()?;
    Some(ReplicaWalk {
        terminal,
        generation: replica.key().generation_token(),
    })
}

/// Client-local attention navigation: the first jump saves the origin pane,
/// cycling leaves it, return consumes it. Never serialized.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct AttentionNavigation {
    origin: Option<ResourceId>,
}

impl AttentionNavigation {
    /// Save an origin only when a navigation excursion is not already active.
    pub(super) fn save_origin_once(&mut self, origin: Option<&ResourceId>) {
        if self.origin.is_none() {
            self.origin = origin.cloned();
        }
    }

    /// Consume the saved origin. A stale origin must not remain armed forever.
    pub(super) const fn take_origin(&mut self) -> Option<ResourceId> {
        self.origin.take()
    }
}

/// One pane's render and frontend-local metadata. The terminal lives in the
/// session kernel.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent per-pane flags; a bitset would obscure every read site"
)]
pub(super) struct PaneSlot {
    /// Per-pane render scaffolding (warm iterators).
    pub renderer: TerminalRenderer<'static>,
    /// Server-authored canonical grid dimensions for layout metadata.
    pub geometry: (u16, u16),
    /// ADR-0033 lifecycle (`Frozen` renders the badge).
    pub lifecycle: ResourceLifecycle,
    /// How the retained pane's process ended. `Some` makes it
    /// read-only with an "exited N" mark until `RESOURCE_CLOSED`.
    pub exited: Option<ExitMark>,
    /// When this client saw the pane start: `None` for one already running
    /// when it attached, so its exit line gives no time.
    pub started: Option<Instant>,
    /// How long it ran, once it exited after a start this client saw.
    pub ran: Option<Duration>,
    /// ADR-0033 input-lease holder, or `None` when open.
    pub input_holder: Option<ClientId>,
    /// Whether a `TerminalControl` has been folded; the first is attach-time
    /// state and raises no notice.
    pub control_seen: bool,
    /// The viewport may be scrolled into scrollback; a key to the pane snaps
    /// it back (else new output lands below the visible rows).
    pub viewport_scrolled: bool,
    /// An agent is waiting on a human; cleared by input to the pane
    /// ([`clear_attention_on_input`]) unless its question is known.
    pub attention: bool,
    /// When `attention` was raised, so the agent list opens on the oldest.
    pub asked_at: Option<Instant>,
    /// The question the pane's `asked` event carried, shown and answered by
    /// `next-attention`; gone when the server clears the asked flag.
    pub ask: Option<phux_client_core::ask::AskMarker>,
    /// Start of the current DEC synchronized-output transaction (`?2026h`).
    pub sync_output_since: Option<tokio::time::Instant>,
    /// Whether mirror state changed during the transaction.
    pub sync_output_dirty: bool,
    /// The pane's cwd (snapshot-seeded, refined by `cwd_changed`), for the
    /// `cwd` widget.
    pub cwd: Option<String>,
    /// The last command's OSC-133 exit code, for the `exit` widget.
    pub last_exit: Option<i32>,
    /// The user-set title from the resource inventory.
    pub user_title: Option<String>,
    /// The cached OSC 0/2 title (empty ⇒ none): the only identity a plain
    /// agent CLI emits, diffed so a change refreshes the chrome.
    pub last_title: String,
    /// This pane's place among its slot's tabs, `(position, count)` from 1,
    /// refreshed at each paint; `None` outside a slot with tabs.
    pub slot_tab: Option<(usize, usize)>,
    /// The foreground program (`phux.pane-occupant/v1`), which names an
    /// auto-numbered window after what runs in it.
    pub foreground: Option<String>,
    /// The icon a program in the pane set (`phux.pane-occupant/v1`'s `icon`).
    pub program_icon: Option<String>,
    /// Work runs outside the foreground (the occupant's `background`).
    pub background: bool,
    /// The pane's own shell has the foreground and is not reading a line:
    /// whatever asked is gone, and a typed answer would run as a command.
    pub asker_gone: bool,
    /// The pane's own shell has the foreground, so no `phux pick` runs there.
    pub shell_in_front: bool,
    /// The attention ladder's "looked at" bit: set while focused, cleared when
    /// an unfocused pane's agent record changes, so "finished, unread" ranks
    /// above "working" until visited.
    pub seen: bool,
    /// The satellite link is down: the leaf stays grey and input is dropped
    /// until an inventory says the host answers again.
    pub satellite_down: bool,
    /// Progressive history for the published replica is unavailable: only the
    /// scrollback already held remains. The focused pane badges it.
    pub history_degraded: bool,
    /// `Some(title)` for the floating plugin overlay pane, which is
    /// in no layout window and paints in a box over the pane area.
    pub floating: Option<String>,
    /// Unjournaled `input_activity`: who last sent input, and when the badge
    /// started, so the rail can fade it.
    pub(super) input_origin: Option<InputOrigin>,
}

/// How long a fresh origin badge stays at full emphasis before it dims.
pub(super) const INPUT_ORIGIN_BRIGHT: Duration = Duration::from_millis(800);
/// How long the badge stays on the rail, including the dim tail.
pub(super) const INPUT_ORIGIN_LIFE: Duration = Duration::from_millis(1_600);

/// One transient origin badge.
pub(super) struct InputOrigin {
    /// The label from the event (`client_name`, or `client:<id>`).
    pub(super) label: String,
    /// When this badge started. A newer event replaces it and restarts the fade.
    pub(super) since: Instant,
}

impl std::fmt::Debug for PaneSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PaneSlot").finish_non_exhaustive()
    }
}

impl PaneSlot {
    /// Allocate fresh frontend metadata and renderer scaffolding.
    pub(super) fn new_with_size(cols: u16, rows: u16) -> Result<Self, AttachError> {
        Ok(Self {
            renderer: TerminalRenderer::new()?,
            geometry: (cols.max(1), rows.max(1)),
            lifecycle: ResourceLifecycle::Running,
            exited: None,
            started: Some(Instant::now()),
            ran: None,
            input_holder: None,
            control_seen: false,
            viewport_scrolled: false,
            attention: false,
            asked_at: None,
            ask: None,
            sync_output_since: None,
            sync_output_dirty: false,
            cwd: None,
            last_exit: None,
            user_title: None,
            last_title: String::new(),
            slot_tab: None,
            foreground: None,
            program_icon: None,
            background: false,
            asker_gone: false,
            shell_in_front: false,
            seen: false,
            satellite_down: false,
            history_degraded: false,
            floating: None,
            input_origin: None,
        })
    }

    /// `exited 3 · 4.2 s` once its process exited (ADR-0124): how it ended,
    /// timed when this client saw it start.
    pub(super) fn exit_line(&self) -> Option<String> {
        let ended = self.exited?.label();
        Some(match self.ran {
            Some(ran) => format!("{ended} · {:.1} s", ran.as_secs_f64()),
            None => ended,
        })
    }

    /// Where the host cursor shows for this pane: nowhere once its process
    /// exited, as nothing is left to type into.
    pub(super) fn cursor(&self) -> Option<(u16, u16)> {
        self.renderer
            .last_cursor()
            .filter(|_| self.exited.is_none())
    }

    /// The name shown in pane chrome and lists.
    pub(super) fn display_label(&self) -> Option<String> {
        phux_client_core::pane_label::pane_label(
            self.user_title.as_deref(),
            Some(self.last_title.as_str()),
            self.foreground.as_deref(),
            self.cwd.as_deref(),
        )
    }

    /// Start (or restart) the origin badge.
    pub(super) fn note_input_origin(&mut self, label: String, now: Instant) {
        self.input_origin = Some(InputOrigin { label, since: now });
    }

    /// Delay until the next fade boundary, if the badge is still showing.
    pub(super) fn input_origin_delay(&self, now: Instant) -> Option<Duration> {
        let since = self.input_origin.as_ref()?.since;
        let age = now.saturating_duration_since(since);
        if age < INPUT_ORIGIN_BRIGHT {
            Some(INPUT_ORIGIN_BRIGHT.saturating_sub(age))
        } else if age < INPUT_ORIGIN_LIFE {
            Some(INPUT_ORIGIN_LIFE.saturating_sub(age))
        } else {
            None
        }
    }

    /// A slot at a placeholder size; prefer [`Self::new_with_size`].
    pub(super) fn new() -> Result<Self, AttachError> {
        Self::new_with_size(80, 24)
    }

    /// Update the cached title after a terminal mutation.
    pub(super) fn title_changed(&mut self, terminal: &GhosttyTerminal<'_>) -> bool {
        let current = String::from_utf8_lossy(terminal.title().unwrap_or_default());
        if self.last_title == current {
            return false;
        }
        current.as_ref().clone_into(&mut self.last_title);
        true
    }

    /// Refresh synchronized-output bookkeeping after a terminal mutation.
    pub(super) fn update_sync_output(
        &mut self,
        terminal: &GhosttyTerminal<'_>,
        now: tokio::time::Instant,
    ) -> bool {
        let active = terminal.mode(Mode::SYNC_OUTPUT).unwrap_or(false);
        if active {
            self.sync_output_since.get_or_insert(now);
            self.sync_output_dirty = true;
        } else {
            self.sync_output_since = None;
            self.sync_output_dirty = false;
        }
        active
    }
}

/// The chrome label for one pane: the label every list shares (never a
/// shell's `user@host:path` prompt) and its ADR-0035 attention. Agent
/// records are not read here.
pub(super) fn pane_label<'a>(
    kernel: &AttachKernel,
    panes: &'a HashMap<ResourceId, PaneSlot>,
    id: &ResourceId,
) -> Option<crate::render::chrome::dividers::PaneLabel<'a>> {
    let (key, slot) = panes.get_key_value(id)?;
    let text = slot.display_label().unwrap_or_default();
    Some(crate::render::chrome::dividers::PaneLabel {
        text: Cow::Owned(text),
        slot_tab: slot.slot_tab,
        agent: None,
        attention: slot.attention,
        seen: slot.seen,
        // Borrowed from the map key, so it lives as long as `panes`.
        host: key.host().map(phux_protocol::ids::SatelliteHost::as_str),
        unreachable: slot.satellite_down,
        origin: origin_badge(slot, Instant::now()).or_else(super::sync_input::badge),
        corner: slot.exit_line().or_else(|| {
            let rows = published_terminal(kernel, id).and_then(rows_scrolled_back)?;
            Some(format!("↑ {rows}"))
        }),
        // A signal death reads as a failure; an unreported status as clean.
        exit: slot.exited.map(|mark| {
            mark.status
                .unwrap_or_else(|| if mark.signal.is_some() { 128 } else { 0 })
        }),
    })
}

/// Rows between the viewport's bottom and the live tail, `None` while the
/// viewport follows the tail (or at it).
fn rows_scrolled_back(terminal: &GhosttyTerminal<'_>) -> Option<u64> {
    if terminal.viewport_active().unwrap_or(true) {
        return None;
    }
    let bar = terminal.scrollbar().ok()?;
    let rows = bar.total.saturating_sub(bar.offset.saturating_add(bar.len));
    (rows > 0).then_some(rows)
}

/// The origin badge still inside its lifetime, dim after the bright interval.
fn origin_badge(
    slot: &PaneSlot,
    now: Instant,
) -> Option<crate::render::chrome::dividers::OriginBadge<'_>> {
    let mark = slot.input_origin.as_ref()?;
    let age = now.saturating_duration_since(mark.since);
    if mark.label.is_empty() || age >= INPUT_ORIGIN_LIFE {
        return None;
    }
    Some(crate::render::chrome::dividers::OriginBadge {
        text: mark.label.as_str(),
        dim: age >= INPUT_ORIGIN_BRIGHT,
    })
}

/// Forget every pane's front buffer so its next paint rewrites dirty rows
/// whole; required after anything writes over pane interiors (see
/// `render::FrontBuffer`), and always safe.
pub(super) fn invalidate_all_fronts(panes: &mut HashMap<ResourceId, PaneSlot>) {
    for slot in panes.values_mut() {
        slot.renderer.invalidate_front();
    }
}

/// Delete the kitty images of every pane `visible` rejects (see
/// `TerminalRenderer::release_kitty`); a no-op for a pane that holds none.
pub(super) fn release_hidden_kitty(
    out: &mut impl std::io::Write,
    panes: &mut HashMap<ResourceId, PaneSlot>,
    visible: impl Fn(&ResourceId) -> bool,
) {
    for (_, slot) in panes.iter_mut().filter(|(id, _)| !visible(id)) {
        let _ = slot.renderer.release_kitty(out);
    }
}

/// A test session with published synthesized replicas, seeded through the
/// same ATTACHED / bootstrap / `ATTACH_READY` path as production.
#[cfg(test)]
pub(super) fn published_test_state(
    entries: &[(&ResourceId, u16, u16, &[u8])],
) -> (
    AttachKernel,
    KernelEffectBuffer,
    HashMap<ResourceId, PaneSlot>,
) {
    use phux_client_core::session::KernelInput;
    use phux_protocol::{BootstrapId, BootstrapProfile, BootstrapStreamProfile, StreamId};

    let mut kernel = SessionKernel::new(
        GhosttyAdapter::new(BootstrapLimits::default()),
        BootstrapProfile::SynthesizedVtRaw,
    );
    let mut effects = KernelEffectBuffer::new();
    let terminals: Vec<_> = entries
        .iter()
        .map(|(terminal_id, ..)| (*terminal_id).clone())
        .collect();
    kernel
        .update(
            KernelInput::AttachStarted {
                attach_id: 1,
                terminals: &terminals,
            },
            &mut effects,
        )
        .expect("test ATTACHED");

    let stream_id = StreamId::new(1).expect("test stream");
    let bootstrap_id = BootstrapId::new(1).expect("test bootstrap");
    for (terminal_id, cols, rows, bytes) in entries {
        kernel
            .update(
                KernelInput::BootstrapBegin {
                    terminal_id,
                    stream_id,
                    bootstrap_id,
                    profile: BootstrapStreamProfile::SynthesizedVtRaw,
                    geometry: phux_client_core::engine::CanonicalGeometry::new(*cols, *rows)
                        .expect("test geometry"),
                    base_seq: 0,
                },
                &mut effects,
            )
            .expect("test BOOTSTRAP_BEGIN");
        kernel
            .update(
                KernelInput::BootstrapChunk {
                    terminal_id,
                    stream_id,
                    bootstrap_id,
                    chunk_seq: 0,
                    payload: bytes,
                },
                &mut effects,
            )
            .expect("test BOOTSTRAP_CHUNK");
        kernel
            .update(
                KernelInput::BootstrapReady {
                    terminal_id,
                    stream_id,
                    bootstrap_id,
                    history_cursor: None,
                },
                &mut effects,
            )
            .expect("test BOOTSTRAP_READY");
    }
    kernel
        .update(KernelInput::AttachReady { attach_id: 1 }, &mut effects)
        .expect("test ATTACH_READY");

    let mut panes = HashMap::with_capacity(entries.len());
    for (terminal_id, cols, rows, _) in entries {
        let mut slot = PaneSlot::new_with_size(*cols, *rows).expect("test pane slot");
        let terminal = published_terminal(&kernel, terminal_id).expect("published test terminal");
        slot.title_changed(terminal);
        slot.update_sync_output(terminal, tokio::time::Instant::now());
        panes.insert((*terminal_id).clone(), slot);
    }
    (kernel, KernelEffectBuffer::new(), panes)
}

mod metadata;
pub(super) use metadata::*;
mod window_name;
pub(in crate::attach) use window_name::{auto_named, cwd_basename, display_window_name};

#[cfg(test)]
mod tests;

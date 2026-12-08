//! OSC 52 clipboard reads: `defaults.clipboard-read` denies, allows, or asks
//! ([`ClipboardReadOverlay`]). Only the focused pane of a focused window may
//! read, one at a time, prompting at most once per [`PROMPT_COOLDOWN`]; the
//! host's answer goes back as `CLIPBOARD_REPLY` only if that pane still has
//! focus. A pane's `phux clipboard paste` is the same read, told why when
//! it is refused.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use phux_client_core::engine::ClipboardSelection;
use phux_config::ClipboardRead;
use phux_protocol::ResourceId;
use phux_protocol::clipboard::ClipboardRefusal;
use phux_protocol::input::key::{KeyAction, KeyEvent, PhysicalKey};
use phux_protocol::input::mouse::MouseEvent;
use phux_protocol::wire::frame::MAX_CLIPBOARD_TEXT;
use ratatui::layout::Rect;
use ratcn::Button;
use ratcn::runtime::{DeclareCtx, Event, EventResult, FocusState};

use crate::render::Theme;
use crate::render::kit;
use crate::render::overlay::dialog::{
    CHROME_ROWS, DialogSurface, dialog, dialog_lifecycle, dialog_width, fit_description,
};
use crate::render::overlay::{OverlayCommand, RenderOverlay};

/// The shortest time between two prompts from one pane.
pub(in crate::attach) const PROMPT_COOLDOWN: Duration = Duration::from_secs(3);

/// How long the host terminal has to answer before the read is dropped.
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);

/// How long an unanswered prompt holds off other reads, in case it was
/// closed without an answer.
const ASK_TIMEOUT: Duration = Duration::from_secs(60);

/// The read state the driver and the prompt share.
pub(in crate::attach) type SharedClipboardReads = Rc<RefCell<ClipboardReads>>;

/// What the driver does with one read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::attach) enum ReadAction {
    /// Drop it without asking anyone.
    Drop,
    /// Raise the prompt.
    Ask,
    /// Allowed: [`ClipboardReads::take_query`] has the host query.
    Query,
}

/// The person's answer to the prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::attach) enum Choice {
    AllowOnce,
    AllowPane,
    Deny,
}

/// Where the one read in flight stands.
#[derive(Debug, Default)]
pub(in crate::attach) enum ReadPhase {
    /// No read in flight.
    #[default]
    Idle,
    /// A prompt is up, since when.
    Asking(Instant),
    /// Allowed, not yet asked of the host terminal.
    Approved(ResourceId, ClipboardSelection),
    /// Asked of the host terminal, and when.
    Awaiting(ResourceId, ClipboardSelection, Instant),
}

impl ReadPhase {
    /// Whether this phase holds off another read at `now`. A prompt or a
    /// host query that outlived its timeout no longer does.
    fn in_flight(&self, now: Instant) -> bool {
        match self {
            Self::Idle => false,
            Self::Asking(at) => now.duration_since(*at) < ASK_TIMEOUT,
            Self::Approved(..) => true,
            Self::Awaiting(_, _, at) => now.duration_since(*at) < REPLY_TIMEOUT,
        }
    }

    /// Leave `Approved` for `Idle`, handing back the read; any other phase
    /// stays as it is.
    fn take_approved(&mut self) -> Option<(ResourceId, ClipboardSelection)> {
        match std::mem::take(self) {
            Self::Approved(pane, selection) => Some((pane, selection)),
            other => {
                *self = other;
                None
            }
        }
    }

    /// Leave `Awaiting` for `Idle`, handing back the read; any other phase
    /// stays as it is.
    fn take_awaiting(&mut self) -> Option<(ResourceId, ClipboardSelection, Instant)> {
        match std::mem::take(self) {
            Self::Awaiting(pane, selection, at) => Some((pane, selection, at)),
            other => {
                *self = other;
                None
            }
        }
    }
}

#[derive(Debug, Default)]
pub(in crate::attach) struct ClipboardReads {
    /// Whether the server takes `CLIPBOARD_REPLY`; without it nothing is
    /// ever asked.
    supported: bool,
    /// The host terminal's window has focus, as its focus reports say
    /// (assumed when it sends none).
    window_focused: bool,
    /// Panes allowed for the rest of this attach.
    granted: HashSet<ResourceId>,
    /// When each pane last prompted.
    prompted: HashMap<ResourceId, Instant>,
    /// The read in flight, if any.
    phase: ReadPhase,
    /// Panes whose `phux clipboard paste` waits on this client.
    pastes: HashSet<ResourceId>,
    /// Pastes refused, for the driver to send.
    refusals: Vec<(ResourceId, ClipboardRefusal)>,
}

impl ClipboardReads {
    pub(in crate::attach) fn shared(supported: bool) -> SharedClipboardReads {
        Rc::new(RefCell::new(Self {
            supported,
            window_focused: true,
            ..Self::default()
        }))
    }

    /// Fold a host terminal focus report.
    pub(in crate::attach) const fn set_window_focused(&mut self, focused: bool) {
        self.window_focused = focused;
    }

    /// `pane`'s `phux clipboard paste` waits on the read that follows.
    pub(in crate::attach) fn note_paste(&mut self, pane: ResourceId) {
        self.pastes.insert(pane);
    }

    /// Refuse `pane`'s waiting paste, if it has one.
    fn refuse(&mut self, pane: &ResourceId, reason: ClipboardRefusal) {
        if self.pastes.remove(pane) {
            self.refusals.push((pane.clone(), reason));
        }
    }

    /// The pastes to refuse, a paste whose host query went unanswered among
    /// them.
    pub(in crate::attach) fn take_refusals(
        &mut self,
        now: Instant,
    ) -> Vec<(ResourceId, ClipboardRefusal)> {
        if self.deadline().is_some_and(|at| now >= at)
            && let Some((pane, ..)) = self.phase.take_awaiting()
        {
            self.refuse(&pane, ClipboardRefusal::Unavailable);
        }
        std::mem::take(&mut self.refusals)
    }

    /// When a paste's unanswered host query must be refused.
    pub(in crate::attach) fn deadline(&self) -> Option<Instant> {
        match &self.phase {
            ReadPhase::Awaiting(pane, _, at) if self.pastes.contains(pane) => {
                Some(*at + REPLY_TIMEOUT)
            }
            _ => None,
        }
    }

    /// Decide `pane`'s read. `focused` is true when it is this client's
    /// focused pane; the window must have focus too.
    pub(in crate::attach) fn on_read(
        &mut self,
        pane: &ResourceId,
        selection: ClipboardSelection,
        focused: bool,
        policy: ClipboardRead,
        now: Instant,
    ) -> ReadAction {
        let in_flight = self.phase.in_flight(now);
        let focused = focused && self.window_focused;
        if !self.supported || !focused || policy == ClipboardRead::Deny || in_flight {
            let reason = if policy == ClipboardRead::Deny {
                ClipboardRefusal::Disabled
            } else {
                ClipboardRefusal::Unavailable
            };
            self.refuse(pane, reason);
            return ReadAction::Drop;
        }
        if policy == ClipboardRead::Allow || self.granted.contains(pane) {
            self.phase = ReadPhase::Approved(pane.clone(), selection);
            return ReadAction::Query;
        }
        if self
            .prompted
            .get(pane)
            .is_some_and(|at| now.duration_since(*at) < PROMPT_COOLDOWN)
        {
            self.refuse(pane, ClipboardRefusal::Unavailable);
            return ReadAction::Drop;
        }
        self.prompted.insert(pane.clone(), now);
        self.phase = ReadPhase::Asking(now);
        ReadAction::Ask
    }

    /// Record the person's answer for `pane`. A pane grant always sticks,
    /// but only an open prompt's answer starts a read: a prompt whose phase
    /// a later read already replaced must not overwrite it.
    pub(in crate::attach) fn decide(
        &mut self,
        pane: &ResourceId,
        selection: ClipboardSelection,
        choice: Choice,
    ) {
        if choice == Choice::AllowPane {
            self.granted.insert(pane.clone());
        }
        if choice == Choice::Deny {
            self.refuse(pane, ClipboardRefusal::Declined);
        }
        if !matches!(self.phase, ReadPhase::Asking(_)) {
            return;
        }
        self.phase = match choice {
            Choice::Deny => ReadPhase::Idle,
            Choice::AllowOnce | Choice::AllowPane => ReadPhase::Approved(pane.clone(), selection),
        };
    }

    /// The OSC 52 query to write to the host terminal for an allowed read.
    pub(in crate::attach) fn take_query(&mut self, now: Instant) -> Option<Vec<u8>> {
        let (pane, selection) = self.phase.take_approved()?;
        let mut query = b"\x1b]52;".to_vec();
        query.push(selection.byte());
        query.extend_from_slice(b";?\x1b\\");
        self.phase = ReadPhase::Awaiting(pane, selection, now);
        Some(query)
    }

    /// The host terminal answered with `base64`: the reply for the pane that
    /// asked, if it still has focus, the answer came in time, and it is
    /// UTF-8 text within the cap.
    pub(in crate::attach) fn take_reply(
        &mut self,
        base64: &[u8],
        focused: Option<&ResourceId>,
        now: Instant,
    ) -> Option<(ResourceId, ClipboardSelection, String)> {
        let (pane, selection, at) = self.phase.take_awaiting()?;
        let text = (focused == Some(&pane) && now.duration_since(at) < REPLY_TIMEOUT)
            .then(|| {
                base64::engine::general_purpose::STANDARD
                    .decode(base64)
                    .ok()
            })
            .flatten()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .filter(|text| text.len() <= MAX_CLIPBOARD_TEXT);
        let Some(text) = text else {
            self.refuse(&pane, ClipboardRefusal::Unavailable);
            return None;
        };
        // The server hands it to a waiting paste before the pane.
        self.pastes.remove(&pane);
        Some((pane, selection, text))
    }
}

/// How long a new prompt ignores the keys that allow, so a word being typed
/// or an Enter already on its way can't answer a read the person never saw.
pub(in crate::attach) const PROMPT_ARMING: Duration = Duration::from_millis(500);

/// The `ask` prompt, a ratcn [`Dialog`](ratcn::Dialog) with three buttons. Enter presses
/// the focused one (focus starts on `Allow once`), `y` allows once, `a`
/// allows this pane for the rest of the attach, Esc or `n` denies. Allowing,
/// by key or by click, waits out [`PROMPT_ARMING`].
pub(in crate::attach) struct ClipboardReadOverlay {
    pane: ResourceId,
    shown: Instant,
    selection: ClipboardSelection,
    reads: SharedClipboardReads,
    message: String,
    focus: FocusState,
    ui: DialogSurface<FocusState, Msg>,
}

/// What the dialog's buttons and focus traversal ask for.
#[derive(Debug, Clone)]
enum Msg {
    Focus(FocusState),
    Answer(Choice),
}

const DIALOG: &str = "clipboard-read";
const DENY: &str = "deny";
const PANE: &str = "pane";
const ONCE: &str = "once";

/// The narrowest dialog that fits all three buttons on one row: `Deny`,
/// `Allow pane`, `Allow once` (label plus four cells each, two apart),
/// inside the border and padding.
const MIN_WIDTH: u16 = 8 + 14 + 14 + 2 * 2 + 4;

impl ClipboardReadOverlay {
    pub(in crate::attach) fn new(
        pane: ResourceId,
        selection: ClipboardSelection,
        label: &str,
        reads: SharedClipboardReads,
        theme: &Theme,
    ) -> Self {
        let what = match selection {
            ClipboardSelection::Clipboard => "clipboard",
            ClipboardSelection::Primary => "primary selection",
        };
        Self {
            pane,
            shown: Instant::now(),
            selection,
            reads,
            message: format!("{label} wants to read your {what}"),
            focus: FocusState::intent([DIALOG, ONCE]),
            ui: DialogSurface::new(theme, |focus| focus, Msg::Focus),
        }
    }

    /// A half-width dialog (at least [`MIN_WIDTH`]) exactly tall enough for
    /// the message wrapped to its inner width, centered.
    fn modal_area(&self, outer: Rect) -> Rect {
        let width = dialog_width(outer, MIN_WIDTH, self.ui.breakpoints);
        fit_description(outer, width, &self.message, CHROME_ROWS)
    }

    /// Declare the dialog filling `area` (the modal rect).
    fn declare(&self, area: Rect) -> impl FnMut(&mut DeclareCtx<'_, FocusState, Msg>) + use<> {
        let message = self.message.clone();
        move |ctx| {
            let answer = |choice| move || Msg::Answer(choice);
            let deny = Button::new("Deny")
                .secondary()
                .on_press(answer(Choice::Deny));
            let pane = Button::new("Allow pane")
                .secondary()
                .on_press(answer(Choice::AllowPane));
            let once = Button::new("Allow once").on_press(answer(Choice::AllowOnce));
            let dialog = dialog("Clipboard read?", area)
                .description(message.clone())
                .on_dismiss(answer(Choice::Deny))
                .action(DENY, deny)
                .action(PANE, pane)
                .action(ONCE, once);
            ctx.component(DIALOG, dialog, area);
        }
    }

    /// Route one ratcn event and fold its message into a command.
    fn route(&mut self, event: Event) -> OverlayCommand {
        let area = self.modal_area(self.ui.viewport());
        let declare = self.declare(area);
        match self.ui.route(event, &self.focus, declare) {
            EventResult::Emit(Msg::Focus(focus)) => {
                self.focus = focus;
                OverlayCommand::Stay
            }
            EventResult::Emit(Msg::Answer(choice)) => self.answer(choice),
            EventResult::Consumed | EventResult::Ignored => OverlayCommand::Stay,
        }
    }

    /// Record `choice` and close, unless it allows before the prompt armed.
    fn answer(&self, choice: Choice) -> OverlayCommand {
        let armed = self.shown.elapsed() >= PROMPT_ARMING;
        if choice != Choice::Deny && !armed {
            return OverlayCommand::Stay;
        }
        self.reads
            .borrow_mut()
            .decide(&self.pane, self.selection, choice);
        OverlayCommand::Dismiss
    }
}

impl RenderOverlay for ClipboardReadOverlay {
    dialog_lifecycle!(ui, focus, modal_area, declare);

    fn asks(&self) -> bool {
        true
    }

    fn handle_key(&mut self, key: &KeyEvent) -> OverlayCommand {
        if key.action != KeyAction::Press {
            return OverlayCommand::Stay;
        }
        // The letter shortcuts answer whichever button has focus.
        match key.key {
            PhysicalKey::N => return self.answer(Choice::Deny),
            PhysicalKey::Y => return self.answer(Choice::AllowOnce),
            PhysicalKey::A => return self.answer(Choice::AllowPane),
            _ => {}
        }
        kit::key(key).map_or(OverlayCommand::Stay, |event| self.route(event))
    }

    fn handle_mouse(&mut self, mouse: &MouseEvent) -> OverlayCommand {
        kit::mouse(mouse).map_or(OverlayCommand::Stay, |event| self.route(event))
    }
}

#[cfg(test)]
mod tests;

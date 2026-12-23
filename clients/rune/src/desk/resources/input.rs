//! Pointer, wheel and keys into a surface whose producer takes input
//! (`SEND_DOCUMENT_INPUT`). A document with no control class, or one that
//! refused this window, stays a read-only mirror and captures nothing.
//! A press that moves drags, selecting text on the host. Cmd+V pastes this
//! machine's clipboard into it, and Cmd+C brings the host's clipboard back.
//! The first input takes the surface's lease, pausing agents there until
//! Hand back (`docs/authority.md#handing-off`).

use phux_client_core::document_input::{DocumentInputs, frame_point, scroll};
use phux_client_runtime::control::Status;
use phux_protocol::ResourceId;
use phux_protocol::wire::frame::{
    CommandResult, DocumentInput, DocumentKey, ErrorCode, MAX_CLIPBOARD_TEXT,
};
use rune::{Key, Mods, Tx};

use super::{Body, Desk};
use crate::desk::NoticeKind;

/// How far, in points, a press may wander and still be a click; rune's own
/// click run allows the same.
pub(super) const DRAG_SLOP: f32 = 4.0;

/// What a key does to a document, or `None` when it is not the pane's: Cmd
/// and Ctrl chords stay the app's, and keys outside the document's small
/// named set are dropped rather than guessed at.
pub(super) fn document_typed(key: &Key, mods: Mods) -> Option<DocumentInput> {
    if mods.cmd || mods.ctrl || mods.logo {
        return None;
    }
    let named = match key {
        Key::Text(text) => {
            return (!text.is_empty() && !text.chars().any(char::is_control))
                .then(|| DocumentInput::Type { text: text.clone() });
        }
        Key::Enter => DocumentKey::Enter,
        Key::Tab => DocumentKey::Tab,
        Key::Backspace => DocumentKey::Backspace,
        Key::Escape => DocumentKey::Escape,
        Key::Up => DocumentKey::ArrowUp,
        Key::Down => DocumentKey::ArrowDown,
        Key::Left => DocumentKey::ArrowLeft,
        Key::Right => DocumentKey::ArrowRight,
        _ => return None,
    };
    // Shift-Tab and the like have no named form; a plain key would lie.
    (!mods.shift && !mods.alt).then_some(DocumentInput::Key { key: named })
}

impl Desk {
    /// The frame size of a surface that takes pointer and keys now.
    pub fn document_input_frame(&self, id: &ResourceId) -> Option<[u32; 2]> {
        if !self.connection.resources.input.accepts(id) {
            return None;
        }
        match &self.connection.resources.entries.get(id)?.body {
            Body::Surface(image) if image.error().is_none() => image.size(),
            _ => None,
        }
    }

    /// What a list calls the document: a **Live mirror** when its producer
    /// declared a control class, else a **Read-only mirror**, and **View
    /// only** once it refused this window.
    pub fn mirror_label(&self, id: &ResourceId) -> &'static str {
        let input = &self.connection.resources.input;
        match (input.refused(id), input.control(id)) {
            (Some(_), _) => "View only",
            (None, Some(_)) => "Live mirror",
            (None, None) => "Read-only mirror",
        }
    }

    /// Why a document will not take this window's input, once it said.
    pub fn document_input_refused(&self, id: &ResourceId) -> Option<&'static str> {
        self.connection.resources.input.refused(id)
    }

    fn send_document_input(&mut self, id: &ResourceId, intent: DocumentInput) -> bool {
        self.send_document_request(id, intent).is_some()
    }

    fn send_document_request(&mut self, id: &ResourceId, intent: DocumentInput) -> Option<u32> {
        let client = self.connection.client.clone()?;
        if client.status() != Status::Attached || self.document_input_frame(id).is_none() {
            return None;
        }
        let input = &mut self.connection.resources.input;
        if let Some(take) = input.take_lease(id, std::time::Instant::now()) {
            let request = client.with_control(|control| control.send_command(take));
            input.sent(request, id.clone());
        }
        let command = DocumentInputs::command(id, intent);
        let request = client.with_control(|control| control.send_command(command));
        input.sent(request, id.clone());
        client.wake();
        Some(request)
    }

    /// Whether this window drives `id`: its input took the lease, which
    /// pauses agents there.
    pub fn document_driving(&self, id: &ResourceId) -> bool {
        let now = std::time::Instant::now();
        self.connection.resources.input.driving(id, now)
    }

    /// Give `id` back to whoever else drives it, agents included.
    pub fn hand_back_document(&mut self, id: &ResourceId) {
        let Some(give) = self.connection.resources.input.hand_back(id) else {
            return;
        };
        if let Some(client) = self.connection.client.clone() {
            client.with_control(|control| control.send_command(give));
            client.wake();
        }
        self.generation += 1;
    }

    /// Answering `question` about a screen this window drives hands the
    /// screen back first, so the agent can act on the answer there.
    pub(in crate::desk) fn hand_back_asked_screen(
        &mut self,
        terminal: &ResourceId,
        question: &str,
    ) {
        let surface = (self.activities.ask(terminal).cloned())
            .or_else(|| self.inbox.questions.ask(terminal))
            .filter(|ask| ask.id == question)
            .and_then(|ask| ask.surface);
        if let Some(surface) = surface.filter(|s| self.document_driving(s)) {
            self.hand_back_document(&surface);
        }
    }

    /// The surface on screen, when it takes input now.
    fn shown_input_document(&self) -> Option<ResourceId> {
        let id = self.connection.shown.as_ref()?.resource.clone();
        self.document_input_frame(&id).is_some().then_some(id)
    }

    /// Whether the shown resource is a document that takes no typing.
    pub(in crate::desk) fn shows_untypable_document(&self) -> bool {
        self.shown_resource()
            .is_some_and(|id| self.is_document(id) && self.document_input_frame(id).is_none())
    }

    /// Cmd+V over a surface that takes input: this machine's clipboard
    /// goes to the host's and the host presses its paste chord. False when
    /// no such surface is on screen.
    pub(in crate::desk) fn paste_into_document(&self, tx: &mut Tx) -> bool {
        let Some(id) = self.shown_input_document() else {
            return false;
        };
        let fence = self.connection.callback_fence();
        tx.read_clipboard(move |desk: &mut Self, content, _| {
            if !fence
                .as_ref()
                .is_some_and(|fence| fence.is_current(&desk.connection))
                || !desk.pastes_allowed()
            {
                return;
            }
            let text = content.text();
            if text.is_empty() {
                desk.say(NoticeKind::Error, "Nothing here can be pasted.");
            } else if text.len() > MAX_CLIPBOARD_TEXT {
                desk.say(
                    NoticeKind::Error,
                    "Clipboard too large to paste (over 1 MiB).",
                );
            } else {
                let paste = DocumentInput::Paste {
                    text: text.to_owned(),
                    chord: true,
                };
                desk.connection.resources.pasting = desk.send_document_request(&id, paste);
            }
        });
        true
    }

    /// Cmd+C over a surface that takes input: ask its host for its
    /// clipboard; the reply lands on this machine's. False when no such
    /// surface is on screen.
    pub(in crate::desk) fn copy_from_document(&mut self) -> bool {
        let Some(id) = self.shown_input_document() else {
            return false;
        };
        let copy = DocumentInput::CopyClipboard { reply: 0 };
        if let Some(request) = self.send_document_request(&id, copy) {
            self.connection.resources.copying = Some(request);
        }
        true
    }

    /// A copy from a host answered with its text: onto this machine's
    /// clipboard. True when `result` was one.
    pub(in crate::desk) fn host_copied(
        &mut self,
        request: u32,
        result: &CommandResult,
        tx: &mut Tx,
    ) -> bool {
        let Some(text) = self.connection.resources.input.copied(request, result) else {
            return false;
        };
        let _ = self.connection.resources.input.answer(request, result);
        self.connection.resources.copying = None;
        tx.copy(text);
        self.say(NoticeKind::Info, "Copied the host's clipboard.");
        true
    }

    /// A press at `x, y` in an area `w` by `h` where the surface is drawn
    /// contain-fit: click the frame pixel under it, unless it fell in the
    /// letterbox.
    pub fn document_press(&mut self, id: &ResourceId, [x, y, w, h]: [f32; 4]) {
        self.focus_pane(id);
        let Some(frame) = self.document_input_frame(id) else {
            return;
        };
        if let Some([x, y]) = frame_point([0.0, 0.0, w, h], frame, [x, y]) {
            self.send_document_input(id, DocumentInput::Click { x, y });
        }
        // A phone has no keys of its own: a tap brings its keyboard, as a
        // tap on a terminal does.
        // ponytail: any tap raises it; ask the tree whether a field took
        // focus if a keyboard over a plain button gets in the way.
        if let Some(phone) = self.phone.as_mut() {
            phone.keyboard = true;
        }
    }

    /// A press that went down at `from` and came up at `to`, in an area
    /// `w` by `h` where the surface is drawn contain-fit: a click where it
    /// went down when it moved less than `DRAG_SLOP` points, else a drag
    /// between the two frame pixels, which selects text.
    pub fn document_release(
        &mut self,
        id: &ResourceId,
        from: [f32; 2],
        to: [f32; 2],
        [w, h]: [f32; 2],
    ) {
        if (to[0] - from[0]).hypot(to[1] - from[1]) < DRAG_SLOP {
            return self.document_press(id, [from[0], from[1], w, h]);
        }
        let Some(frame) = self.document_input_frame(id) else {
            return;
        };
        // ponytail: a drag that ends in the letterbox is dropped; clamp it
        // to the image's edge if selecting past the edge matters.
        let at = |p: [f32; 2]| frame_point([0.0, 0.0, w, h], frame, p);
        if let (Some(from), Some(to)) = (at(from), at(to)) {
            let drag = DocumentInput::Drag {
                from: from.into(),
                to: to.into(),
            };
            self.send_document_input(id, drag);
        }
    }

    /// A wheel turn over the surface, as Rune reports it (content movement
    /// in points), scrolled in frame pixels.
    pub fn document_wheel(&mut self, id: &ResourceId, area: [f32; 2], content: [f32; 2]) -> bool {
        let Some(frame) = self.document_input_frame(id) else {
            return false;
        };
        if let Some(intent) = scroll(area, frame, content) {
            self.send_document_input(id, intent);
        }
        true
    }

    /// Text from a phone keyboard while a surface that takes input is shown;
    /// true when the document took it. A lone newline is Return, as a
    /// system keyboard sends it.
    pub(in crate::desk) fn document_text(&mut self, text: &str) -> bool {
        let key = match text {
            "\n" | "\r" => Key::Enter,
            "\t" => Key::Tab,
            "\u{8}" | "\u{7f}" => Key::Backspace,
            _ => Key::Text(text.into()),
        };
        self.document_typed_key(&key, Mods::default())
    }

    /// A key from the drawn keyboard or the accessory bar, for a shown
    /// surface that takes input.
    pub(in crate::desk) fn document_soft(&mut self, soft: &super::super::phone::Soft) -> bool {
        match soft {
            super::super::phone::Soft::Char(c) => self.document_text(&c.to_string()),
            super::super::phone::Soft::Key(key) => self.document_typed_key(key, Mods::default()),
        }
    }

    fn document_typed_key(&mut self, key: &Key, mods: Mods) -> bool {
        let Some(id) = self.shown_input_document() else {
            return false;
        };
        document_typed(key, mods).is_some_and(|intent| self.send_document_input(&id, intent))
    }

    /// A key nothing else took, while a surface that takes input is shown;
    /// true when the document took it.
    pub(in crate::desk) fn document_key(&mut self, event: &rune::KeyEvent) -> bool {
        self.document_typed_key(&event.key, event.mods)
    }

    /// Settle a reply to a send; true when it was one.
    #[expect(
        clippy::print_stderr,
        reason = "nothing in the window can show it; stderr is the app's log"
    )]
    pub(in crate::desk) fn document_input_result(
        &mut self,
        request: u32,
        result: &CommandResult,
    ) -> bool {
        let held = matches!(
            result,
            CommandResult::Error {
                code: ErrorCode::InputLeaseHeld,
                ..
            }
        );
        match self.connection.resources.input.answer(request, result) {
            Ok(None) => false,
            Ok(Some(refusal)) => {
                let text = format!("{} is view only: {}.", refusal.resource, refusal.reason);
                self.say(NoticeKind::Error, text);
                self.generation += 1;
                true
            }
            Err(error) if self.connection.resources.copying == Some(request) => {
                self.connection.resources.copying = None;
                self.say(
                    NoticeKind::Error,
                    format!("Could not copy from the host: {error}"),
                );
                true
            }
            Err(error) if self.connection.resources.pasting == Some(request) => {
                self.connection.resources.pasting = None;
                self.say(
                    NoticeKind::Error,
                    format!("Could not paste on the host: {error}"),
                );
                true
            }
            Err(_) if held => {
                self.say(
                    NoticeKind::Info,
                    "Someone else is driving this. It's yours once they hand it back.",
                );
                self.generation += 1;
                true
            }
            Err(error) => {
                eprintln!("phux-rune: document input not delivered: {error}");
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printable_keys_type_named_keys_press_and_app_chords_pass() {
        let plain = Mods::default();
        let shift = Mods {
            shift: true,
            ..Mods::default()
        };
        let cmd = Mods {
            cmd: true,
            ..Mods::default()
        };
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        let text = |t: &str| Key::Text(t.into());
        let typed = |t: &str| Some(DocumentInput::Type { text: t.into() });
        let key = |key| Some(DocumentInput::Key { key });
        assert_eq!(document_typed(&text("a"), plain), typed("a"));
        assert_eq!(document_typed(&text("A"), shift), typed("A"));
        assert_eq!(document_typed(&Key::Enter, plain), key(DocumentKey::Enter));
        assert_eq!(document_typed(&Key::Tab, plain), key(DocumentKey::Tab));
        assert_eq!(
            document_typed(&Key::Backspace, plain),
            key(DocumentKey::Backspace)
        );
        assert_eq!(
            document_typed(&Key::Escape, plain),
            key(DocumentKey::Escape)
        );
        assert_eq!(document_typed(&Key::Up, plain), key(DocumentKey::ArrowUp));
        assert_eq!(
            document_typed(&Key::Down, plain),
            key(DocumentKey::ArrowDown)
        );
        assert_eq!(
            document_typed(&Key::Left, plain),
            key(DocumentKey::ArrowLeft)
        );
        assert_eq!(
            document_typed(&Key::Right, plain),
            key(DocumentKey::ArrowRight)
        );
        assert_eq!(document_typed(&Key::Tab, shift), None, "no shift-tab");
        assert_eq!(
            document_typed(&Key::Command('c'), cmd),
            None,
            "app shortcut"
        );
        assert_eq!(document_typed(&text(" "), cmd), None, "Cmd-Space");
        assert_eq!(document_typed(&text("c"), ctrl), None, "control chord");
        assert_eq!(
            document_typed(&Key::Function(5), plain),
            None,
            "unnamed key"
        );
    }
}

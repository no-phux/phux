//! Answering a pane's OSC 52 clipboard read
//! (`docs/program-sequences.md#clipboard-osc-52`), its `phux clipboard`
//! request (`phux_protocol::clipboard`) and its link request
//! (`docs/ssh.md#opening-links`).

use phux_client_core::engine::{ClipboardSelection, ClipboardText};
use phux_protocol::caps::ServerFeatureExt;
use phux_protocol::clipboard::{ClipboardOp, ClipboardRefusal};
use phux_protocol::input::paste::ClipboardData;
use phux_protocol::open_url::OpenUrlOp;
use phux_protocol::wire::frame::{Command, MAX_CLIPBOARD_TEXT};

use super::{ControlPlane, Event, FrameKind, ResourceId, Status};

impl ControlPlane {
    /// Whether the server takes `CLIPBOARD_REPLY`. A host that sees false
    /// leaves reads unanswered and never asks its user.
    #[must_use]
    pub(crate) fn clipboard_replies_supported(&self) -> bool {
        self.server
            .as_ref()
            .is_some_and(|server| server.has_ext(ServerFeatureExt::ClipboardRead))
    }

    /// A replica saw an OSC 52 read: surface it only from the focused
    /// terminal of an attached session, and only when it can be answered.
    /// False when dropped.
    pub(super) fn note_clipboard_read(
        &mut self,
        terminal_id: ResourceId,
        selection: ClipboardSelection,
    ) -> bool {
        let surfaced = self.status == Status::Attached
            && self.clipboard_focus.as_ref() == Some(&terminal_id)
            && self.clipboard_replies_supported();
        if surfaced {
            self.push_event(Event::ClipboardRead {
                terminal_id,
                selection,
            });
        }
        surfaced
    }

    /// A pane's `phux clipboard` request: a copy is its OSC 52 write, a paste
    /// its OSC 52 read, under the same focus rule. A paste that can't be
    /// surfaced is refused at once.
    pub(super) fn clipboard_request(&mut self, terminal_id: ResourceId, text: Option<String>) {
        let focused =
            self.status == Status::Attached && self.clipboard_focus.as_ref() == Some(&terminal_id);
        match text {
            Some(text) if focused => self.push_event(Event::ClipboardWrite {
                terminal_id,
                text: ClipboardText(text),
            }),
            Some(_) => {}
            None => {
                self.clipboard_pastes.insert(terminal_id.clone());
                if !self.note_clipboard_read(terminal_id.clone(), ClipboardSelection::Clipboard) {
                    self.refuse_clipboard_read(&terminal_id, ClipboardRefusal::Unavailable);
                }
            }
        }
    }

    /// Tell the server this connection won't answer `terminal_id`'s
    /// `phux clipboard paste`, if one waits on it; a pane's own OSC 52 read
    /// just goes unanswered.
    pub fn refuse_clipboard_read(&mut self, terminal_id: &ResourceId, reason: ClipboardRefusal) {
        if !self.clipboard_pastes.remove(terminal_id) || !self.handshake_ready {
            return;
        }
        let request_id = self.next_request_id();
        self.queue_frame(&FrameKind::Command {
            request_id,
            command: Command::Clipboard {
                terminal_id: terminal_id.clone(),
                op: ClipboardOp::Refuse { reason },
            },
        });
    }

    /// Answer link request `id` from `terminal_id` ([`Event::OpenUrl`]):
    /// opened, or not. The server ignores an answer it no longer waits for.
    pub fn open_url_reply(&mut self, terminal_id: &ResourceId, id: u64, opened: bool) {
        if !self.handshake_ready {
            return;
        }
        let request_id = self.next_request_id();
        self.queue_frame(&FrameKind::Command {
            request_id,
            command: Command::OpenUrl {
                terminal_id: terminal_id.clone(),
                op: OpenUrlOp::Reply { id, opened },
            },
        });
    }

    /// Answer `terminal_id`'s OSC 52 read of `selection` with `text`, the
    /// user's clipboard, once they allowed it. False, and only a waiting
    /// paste's refusal is sent, when the server does not take replies, the
    /// session is not attached, input to the terminal is fenced, or the text
    /// is over 1 MiB.
    pub fn send_clipboard_reply(
        &mut self,
        terminal_id: &ResourceId,
        selection: ClipboardSelection,
        text: String,
    ) -> bool {
        if !self.clipboard_replies_supported()
            || self.status != Status::Attached
            || self.delivery_fenced(terminal_id)
            || text.len() > MAX_CLIPBOARD_TEXT
        {
            self.refuse_clipboard_read(terminal_id, ClipboardRefusal::Unavailable);
            return false;
        }
        // The server hands it to a waiting paste before the pane.
        self.clipboard_pastes.remove(terminal_id);
        self.queue_frame(&FrameKind::ClipboardReply {
            terminal_id: terminal_id.clone(),
            selection: selection.byte(),
            text: ClipboardData(text),
        });
        true
    }
}

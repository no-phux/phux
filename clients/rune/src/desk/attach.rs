//! Things that aren't text arriving at a terminal: a clipboard image goes to
//! the server as a file and its path is pasted, for agents that read images;
//! dropped or copied files paste as quoted paths.

use std::path::{Path, PathBuf};

use phux_client_runtime::Client;
use phux_client_runtime::control::FileUploadOutcome;
use phux_protocol::ids::ResourceId;
use rune::{ClipboardContent, Tx};

use super::{Desk, NoticeKind};

/// `path` as one shell word.
pub(super) fn quoted(path: &Path) -> String {
    let path = path.to_string_lossy();
    let safe = |c: char| c.is_ascii_alphanumeric() || "/._-+=:@%,".contains(c);
    if !path.is_empty() && path.chars().all(safe) {
        return path.into_owned();
    }
    format!("'{}'", path.replace('\'', r"'\''"))
}

fn paths_line(paths: &[PathBuf]) -> String {
    let words: Vec<String> = paths.iter().map(|p| quoted(p)).collect();
    words.join(" ")
}

impl Desk {
    /// Read the clipboard for the terminal on screen now: the reply comes
    /// back later, and the keyboard may have moved on by then.
    pub(super) fn paste_clipboard(&mut self, tx: &mut Tx) {
        if let Some(native) = &mut self.native {
            // The host exports one pending native request ID. A new intent
            // supersedes undrained flags, not already-answerable pickers.
            native.paste_requested = false;
            native.attach_requested = false;
        }
        if self.refuse_paste_while_switching() {
            return;
        }
        if self.native.is_none() && self.paste_into_document(tx) {
            return;
        }
        let Some((terminal, view)) = self.keyboard() else {
            return self.say(NoticeKind::Error, "No pane to paste into.");
        };
        if view.is_none() {
            return;
        }
        let terminal = terminal.clone();
        if self.native.is_some() {
            // The system owns a phone's pasteboard and asks its user first;
            // a copied image answers the request captured for this invocation,
            // never an older picker left in the answerable queue.
            let captured = self.pastes_allowed() && self.begin_attaching();
            if let Some(native) = &mut self.native {
                native.paste_requested = captured;
            }
            return;
        }
        let server = self.link.server;
        let fence = self.connection.callback_fence();
        tx.read_clipboard(move |desk: &mut Self, content, _| {
            if fence
                .as_ref()
                .is_some_and(|fence| fence.is_current(&desk.connection))
            {
                desk.paste_answered(&terminal, server, content);
            }
        });
    }

    /// A native host's answer to `paste_requested`: its pasteboard's text,
    /// under the same confirmation as any other paste.
    pub fn paste_from_host(&mut self, text: &str) {
        if !self.pastes_allowed() {
            return self.say(NoticeKind::Error, "Nothing was pasted.");
        }
        // An open composer is where the person is typing: the paste is
        // part of its draft, sent with it.
        if let Some(owner) = self.active_composer().cloned()
            && let Some(draft) = self
                .phone
                .as_mut()
                .and_then(|p| p.composer.draft_mut(&owner))
        {
            return draft.edit.insert(text);
        }
        if let Some(terminal) = self.shown_resource().cloned() {
            self.paste(&terminal, text);
        }
    }

    /// The host's pasteboard held more than a paste may carry.
    pub fn paste_too_large(&mut self) {
        self.say(
            NoticeKind::Error,
            "Clipboard too large to paste (over 1 MiB).",
        );
    }

    /// The clipboard's reply to a paste asked for on `server`.
    fn paste_answered(&mut self, terminal: &ResourceId, server: u64, content: &ClipboardContent) {
        if server != self.link.server {
            return self.say(
                NoticeKind::Error,
                "This window moved to another host; nothing was pasted.",
            );
        }
        if !self.pastes_allowed() {
            return self.say(NoticeKind::Error, "Nothing was pasted.");
        }
        self.paste_content(terminal, content);
    }

    /// A paste of any kind: files, then an image, then text.
    fn paste_content(&mut self, terminal: &ResourceId, content: &ClipboardContent) {
        if self.is_document(terminal) {
            return;
        }
        if !content.files().is_empty() {
            return self.paste(terminal, &paths_line(content.files()));
        }
        if let Some(image) = content.image().filter(|_| content.text().is_empty()) {
            return self.upload(terminal, "png", image.png().to_vec());
        }
        if content.text().is_empty() {
            return self.say(NoticeKind::Error, "Nothing here can be pasted.");
        }
        self.paste(terminal, content.text());
    }

    pub(in crate::desk) fn upload(
        &mut self,
        terminal: &ResourceId,
        extension: &str,
        data: Vec<u8>,
    ) {
        if self.is_document(terminal) {
            return;
        }
        let Some(client) = &self.connection.client else {
            return;
        };
        let transfer = client.put_file(terminal.clone(), extension.to_owned(), data);
        self.track_upload(terminal, extension, transfer);
    }

    /// Bookkeeping after an upload was admitted, including native admission
    /// that checks its destination under the control lock.
    pub(in crate::desk) fn track_upload(
        &mut self,
        terminal: &ResourceId,
        extension: &str,
        transfer: u64,
    ) {
        self.connection
            .uploads
            .push((transfer, terminal.clone(), None));
        let image = ["png", "jpg", "jpeg", "gif", "webp"].contains(&extension);
        self.say(
            NoticeKind::Info,
            if image {
                "Uploading image…"
            } else {
                "Uploading file…"
            },
        );
    }

    /// Files dropped on a pane land in that pane.
    pub fn drop_files(&mut self, terminal: &ResourceId, paths: &[PathBuf]) {
        if self.is_document(terminal) {
            return;
        }
        if self.refuse_paste_while_switching() {
            return;
        }
        if !self.pastes_allowed() {
            return;
        }
        self.focus_pane(terminal);
        self.paste(terminal, &paths_line(paths));
    }

    /// Uploads finishing: paste each path where its image was pasted. True
    /// when any finished.
    pub(super) fn finish_uploads(&mut self, client: &Client) -> bool {
        let receipts = client
            .with_control(phux_client_runtime::control::ControlPlane::take_file_upload_receipts);
        let finished = !receipts.is_empty();
        for receipt in receipts {
            let Some(at) = self
                .connection
                .uploads
                .iter()
                .position(|(transfer, _, _)| *transfer == receipt.transfer_id)
            else {
                continue;
            };
            let (_, terminal, destination) = self.connection.uploads.remove(at);
            match (receipt.outcome, receipt.path) {
                (FileUploadOutcome::Completed, Some(path)) => {
                    self.end_uploading_notice();
                    let line = format!("{} ", quoted(Path::new(&path)));
                    let sent = match destination {
                        Some(destination) => self.deliver_private_image(&destination, &line),
                        None => self.deliver_paste(&terminal, &line).is_ok(),
                    };
                    if !sent {
                        self.say(
                            NoticeKind::Error,
                            format!("Uploaded to {path}; not pasted."),
                        );
                    }
                }
                _ => self.say(NoticeKind::Error, not_sent(&receipt.message)),
            }
        }
        finished
    }

    /// "Uploading" is over with the last upload. A failure's notice stays.
    fn end_uploading_notice(&mut self) {
        if self.connection.uploads.is_empty() {
            self.dismiss_notices(|notice| notice.kind == NoticeKind::Info);
        }
    }
}

/// Why an image didn't land, in words a person acts on; the server's own
/// when nothing plainer fits.
fn not_sent(why: &str) -> String {
    let plain = if why.contains("quota exhausted") {
        "the upload folder on the host is full. Remove old uploads there and try again."
    } else if why.contains("does not support file upload") {
        "phux on this host is too old to take images. Update phux there."
    } else if why.contains("connection ended") {
        "the connection dropped. Paste it again."
    } else {
        return format!("Image not sent: {why}");
    };
    format!("Image not sent: {plain}")
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;
    use crate::desk::Pending;

    use crate::test_support::window as desk;

    fn on_screen(desk: &mut Desk, terminal: u32) {
        desk.connection.client = Some(Arc::new(phux_client_runtime::Runtime::embedded(
            phux_client_runtime::control::ControlOptions::default(),
        )));
        desk.connection.shown = Some(crate::desk::Shown {
            resource: ResourceId::local(terminal),
            view: phux_client_runtime::ViewId::from_raw(1),
        });
    }

    fn lines() -> ClipboardContent {
        ClipboardContent::new("ls\nrm -rf x\n")
    }

    #[test]
    fn a_paste_goes_to_the_terminal_it_was_asked_for() {
        let mut desk = desk();
        on_screen(&mut desk, 2);
        let server = desk.link.server;
        desk.paste_answered(&ResourceId::local(1), server, &lines());
        let Some(Pending::Paste(terminal, _)) = &desk.pending else {
            panic!("a multi-line paste waits");
        };
        assert_eq!(terminal, &ResourceId::local(1));
    }

    #[test]
    fn a_paste_never_follows_the_window_to_another_server() {
        let mut desk = desk();
        on_screen(&mut desk, 1);
        let server = desk.link.server;
        desk.left_server();
        desk.paste_answered(&ResourceId::local(1), server, &lines());
        assert_eq!(desk.pending, None);
        assert!(desk.notice.is_some(), "the person hears why");
    }

    #[test]
    fn a_paste_never_replaces_a_held_question() {
        let mut desk = desk();
        on_screen(&mut desk, 1);
        let held = Pending::Close(ResourceId::local(1));
        desk.pending = Some(held.clone());
        let server = desk.link.server;
        desk.paste_answered(&ResourceId::local(1), server, &lines());
        assert_eq!(desk.pending, Some(held.clone()));
        desk.drop_files(&ResourceId::local(1), &[PathBuf::from("/a\nb")]);
        assert_eq!(desk.pending, Some(held));
    }

    #[test]
    fn a_paste_reply_stops_at_a_sheet_opened_since() {
        let mut desk = desk();
        on_screen(&mut desk, 1);
        desk.settings_open = true;
        let server = desk.link.server;
        desk.paste_answered(&ResourceId::local(1), server, &lines());
        assert_eq!(desk.pending, None);
        assert!(desk.notice.is_some());
    }

    #[test]
    fn a_paste_reply_stops_when_find_takes_the_keyboard() {
        let mut desk = desk();
        on_screen(&mut desk, 1);
        let server = desk.link.server;
        desk.connection.find_query = rune::TextEdit::new("find sentinel");
        desk.connection.find_query.focused = true;
        desk.paste_answered(&ResourceId::local(1), server, &lines());
        assert_eq!(desk.pending, None, "no terminal paste confirmation");
        assert_eq!(desk.connection.find_query.text, "find sentinel");
        assert!(desk.notice.is_some(), "the delayed paste was refused");
    }

    #[test]
    fn uploading_stays_until_the_last_upload_ends() {
        let mut desk = desk();
        desk.connection
            .uploads
            .push((2, ResourceId::local(1), None));
        desk.say(NoticeKind::Info, "Uploading image…");
        desk.end_uploading_notice();
        assert!(desk.notice.is_some(), "one is still on its way");
        desk.connection.uploads.clear();
        desk.end_uploading_notice();
        assert!(desk.notice.is_none());
    }

    #[test]
    fn a_success_leaves_a_failure_showing() {
        let mut desk = desk();
        desk.say(NoticeKind::Error, not_sent("file upload quota exhausted"));
        desk.end_uploading_notice();
        assert!(desk.notice.is_some());
    }

    #[test]
    fn a_notice_asks_for_the_poll_that_times_it() {
        let wakes = Arc::new(AtomicU32::new(0));
        let counted = wakes.clone();
        let mut desk = desk();
        desk.waker = Some(Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        }));
        desk.say(NoticeKind::Error, "Rename failed. Try again.");
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn anything_a_shell_reads_is_quoted() {
        assert_eq!(quoted(Path::new("/tmp/my file")), "'/tmp/my file'");
        assert_eq!(quoted(Path::new("/tmp/$(x)")), "'/tmp/$(x)'");
        assert_eq!(quoted(Path::new("it's")), r"'it'\''s'");
    }

    #[test]
    fn several_paths_make_one_line() {
        let paths = [PathBuf::from("/a"), PathBuf::from("/b c")];
        assert_eq!(paths_line(&paths), "/a '/b c'");
    }

    #[test]
    fn a_queued_paste_cannot_cross_runtime_replacement_with_the_same_numeric_pane() {
        let (client, mut rt) = crate::test_support::input_fixture();
        let board = rune::clipboard::memory();
        board.set_text("first\nsecond");
        rt.use_clipboard(&board);
        rt.frame(0.0);
        rt.update(|desk, tx| {
            desk.paste_clipboard(tx);
            desk.replace_connection(crate::desk::link::Replacement::Retry);
            desk.connection.client = Some(client.clone());
            desk.connection.shown = Some(crate::desk::Shown {
                resource: ResourceId::local(1),
                view: client
                    .create_view(
                        &client
                            .view_source(&ResourceId::local(1), Some(&[1; 16]), 1)
                            .unwrap(),
                    )
                    .ok(),
            });
        });
        rt.frame(0.1);
        assert!(
            rt.state.pending.is_none(),
            "old clipboard text has no authority in the new namespace"
        );
    }
}

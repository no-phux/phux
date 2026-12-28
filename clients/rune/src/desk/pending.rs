//! [`Pending`]: the question the confirm bar holds.

use phux_protocol::ids::{ResourceId, SessionKey};
use rune::Tx;

use super::{Desk, NoticeKind, resources};

/// What waits on the user's Return or Escape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pending {
    /// Explicit consent to start a supervised read-only mirror producer.
    Mirror(resources::Source, String),
    /// A line-breaking paste, and the terminal it was meant for.
    Paste(ResourceId, String),
    /// The same over protocol 2, and the program it was meant for.
    #[cfg(feature = "line2")]
    PasteInto(crate::server::given::Place, String),
    /// A draft containing line breaks that may execute as separate commands.
    SendDraft(super::phone::composer::Owner),
    /// Closing a terminal that is running a command.
    Close(ResourceId),
    /// Closing every terminal of a tab.
    CloseTab(Vec<ResourceId>),
    /// Closing several whole tabs at once (Close Other Tabs, Close Tabs to
    /// the Right): each tab's terminals, each tab kept for its reopen grace.
    CloseTabs(Vec<Vec<ResourceId>>),
    /// Closing the other panes of a tab (Close Other Panes).
    ClosePanes(Vec<ResourceId>),
    /// Ending a session and everything in it.
    CloseSession(SessionKey, String),
    /// A program's clipboard read (OSC 52).
    ClipboardRead(ResourceId, phux_client_core::engine::ClipboardSelection),
    /// A pane's request to open a link here.
    OpenUrl(Box<super::open_url::Asked>),
    /// A link in a text that anybody may have written.
    #[cfg(feature = "line2")]
    Visit(phux_config::open_url::WebLink),
    /// A `phux://folder` link: a new shell in that folder.
    Folder(std::path::PathBuf),
    /// A program's clipboard write (OSC 52) and the text it would set.
    ClipboardWrite(ResourceId, String),
    /// A pane's request to sign with a forwarded ssh key, in words. The
    /// question itself is the connection's.
    SshSign(String),
}

impl Desk {
    /// Drop the question without replying: its terminal and request ids
    /// belong to the transport that went away.
    pub(super) fn retire_pending(&mut self) -> bool {
        self.pending.take().is_some()
    }

    /// Input can arrive before the window processes a reconnect observation.
    pub(super) fn retire_unobserved_pending(&mut self) -> bool {
        if self.pending.is_none() {
            return false;
        }
        let stale = self
            .connection
            .client
            .as_ref()
            .is_some_and(|client| client.connection_epoch() != self.connection.epoch);
        stale && self.retire_pending()
    }

    /// The confirm bar's button can reach the clipboard and browser.
    pub fn confirm_pending_tx(&mut self, tx: &mut Tx) {
        if self.retire_unobserved_pending() {
            return;
        }
        #[cfg(feature = "line2")]
        if let Some(Pending::Visit(link)) = &self.pending {
            let link = link.clone();
            self.pending = None;
            return self.visit(&link, tx);
        }
        match self.pending {
            Some(Pending::ClipboardRead(..) | Pending::ClipboardWrite(..)) => {
                self.accept_clipboard(false, tx);
            }
            Some(Pending::OpenUrl(_)) => self.accept_open_url(tx),
            Some(Pending::SshSign(_)) => {
                self.answer_agent_question(true);
            }
            _ => self.confirm_pending(),
        }
    }

    /// The confirm bar's keys. True when `event` answered it.
    pub(super) fn confirm_key(&mut self, event: &rune::KeyEvent) -> bool {
        // A link can arrive while the person types, so Return declines it.
        let link = matches!(self.pending, Some(Pending::Folder(_)));
        match &event.key {
            rune::Key::Text(text) if link && text.eq_ignore_ascii_case("o") => {
                self.confirm_pending();
            }
            rune::Key::Enter if !link => self.confirm_pending(),
            rune::Key::Enter | rune::Key::Escape => self.pending = None,
            _ => return false,
        }
        true
    }

    pub fn confirm_pending(&mut self) {
        if self.retire_unobserved_pending() {
            return;
        }
        match self.pending.take() {
            Some(Pending::Mirror(source, target)) => self.start_mirror(source, &target),
            Some(Pending::Paste(terminal, text)) => self.send_paste(&terminal, &text),
            #[cfg(feature = "line2")]
            Some(Pending::PasteInto(place, text)) => self.send_paste_into(place, &text),
            Some(Pending::SendDraft(owner)) => self.confirm_composer(&owner),
            // Answered through `confirm_pending_tx`, which can reach the
            // clipboard and the browser.
            Some(
                Pending::ClipboardRead(..)
                | Pending::ClipboardWrite(..)
                | Pending::OpenUrl(_)
                | Pending::SshSign(_),
            )
            | None => {}
            #[cfg(feature = "line2")]
            Some(Pending::Visit(_)) => {}
            Some(Pending::Folder(folder)) => self.terminal_at_folder(&folder),
            Some(Pending::Close(terminal)) => self.close_now(&terminal),
            Some(Pending::CloseTab(terminals)) => {
                let terminals = terminals
                    .into_iter()
                    .filter(|id| !self.is_document(id))
                    .collect();
                self.retire_terminals(terminals);
            }
            Some(Pending::CloseTabs(tabs)) => self.retire_tabs(tabs),
            Some(Pending::ClosePanes(panes)) => {
                self.retire_terminals(panes);
            }
            Some(Pending::CloseSession(key, _)) => {
                if !self.hold_session(key)
                    && let Some(client) = self.connection.client.clone()
                    && let Err(error) = self.ask_to_end(&client, key)
                {
                    self.say(NoticeKind::Error, format!("Session not closed: {error}"));
                }
            }
        }
    }

    pub fn cancel_pending(&mut self) {
        self.decline_open_url();
        self.decline_clipboard_read();
        self.pending = None;
        self.cancel_raw_relaunch();
    }
}

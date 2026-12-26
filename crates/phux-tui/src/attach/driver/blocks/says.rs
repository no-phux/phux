//! What a program wants from the person's own terminal: the clipboard, and a
//! notification.
//!
//! A write to the clipboard (OSC 52) is in what the program puts out, and is
//! found there. Only the block that has the keyboard here gets it. A picture
//! never writes it: a program's old writes are not in one, and nothing listens
//! before it is all here. A notification comes as an event of the block.
//!
//! A program that asks to read the clipboard (OSC 52 with `?`) gets no answer,
//! whatever `defaults.clipboard-read` says. That is on purpose: 1.x answers
//! with an input of its own that the server audits, and protocol 2 has none
//! yet. Its bytes must never go in as if they were typed.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{self, Write as _};
use std::rc::Rc;
use std::time::Duration;

use libghostty_vt::Terminal;
use phux_client_core::blocks::title;
use phux_client_core::engine::ClipboardText;
use phux_client_core::engine::ghostty::clipboard_text;
use phux_config::{ClipboardWrite, NotificationsCfg, NotifyMode};
use phux_core::block::BlockKey;
use phux_protocol::ids::StreamId;
use phux_protocol::input::focus::FocusEvent;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::server::EventSent;
use phux_protocol::v2::terminal::{NOTIFY, NOTIFY_BODY, Notify};
use phux_protocol::v2::{self as wire, Change};
use tokio::time::Instant;

use super::change::{About, plain};
use super::face::{Face, Fault};
use super::pane::View;
use crate::attach::copy::write_host_clipboard;
use crate::attach::notify::Note;
use crate::attach::notify::deliver::{self, Delivery, HostEnv};
use crate::render::overlay::ConfirmOverlay;
use crate::settings::TuiSettings;

/// How often one block notifies at most, as in 1.x.
const EVERY: Duration = Duration::from_secs(10);

/// What a program put on the clipboard and nobody took yet.
#[derive(Debug, Default)]
pub(super) struct Copied(Rc<RefCell<Option<ClipboardText>>>);

impl Copied {
    /// From now on, hear what is written to the clipboard in `terminal`.
    pub(super) fn listen(&self, terminal: &mut Terminal<'static>) {
        let copied = Rc::clone(&self.0);
        let heard = phux_vt::effects::update(terminal, |on| {
            on.clipboard_write = Some(Box::new(move |write| {
                if let Some(text) = clipboard_text(&write) {
                    copied.replace(Some(ClipboardText(text)));
                }
                write.reply(Ok(())).finish()
            }));
        });
        if let Err(why) = heard {
            tracing::warn!(%why, "what a program copies is not heard");
        }
    }

    pub(super) fn take(&self) -> Option<ClipboardText> {
        self.0.take()
    }
}

/// What the server was told is on screen: the client and the server, the
/// block with the keyboard, and all of them.
type Shown = (u32, phux_core::InstanceId, Option<BlockKey>, Vec<BlockKey>);

/// What the person wants of it, and what they were given.
pub(super) struct Says {
    clipboard: ClipboardWrite,
    notifications: NotificationsCfg,
    host: HostEnv,
    /// Whether the person's terminal has the keyboard. One that never says so
    /// has it.
    has_focus: bool,
    noted: BTreeMap<BlockKey, Instant>,
    notes: u32,
    shown: Option<Shown>,
    /// The newest copy that the person is to be asked about, and whose it is.
    waits: Option<(String, ClipboardText)>,
}

impl Says {
    pub(super) fn new(settings: &TuiSettings) -> Self {
        Self {
            clipboard: settings.clipboard_write,
            notifications: settings.notifications,
            host: HostEnv::detect(),
            has_focus: true,
            noted: BTreeMap::new(),
            notes: 0,
            shown: None,
            waits: None,
        }
    }

    /// The person wants none of it.
    pub(super) fn denied(&mut self) {
        self.waits = None;
    }

    pub(super) const fn focus(&mut self, focus: FocusEvent) {
        self.has_focus = matches!(focus, FocusEvent::Gained);
    }

    /// Whether a block may notify now. It counts as done.
    fn may_note(&mut self, block: BlockKey, is_drawn: bool, now: Instant) -> bool {
        let looks = self.notifications.suppress_focused && is_drawn && self.has_focus;
        if looks || self.notifications.mode == NotifyMode::Off {
            return false;
        }
        self.noted.retain(|_, at| now < *at + EVERY);
        if self.noted.contains_key(&block) {
            return false;
        }
        self.noted.insert(block, now);
        true
    }
}

impl Face {
    /// Do what the program of a view wrote to the clipboard.
    pub(super) fn program_copied(&mut self, on: StreamId) -> Result<(), Fault> {
        if self.only_looks {
            return Ok(());
        }
        let mut panes = self.panes.iter_mut();
        let of =
            panes.find(|(_, pane)| matches!(pane.view, View::Open { stream, .. } if stream == on));
        let Some((key, pane)) = of else {
            return Ok(());
        };
        let Some(text) = pane.copied() else {
            return Ok(());
        };
        if self.focus != Some(*key) {
            tracing::debug!(block = %key, "a write to the clipboard from a block without the keyboard");
            return Ok(());
        }
        match self.person.says.clipboard {
            ClipboardWrite::Allow => {
                write_host_clipboard(&mut io::stdout().lock(), &text.0)?;
            }
            ClipboardWrite::Ask => {
                let view = self.link.mirror().view();
                let whose = view.map(|view| plain(&title(view, *key)));
                let whose = whose.unwrap_or_else(|| "A program".to_owned());
                self.person.says.waits = Some((whose, text));
            }
            ClipboardWrite::Deny => {
                tracing::info!(block = %key, bytes = text.0.len(), "a write to the clipboard was refused");
                if !std::mem::replace(&mut pane.was_refused, true) {
                    self.say(
                        "A program's copy did not reach the clipboard: \
                         defaults.clipboard-write is deny."
                            .to_owned(),
                    );
                }
            }
        }
        Ok(())
    }

    /// Ask about a copy that waits for that, once the person's keys are for
    /// nothing else.
    pub(super) fn ask_to_copy(&mut self) {
        let is_busy = self.dialog.overlays.is_active()
            || self.copying.is_some()
            || self.sessions.is_going()
            || self.person.keys.is_pending();
        if is_busy {
            return;
        }
        if let Some((whose, text)) = self.person.says.waits.take() {
            let dialog = ConfirmOverlay::clipboard(&whose, text, &self.person.theme);
            self.dialog.about = Some(About::Copy);
            self.dialog.overlays.push(Box::new(dialog));
            self.redraw_all();
        }
    }

    /// Something happened on the server. The records know of it already.
    pub(super) fn told(&mut self, sent: &EventSent) -> Result<(), Fault> {
        if self.only_looks {
            return Ok(());
        }
        let Some(Change::Custom { block, name }) = sent.event.change.known() else {
            return Ok(());
        };
        let body = sent
            .body
            .as_ref()
            .filter(|body| body.format.as_str() == NOTIFY_BODY);
        let Some(body) = body.filter(|_| name == NOTIFY) else {
            return Ok(());
        };
        let key = BlockKey::from_bytes(*block.as_bytes());
        let view = self.link.mirror().view();
        let session = view.filter(|view| view.block(key).is_some());
        let session = session.map(|view| view.session().name.clone());
        // A block of another session is that one's to tell of.
        let (Some(session), Ok(notify)) = (session, serde_json::from_slice::<Notify>(&body.bytes))
        else {
            return Ok(());
        };
        let is_drawn = self.panes.contains_key(&key);
        let says = &mut self.person.says;
        if !says.may_note(key, is_drawn, Instant::now()) {
            return Ok(());
        }
        says.notes = says.notes.wrapping_add(1);
        let note = Note {
            title: notify.title,
            body: notify.body.unwrap_or(session),
        };
        match deliver::plan(&note, says.notifications, says.host, says.notes) {
            Some(Delivery::Terminal(bytes)) => {
                let mut host = io::stdout().lock();
                host.write_all(&bytes)?;
                host.flush()?;
            }
            Some(Delivery::System(argv)) => deliver::spawn_system(&argv),
            None => {}
        }
        Ok(())
    }

    /// Say which blocks are on screen, when they are others than before. What
    /// happens in them is seen then.
    pub(super) async fn show(&mut self) -> Result<(), Fault> {
        let view = self.link.mirror().view();
        let Some(view) = view.filter(|_| self.away.is_none() && !self.only_looks) else {
            return Ok(());
        };
        let drawn: Vec<_> = self.panes.keys().copied().collect();
        let shown = (self.link.client(), view.server(), self.focus, drawn);
        if self.person.says.shown.as_ref() == Some(&shown) {
            return Ok(());
        }
        let key = |key: BlockKey| wire::BlockKey::from_bytes(*key.as_bytes());
        let session = wire::SessionKey::from_bytes(*view.session().key.as_bytes());
        let tab = self.focus.and_then(|focus| view.tab_of(focus));
        let tab = tab.map(|tab| wire::TabKey::from_bytes(*tab.as_bytes()));
        let showing = ask::Showing {
            session: Some(session),
            tab,
            block: self.focus.map(key),
            zoomed: None,
            visible: Some(shown.3.iter().copied().map(key).collect()),
        };
        self.person.says.shown = Some(shown);
        Ok(self.link.send(showing).await?)
    }
}

#[cfg(test)]
mod tests {
    use libghostty_vt::Terminal;
    use phux_config::Config;
    use phux_core::block::BlockKey;
    use phux_protocol::input::focus::FocusEvent;
    use tokio::time::Instant;

    use super::{Copied, EVERY, Says};
    use crate::attach::outcome::AttachError;
    use crate::settings::TuiSettings;

    #[test]
    fn the_last_copy_counts_and_reading_gets_no_answer() -> Result<(), AttachError> {
        let mut terminal = Terminal::new(20, 4)?;
        let copied = Copied::default();
        terminal.vt_write(b"\x1b]52;c;b2xk\x07");
        copied.listen(&mut terminal);
        assert_eq!(copied.take(), None);
        terminal.vt_write(b"\x1b]52;c;b25l\x07\x1b]52;c;dH");
        terminal.vt_write(b"dv\x07\x1b]52;c;?\x07");
        assert_eq!(copied.take().map(|text| text.0), Some("two".to_owned()));
        assert_eq!(copied.take(), None);
        // Emptying it is not a copy.
        terminal.vt_write(b"\x1b]52;c;\x07");
        assert_eq!(copied.take(), None);
        Ok(())
    }

    #[test]
    fn a_block_notifies_when_nobody_looks_and_not_all_the_time() {
        let mut says = Says::new(&TuiSettings::tolerant_from(&Config::default()));
        let [one, two] = [1, 2].map(|n| BlockKey::from_bytes([n; 16]));
        let now = Instant::now();
        assert!(!says.may_note(one, true, now));
        assert!(says.may_note(one, false, now));
        assert!(!says.may_note(one, false, now));
        assert!(says.may_note(two, false, now));
        assert!(says.may_note(one, false, now + EVERY));
        // The person is in another window.
        says.focus(FocusEvent::Lost);
        assert!(says.may_note(two, true, now + EVERY));
    }
}

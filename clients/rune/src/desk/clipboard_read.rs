//! OSC 52 clipboard reads (`docs/program-sequences.md#clipboard-osc-52`).
//!
//! `defaults.clipboard-read` in `config.toml` decides for this window:
//! `deny` (the default) drops every read, `allow` answers with this
//! machine's clipboard, `ask` holds the read as a question (Return allows
//! once, A allows that terminal until the window closes or reconnects, Escape
//! denies; allowing waits out [`PROMPT_ARMING`]). Only the terminal with the keyboard, in a focused window, may
//! read, and one terminal asks at most once per [`PROMPT_COOLDOWN`]. This
//! machine has no primary selection, so a read of `p` is never answered.
//! A pane's `phux clipboard paste` is the same read, told why when refused.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use phux_client_core::engine::ClipboardSelection;
use phux_config_core::ClipboardRead;
use phux_protocol::clipboard::ClipboardRefusal;
use phux_protocol::ids::ResourceId;
use rune::{Key, KeyEvent, Tx};

use super::{Desk, Pending};

/// The shortest time between two questions from one terminal.
pub(super) const PROMPT_COOLDOWN: Duration = Duration::from_secs(3);

/// How long a new question ignores the keys that allow, so a word being
/// typed or a Return already on its way can't answer a read nobody saw.
pub(super) const PROMPT_ARMING: Duration = Duration::from_millis(500);

/// This window's grants and recent questions.
#[derive(Default, Debug)]
pub(super) struct ClipboardReads {
    /// `defaults.clipboard-read`, read from `config.toml` at the first read.
    policy: Option<ClipboardRead>,
    /// Terminals allowed on this transport epoch.
    granted: HashSet<ResourceId>,
    /// When each terminal last asked.
    asked: HashMap<ResourceId, Instant>,
}

impl ClipboardReads {
    /// Both maps name terminals in the old transport's numeric namespace.
    pub(super) fn retire_terminals(&mut self) {
        self.granted.clear();
        self.asked.clear();
    }

    /// A window that applies `policy`, for tests.
    #[cfg(test)]
    pub(super) fn with_policy(policy: ClipboardRead) -> Self {
        Self {
            policy: Some(policy),
            ..Self::default()
        }
    }
}

/// `config.toml`'s `defaults.clipboard-read`; `deny` when the file does not
/// load. Tests never read the real file.
fn file_policy() -> ClipboardRead {
    if cfg!(test) {
        return ClipboardRead::Deny;
    }
    phux_config_core::loader::load_client().map_or_default(|config| config.defaults.clipboard_read)
}

impl Desk {
    /// A program in `terminal` asked to read `selection`. True when the
    /// window changed (a question went up).
    pub(super) fn clipboard_read(
        &mut self,
        terminal: ResourceId,
        selection: ClipboardSelection,
        tx: &mut Tx,
    ) -> bool {
        if !self.terminal_has_keyboard(&terminal) || selection != ClipboardSelection::Clipboard {
            self.refuse_clipboard_read(&terminal, ClipboardRefusal::Unavailable);
            return false;
        }
        let reads = &mut self.connection.resources.clipboard_reads;
        let policy = *reads.policy.get_or_insert_with(file_policy);
        let allowed = policy == ClipboardRead::Allow
            || (policy == ClipboardRead::Ask && reads.granted.contains(&terminal));
        if allowed {
            self.answer_clipboard_read(terminal, selection, tx);
            return false;
        }
        let now = Instant::now();
        let recently = reads
            .asked
            .get(&terminal)
            .is_some_and(|at| now.duration_since(*at) < PROMPT_COOLDOWN);
        if policy != ClipboardRead::Ask || recently || self.pending.is_some() {
            let reason = if policy == ClipboardRead::Deny {
                ClipboardRefusal::Disabled
            } else {
                ClipboardRefusal::Unavailable
            };
            self.refuse_clipboard_read(&terminal, reason);
            return false;
        }
        reads.asked.insert(terminal.clone(), now);
        self.pending = Some(Pending::ClipboardRead(terminal, selection));
        true
    }

    /// Return allows once, Escape denies, and A grants only clipboard reads.
    /// `None` lets the confirm bar dispatch a different kind of request.
    pub(super) fn clipboard_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> Option<bool> {
        let resources = &self.connection.resources;
        let (asked, read) = match self.pending.as_ref()? {
            Pending::ClipboardRead(terminal, _) => {
                (resources.clipboard_reads.asked.get(terminal), true)
            }
            Pending::ClipboardWrite(..) => (resources.clipboard_writes.asked.as_ref(), false),
            _ => return None,
        };
        let armed = asked.is_none_or(|at| at.elapsed() >= PROMPT_ARMING);
        match &event.key {
            Key::Escape => {
                self.decline_clipboard_read();
                self.pending = None;
            }
            Key::Enter if armed => self.accept_clipboard(false, tx),
            Key::Text(a) if read && armed && a.eq_ignore_ascii_case("a") => {
                self.accept_clipboard(true, tx);
            }
            _ => return Some(false),
        }
        Some(true)
    }

    /// Called only for a held OSC 52 request, from its key or confirm button.
    pub(super) fn accept_clipboard(&mut self, for_terminal: bool, tx: &mut Tx) {
        match self.pending.take() {
            Some(Pending::ClipboardRead(terminal, selection)) => {
                if for_terminal {
                    self.connection
                        .resources
                        .clipboard_reads
                        .granted
                        .insert(terminal.clone());
                }
                self.answer_clipboard_read(terminal, selection, tx);
            }
            Some(Pending::ClipboardWrite(_, text)) => tx.copy(text),
            other => self.pending = other,
        }
    }

    /// Escape or cancel on a held read.
    pub(super) fn decline_clipboard_read(&mut self) {
        let held = self
            .pending
            .take_if(|pending| matches!(pending, Pending::ClipboardRead(..)));
        if let Some(Pending::ClipboardRead(terminal, _)) = held {
            self.refuse_clipboard_read(&terminal, ClipboardRefusal::Declined);
        }
    }

    /// Tell a `phux clipboard paste` waiting on `terminal` why it gets
    /// nothing; a program's own read just goes unanswered.
    fn refuse_clipboard_read(&self, terminal: &ResourceId, reason: ClipboardRefusal) {
        if let Some(client) = &self.connection.client {
            client.with_control(|control| control.refuse_clipboard_read(terminal, reason));
        }
    }

    /// Read this machine's clipboard and send it to `terminal`, if it still
    /// has the keyboard when the clipboard answers.
    fn answer_clipboard_read(
        &self,
        terminal: ResourceId,
        selection: ClipboardSelection,
        tx: &mut Tx,
    ) {
        let fence = self.connection.callback_fence();
        let epoch = self.connection.view_epoch;
        tx.read_clipboard(move |desk: &mut Self, content, _| {
            if !fence
                .as_ref()
                .is_some_and(|fence| fence.is_current(&desk.connection))
            {
                return;
            }
            if !desk.terminal_has_keyboard(&terminal) {
                desk.refuse_clipboard_read(&terminal, ClipboardRefusal::Unavailable);
                return;
            }
            if let Some(client) = &desk.connection.client {
                client.with_control(|control| {
                    if control.connection_epoch() == epoch {
                        control.send_clipboard_reply(
                            &terminal,
                            selection,
                            content.text().to_owned(),
                        );
                    }
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use rune::{Key, Runtime};

    use super::*;

    const C: ClipboardSelection = ClipboardSelection::Clipboard;

    fn id(n: u32) -> ResourceId {
        ResourceId::local(n)
    }

    /// A window showing terminal 1, applying `policy`.
    fn window(policy: ClipboardRead) -> Runtime<Desk> {
        let mut desk = crate::test_support::window();
        desk.connection.resources.clipboard_reads = ClipboardReads::with_policy(policy);
        desk.connection.shown = Some(crate::desk::Shown {
            resource: id(1),
            view: phux_client_runtime::ViewId::from_raw(1),
        });
        desk.focused = true;
        crate::test_support::app(desk, (800.0, 600.0), 1.0)
    }

    #[test]
    fn deny_a_background_terminal_a_hidden_window_and_primary_never_ask() {
        let mut rt = window(ClipboardRead::Ask);
        rt.update(|d, tx| {
            assert!(
                !d.clipboard_read(id(2), C, tx),
                "not the terminal on screen"
            );
            assert!(!d.clipboard_read(id(1), ClipboardSelection::Primary, tx));
            d.focused = false;
            assert!(!d.clipboard_read(id(1), C, tx), "window in the background");
        });
        assert_eq!(rt.state.pending, None);
        let mut rt = window(ClipboardRead::Deny);
        rt.update(|d, tx| assert!(!d.clipboard_read(id(1), C, tx)));
        assert_eq!(rt.state.pending, None);
    }

    #[test]
    fn ask_holds_the_read_and_a_terminal_asks_once_per_cooldown() {
        let mut rt = window(ClipboardRead::Ask);
        rt.update(|d, tx| assert!(d.clipboard_read(id(1), C, tx)));
        assert_eq!(rt.state.pending, Some(Pending::ClipboardRead(id(1), C)));
        rt.update(|d, tx| {
            let escape = crate::keys::plain(Key::Escape);
            assert_eq!(d.clipboard_key(&escape, tx), Some(true));
            assert_eq!(d.pending, None, "denied");
            assert!(!d.clipboard_read(id(1), C, tx), "asked a moment ago");
        });
        assert_eq!(rt.state.pending, None);
    }

    #[test]
    fn a_allows_the_terminal_from_then_on() {
        let mut rt = window(ClipboardRead::Ask);
        rt.update(|d, tx| {
            assert!(d.clipboard_read(id(1), C, tx));
            let a = crate::keys::plain(Key::Text("a".into()));
            let enter = crate::keys::plain(Key::Enter);
            // Typed straight after it appears, a key that allows does nothing.
            assert_eq!(d.clipboard_key(&a, tx), Some(false));
            assert_eq!(d.clipboard_key(&enter, tx), Some(false));
            assert!(d.pending.is_some(), "still asking");
            let asked = d
                .connection
                .resources
                .clipboard_reads
                .asked
                .get_mut(&id(1))
                .unwrap();
            *asked -= PROMPT_ARMING;
            assert_eq!(d.clipboard_key(&a, tx), Some(true));
            assert_eq!(d.pending, None);
            assert!(!d.clipboard_read(id(1), C, tx), "answered, not asked");
        });
        assert!(
            rt.state
                .connection
                .resources
                .clipboard_reads
                .granted
                .contains(&id(1))
        );
        assert_eq!(rt.state.pending, None);
    }

    /// The refusals of terminal 1's waiting paste sent since the last call.
    fn refusals(desk: &Desk) -> Vec<ClipboardRefusal> {
        use phux_protocol::clipboard::ClipboardOp;
        use phux_protocol::wire::frame::{Command, FrameKind};
        let client = desk.connection.client.as_ref().expect("connected");
        client
            .take_outbound()
            .iter()
            .filter_map(|bytes| match phux_wire_fixtures::decode_one(bytes) {
                FrameKind::Command {
                    command:
                        Command::Clipboard {
                            terminal_id,
                            op: ClipboardOp::Refuse { reason },
                        },
                    ..
                } if terminal_id == id(1) => Some(reason),
                _ => None,
            })
            .collect()
    }

    /// [`window`] on a connection where terminal 1 asked to paste.
    fn pasting(policy: ClipboardRead) -> Runtime<Desk> {
        use phux_protocol::caps::{ServerCapabilities, ServerFeatureExt, ServerFeatureExtSet};
        use phux_protocol::input::focus::FocusEvent;
        use phux_protocol::wire::frame::{AgentEvent, FrameKind};
        let mut rt = window(policy);
        let replies = ServerFeatureExtSet::with(&[ServerFeatureExt::ClipboardRead]);
        let caps = ServerCapabilities::new().with_features_ext(replies);
        let replica = crate::test_support::terminal::Replica::with_capabilities(20, 4, 1, caps);
        replica.client.with_control(|control| {
            control.send_focus(&id(1), FocusEvent::Gained);
            control
                .feed(FrameKind::Event {
                    terminal: Some(id(1)),
                    event: AgentEvent::Clipboard { text: None },
                    stamp: None,
                })
                .unwrap();
        });
        let _ = replica.client.take_outbound();
        rt.state.connection.client = Some(replica.client);
        rt
    }

    #[test]
    fn a_waiting_paste_hears_why_it_was_refused() {
        let mut rt = pasting(ClipboardRead::Deny);
        rt.update(|d, tx| assert!(!d.clipboard_read(id(1), C, tx)));
        assert_eq!(refusals(&rt.state), [ClipboardRefusal::Disabled]);

        let mut rt = pasting(ClipboardRead::Ask);
        rt.update(|d, tx| {
            assert!(d.clipboard_read(id(1), C, tx));
            assert_eq!(
                d.clipboard_key(&crate::keys::plain(Key::Escape), tx),
                Some(true)
            );
        });
        assert_eq!(refusals(&rt.state), [ClipboardRefusal::Declined]);
    }

    #[test]
    fn reconnect_retires_grants_and_cooldowns_but_keeps_the_ask_policy() {
        use phux_client_runtime::control::ControlPlane;

        let mut rt = window(ClipboardRead::Ask);
        let client = phux_client_runtime::Runtime::embedded(
            phux_client_runtime::control::ControlOptions::default(),
        );
        let reads = &mut rt.state.connection.resources.clipboard_reads;
        reads.granted.insert(id(1));
        reads.asked.insert(id(1), Instant::now());
        client.with_control(ControlPlane::connection_opened);
        rt.state
            .follow_connection(&client, &mut client.take_activity());
        let reads = &rt.state.connection.resources.clipboard_reads;
        assert!(reads.granted.is_empty() && reads.asked.is_empty());
        assert_eq!(reads.policy, Some(ClipboardRead::Ask));
    }
}

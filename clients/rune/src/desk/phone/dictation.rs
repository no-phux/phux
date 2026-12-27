//! Words the native host heard for one session (the iOS Action Button's
//! "Dictate to Phux"): shown in that session, then sent as the composer
//! sends, one acknowledged paste and Enter. The session may not be on
//! screen yet, or the computer not attached, so the words wait until it is.
//! They are never typed into whatever else happens to be showing.
use phux_protocol::text::quoted;
use rune::TextEdit;

use super::super::{Desk, NoticeKind};
use super::wait::{Over, Wait};

#[derive(Debug, Clone)]
pub struct Dictation {
    session: String,
    text: String,
    pub(super) wait: Wait,
    /// The session has been asked to show.
    shown: bool,
}

impl Desk {
    /// Send `text` to session `session`'s focused terminal once it shows, after
    /// what was dictated before.
    pub fn dictate(&mut self, session: &str, text: &str) {
        let (session, text) = (session.trim(), text.trim());
        if session.is_empty() || text.is_empty() {
            return;
        }
        let wait = self.new_wait();
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        phone.dictations.push_back(Dictation {
            session: session.to_owned(),
            text: text.to_owned(),
            wait,
            shown: false,
        });
        self.follow_dictation();
    }

    /// Move waiting words on: a new agent, or a session's dictation. True
    /// while either still waits.
    pub(in crate::desk) fn follow_dictation(&mut self) -> bool {
        self.follow_agent() | self.follow_words()
    }

    /// Show the dictation's session, then send. True while it still waits.
    fn follow_words(&mut self) -> bool {
        let Some(mut dictation) = self.phone.as_mut().and_then(|p| p.dictations.pop_front()) else {
            return false;
        };
        let waits = match self.wait_over(&mut dictation.wait) {
            Some(over) => self.dictation_not_sent(&over, dictation),
            None => self.dictation_step(dictation),
        };
        let Some(phone) = self.phone.as_mut() else {
            return false;
        };
        if let Some(waiting) = waits {
            phone.dictations.push_front(waiting);
        }
        !phone.dictations.is_empty()
    }

    /// One step: `Some` to keep waiting.
    fn dictation_step(&mut self, mut dictation: Dictation) -> Option<Dictation> {
        #[cfg(feature = "line2")]
        if self.shows_two() {
            return self.dictation_step_on_two(dictation);
        }
        let Some(topology) = self.connection.topology.as_ref() else {
            return Some(dictation);
        };
        if !topology
            .sessions
            .iter()
            .any(|s| s.name == dictation.session)
        {
            return self.no_session_for(&dictation);
        }
        let showing = self.connection.shown.as_ref().is_some_and(|shown| {
            topology
                .pane(&shown.resource)
                .is_some_and(|p| p.session_name == dictation.session)
        });
        if !dictation.shown {
            dictation.shown = true;
            self.uncover();
            if !showing {
                self.show_session(&dictation.session);
            }
        }
        if !showing {
            return Some(dictation);
        }
        let Some(owner) = self.composer_owner() else {
            return Some(dictation);
        };
        let ready = self.connection.client.as_ref().is_some_and(|client| {
            let is_ready = |terminal| client.with_control(|control| control.input_ready(terminal));
            owner.terminal().is_some_and(is_ready)
        });
        if !ready {
            return Some(dictation);
        }
        self.deliver_dictation(&owner, &dictation.text);
        None
    }

    fn dictation_not_sent(&mut self, why: &Over, dictation: Dictation) -> Option<Dictation> {
        let why = match why {
            Over::Late => {
                let session = quoted(&dictation.session);
                format!("session {session} didn't take it in time")
            }
            Over::Left(computer) => format!("you left {computer} meanwhile"),
        };
        let text = format!("Dictation not sent: {why}. It said: {}", dictation.text);
        self.keep_words(&text, dictation.text);
        None
    }

    fn no_session_for(&mut self, dictation: &Dictation) -> Option<Dictation> {
        let why = format!(
            "Dictation not sent: there is no session {}. Make one, or name another for the \
             Action Button in Shortcuts. It said: {}",
            quoted(&dictation.session),
            dictation.text
        );
        self.keep_words(&why, dictation.text.clone());
        None
    }

    /// Close the pages the phone puts over its terminal; the words are for it.
    fn uncover(&mut self) {
        self.close_inbox();
        self.close_phone_navigation();
        self.close_settings();
    }

    /// The same over protocol 2: into the block that this person looked at
    /// last in that session.
    #[cfg(feature = "line2")]
    fn dictation_step_on_two(&mut self, mut dictation: Dictation) -> Option<Dictation> {
        // Its session is one of the computer that this phone is paired with. A
        // linked one may have another of that name.
        if dictation.shown && self.shows_linked() {
            let paired = self.machines.label().to_owned();
            return self.dictation_not_sent(&Over::Left(paired), dictation);
        }
        self.back_to_paired();
        let two = self.two()?;
        let here = two.session();
        // What it had stays readable while it is away.
        if !two.is_here() || !two.has_list() {
            return Some(dictation);
        }
        let Some(session) = two.session_named(&dictation.session) else {
            return self.no_session_for(&dictation);
        };
        if !dictation.shown {
            dictation.shown = true;
            self.uncover();
            if here != Some(session) {
                self.open_session_of_two(session);
            }
        }
        let shows = self.two().and_then(crate::two::Two::session) == Some(session);
        let Some(owner) = self.composer_owner().filter(|_| shows) else {
            return Some(dictation);
        };
        self.deliver_dictation(&owner, &dictation.text);
        None
    }

    /// Into `owner`'s composer and sent, or added to a draft already there.
    fn deliver_dictation(&mut self, owner: &super::composer::Owner, text: &str) {
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        let draft = phone.composer.draft_entry(owner);
        let focused = draft.edit.focused;
        // A draft of the user's own there is theirs: the words join it, to be
        // read and sent by hand, and are never sent along with it unseen. One
        // still on its way keeps its own text; the words wait as the next.
        let own = draft.edit.text.trim_end();
        let kept = if draft.sending.is_some() {
            Some(text.to_owned())
        } else if own.is_empty() {
            None
        } else {
            Some(format!("{own} {text}"))
        };
        draft.edit = TextEdit::new(kept.as_deref().unwrap_or(text));
        draft.edit.focused = focused;
        if kept.is_some() {
            return self.say(
                NoticeKind::Info,
                "Dictation added to your draft. Send it when it reads right.",
            );
        }
        // Lines after the first would each run: those ask first, as typed ones do.
        self.submit_composer(owner, !text.contains(['\n', '\r']));
    }
}

//! Phone drafts belong to one server incarnation and one terminal. Enter
//! edits the draft; only Send submits it, as one acknowledged paste + Enter.
//! A Send during a redial, or behind an unresolved delivery, keeps the draft
//! and its last settlement instead of inventing a new submission.
use std::collections::HashMap;

use phux_client_runtime::control::DeliveryOutcome;
use phux_protocol::ids::ResourceId;
use rune::{TextEdit, Tx};

use super::super::{Desk, NoticeKind, Pending};

pub(crate) const FIELD: &str = "phone-composer-field";

enum SendAdmission {
    Accepted {
        delivery: u64,
        ready_before_submit: bool,
    },
    ConnectionChanged,
    CheckPane,
}

/// What a draft is for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Owner {
    Terminal {
        namespace: u64,
        server: Vec<u8>,
        terminal: ResourceId,
    },
    /// A block over protocol 2, whichever run of it takes the draft then.
    #[cfg(feature = "line2")]
    Block(phux_protocol::v2::BlockRef),
}

impl Owner {
    pub(crate) fn terminal(&self) -> Option<&ResourceId> {
        self.on_server().map(|(_, terminal)| terminal)
    }

    /// The server of 1.x, and its terminal. `Desk::on_server` is the other one.
    #[cfg_attr(
        not(feature = "line2"),
        expect(
            clippy::unnecessary_wraps,
            reason = "with 2.0 a draft may be for a block"
        )
    )]
    const fn on_server(&self) -> Option<(&Vec<u8>, &ResourceId)> {
        match self {
            Self::Terminal {
                server, terminal, ..
            } => Some((server, terminal)),
            #[cfg(feature = "line2")]
            Self::Block(_) => None,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Draft {
    pub edit: TextEdit,
    pub sending: Option<Submission>,
    /// One payload-free settlement, retained until the next actual submission.
    pub delivery: Option<DeliveryObservation>,
}

#[derive(Clone, Debug)]
pub(crate) struct Submission {
    pub id: u64,
    pub text: String,
    /// Observed immediately before the actual call, not at control queueing.
    /// Engine state can change independently; this does not prove origin.
    pub ready_before_submit: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct DeliveryObservation {
    pub id: u64,
    pub outcome: DeliveryOutcome,
    pub same_text: bool,
    pub composing: bool,
    pub code: Option<u16>,
    pub ready_before_submit: bool,
}

impl Draft {
    pub(crate) fn can_send(&self) -> bool {
        self.sending.is_none() && !self.edit.is_composing() && !self.edit.text.trim().is_empty()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Composer {
    active: Option<Owner>,
    drafts: HashMap<Owner, Draft>,
    /// How many drafts went to computers over protocol 2.
    #[cfg(feature = "line2")]
    pub(super) sent: u64,
}

impl Composer {
    /// Have the field stand for `owner`, with the draft it had.
    #[cfg(feature = "line2")]
    pub(super) fn stand(&mut self, owner: Owner) {
        self.draft_entry(&owner);
        self.active = Some(owner);
    }

    pub(crate) fn draft_mut(&mut self, owner: &Owner) -> Option<&mut Draft> {
        self.drafts.get_mut(owner)
    }

    /// The draft that is being written for `block`. It stays that one while the
    /// person looks at another block.
    #[cfg(feature = "line2")]
    pub(super) fn open_draft_for(
        &mut self,
        block: phux_protocol::v2::BlockRef,
    ) -> Option<&mut Draft> {
        let owner = Owner::Block(block);
        if self.active.as_ref() != Some(&owner) {
            return None;
        }
        self.drafts.get_mut(&owner)
    }

    /// `owner`'s draft, begun empty if it had none.
    pub(crate) fn draft_entry(&mut self, owner: &Owner) -> &mut Draft {
        self.drafts.entry(owner.clone()).or_insert_with(|| Draft {
            edit: TextEdit::new(""),
            sending: None,
            delivery: None,
        })
    }
}

impl Desk {
    pub(crate) fn composer_owner(&self) -> Option<Owner> {
        if self.modal().is_some() {
            return None;
        }
        self.composer_terminal_owner()
    }

    pub(crate) fn composer_terminal_owner(&self) -> Option<Owner> {
        self.native.as_ref()?;
        #[cfg(feature = "line2")]
        if self.shows_server() {
            let is_written_to = self.has_line() || !self.reads_paper();
            let place = self.place_of_server().filter(|_| is_written_to)?;
            return Some(Owner::Block(place.block()));
        }
        let shown = self.connection.shown.as_ref()?;
        if shown.view.is_none()
            || self.is_document(&shown.resource)
            || !matches!(shown.resource, ResourceId::Local { .. })
        {
            return None;
        }
        Some(Owner::Terminal {
            namespace: self.connection.namespace(),
            server: self.connection.view_server.clone()?,
            terminal: shown.resource.clone(),
        })
    }

    pub(crate) fn active_composer(&self) -> Option<&Owner> {
        let owner = self.phone.composer.active.as_ref()?;
        (self.composer_owner().as_ref() == Some(owner)).then_some(owner)
    }

    pub(crate) fn composer_draft(&self, owner: &Owner) -> Option<&Draft> {
        self.phone.composer.drafts.get(owner)
    }

    pub(crate) fn toggle_composer(&mut self, tx: &mut Tx) {
        if self.active_composer().is_some() {
            self.close_composer(tx);
        } else {
            self.open_composer(tx);
        }
    }

    fn open_composer(&mut self, tx: &mut Tx) {
        let Some(owner) = self.composer_owner() else {
            return;
        };
        let phone = &mut self.phone;
        phone.release();
        phone.composer.draft_entry(&owner);
        phone.composer.active = Some(owner);
        self.connection.preedit = None;
        tx.focus_when_shown(FIELD, false);
    }

    /// One that always stands there only lets its keyboard go.
    pub(crate) fn close_composer(&mut self, tx: &mut Tx) {
        self.rest_composer();
        if !self.composer_stands() {
            self.phone.composer.active = None;
        }
        tx.blur();
    }

    pub(crate) fn retire_composer(&mut self) {
        self.rest_composer();
        self.phone.composer.active = None;
    }

    fn rest_composer(&mut self) {
        let composer = &mut self.phone.composer;
        let draft = composer.active.as_ref();
        if let Some(draft) = draft.and_then(|owner| composer.drafts.get_mut(owner)) {
            draft.edit.focused = false;
            draft.edit.cancel_composition();
        }
    }

    /// Whether the field is part of the page and not opened over it.
    #[cfg(feature = "line2")]
    pub(crate) fn composer_stands(&self) -> bool {
        self.has_line()
    }

    /// Whether the field is part of the page and not opened over it.
    #[cfg(not(feature = "line2"))]
    #[expect(clippy::unused_self, reason = "with 2.0 it may be")]
    pub(crate) const fn composer_stands(&self) -> bool {
        false
    }

    /// Whether the field has the keyboard: it is open, or stands there and
    /// was tapped.
    pub(crate) fn composer_is_typed_in(&self) -> bool {
        let draft = self
            .active_composer()
            .and_then(|owner| self.composer_draft(owner));
        draft.is_some_and(|draft| draft.edit.focused || !self.composer_stands())
    }

    pub(crate) fn composer_needs_close(&self) -> bool {
        self.phone.composer.active.is_some() && self.active_composer().is_none()
    }

    pub(crate) fn send_composer(&mut self, tx: &mut Tx) {
        let Some(owner) = self.active_composer().cloned() else {
            return;
        };
        self.submit_composer(&owner, false);
        tx.instant();
    }

    pub(in crate::desk) fn confirm_composer(&mut self, owner: &Owner) {
        if self.composer_owner().as_ref() == Some(owner) {
            self.submit_composer(owner, true);
        } else {
            self.say(NoticeKind::Error, "The pane changed. Your draft was kept.");
        }
    }

    pub(in crate::desk) fn submit_composer(&mut self, owner: &Owner, confirmed: bool) {
        let Some(draft) = self.composer_draft(owner) else {
            return;
        };
        if !draft.can_send() {
            return;
        }
        if draft.edit.text.contains('\x1b') {
            self.say(
                NoticeKind::Error,
                "Draft kept. Remove the escape characters before sending.",
            );
            return;
        }
        // Only a program may take each line for a command.
        if !confirmed && !self.composer_stands() && draft.edit.text.contains(['\n', '\r']) {
            self.pending = Some(Pending::SendDraft(owner.clone()));
            return;
        }
        let text = draft.edit.text.clone();
        #[cfg(feature = "line2")]
        if let Owner::Block(block) = owner {
            if let Some(id) = self.send_draft_to_server(*block, &text) {
                self.draft_is_sent(owner, id, text, true);
            }
            return;
        }
        match self.enqueue_composer(owner, &text, confirmed) {
            SendAdmission::Accepted {
                delivery: id,
                ready_before_submit,
            } => self.draft_is_sent(owner, id, text, ready_before_submit),
            SendAdmission::ConnectionChanged => self.say(
                NoticeKind::Error,
                "Connection changed. Your draft was kept.",
            ),
            SendAdmission::CheckPane => self.say(
                NoticeKind::Error,
                "Draft kept. Check the pane before sending again.",
            ),
        }
    }

    fn draft_is_sent(&mut self, owner: &Owner, id: u64, text: String, ready_before_submit: bool) {
        if let Some(draft) = self.phone.composer.draft_mut(owner) {
            draft.sending = Some(Submission {
                id,
                text,
                ready_before_submit,
            });
            draft.delivery = None;
        }
    }

    fn enqueue_composer(&self, owner: &Owner, text: &str, confirmed: bool) -> SendAdmission {
        let client = self.connection.client.as_ref();
        let Some((client, (server, terminal))) = client.zip(owner.on_server()) else {
            return SendAdmission::ConnectionChanged;
        };
        let admission = client.with_control(|control| {
            if control.connection_epoch() != self.connection.view_epoch
                || control.server().map(|server| &server.id) != Some(server)
                || crate::desk::input::redialing(control)
            {
                return SendAdmission::ConnectionChanged;
            }
            if control.delivery_fenced(terminal) {
                return SendAdmission::CheckPane;
            }
            let ready_before_submit = control.input_ready(terminal);
            let delivery = if confirmed && ready_before_submit {
                control.apply_line(terminal, text)
            } else {
                control.apply_composed_line(terminal, text)
            };
            SendAdmission::Accepted {
                delivery,
                ready_before_submit,
            }
        });
        if matches!(admission, SendAdmission::Accepted { .. }) {
            client.wake();
            client.nudge();
        }
        admission
    }

    pub(in crate::desk) fn composer_delivered(
        &mut self,
        delivery: u64,
        outcome: DeliveryOutcome,
        code: Option<u16>,
        message: &str,
    ) -> bool {
        let here = self.connection.namespace();
        let is_ours = |owner: &Owner| matches!(owner, Owner::Terminal { namespace, .. } if *namespace == here);
        if !self.settle_draft(delivery, is_ours, outcome, code) {
            return false;
        }
        match outcome {
            DeliveryOutcome::Delivered => {}
            DeliveryOutcome::Refused => self.say(
                NoticeKind::Error,
                format!("Draft kept. Send refused: {message}"),
            ),
            DeliveryOutcome::Unknown => self.say(
                NoticeKind::Error,
                "Draft kept. Check the pane before sending again.",
            ),
        }
        true
    }

    /// The draft that was sent as `delivery` by one of the owners that
    /// `is_ours` is settled: gone when it arrived and nothing was added to it
    /// since, else kept. False when there is none.
    pub(super) fn settle_draft(
        &mut self,
        delivery: u64,
        is_ours: impl Fn(&Owner) -> bool,
        outcome: DeliveryOutcome,
        code: Option<u16>,
    ) -> bool {
        let is_it = |draft: &Draft| draft.sending.as_ref().is_some_and(|one| one.id == delivery);
        let mut drafts = self.phone.composer.drafts.iter_mut();
        let found = drafts.find(|(owner, draft)| is_ours(owner) && is_it(draft));
        let Some((_, draft)) = found else {
            return false;
        };
        let Some(submission) = draft.sending.take() else {
            return false;
        };
        let same_text = draft.edit.text == submission.text;
        let composing = draft.edit.is_composing();
        draft.delivery = Some(DeliveryObservation {
            id: delivery,
            outcome,
            same_text,
            composing,
            code,
            ready_before_submit: submission.ready_before_submit,
        });
        if outcome == DeliveryOutcome::Delivered && same_text && !composing {
            let focused = draft.edit.focused;
            draft.edit = TextEdit::new("");
            draft.edit.focused = focused;
        }
        true
    }
}

//! What a client tells one pane: an answer, and that a person looks at it.

use std::collections::BTreeSet;

use phux_core::block::BlockKey;
use phux_core::{OperationId, Stamp};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{RESOURCE_IN_VIEW_KEY, RESOURCE_UNSEEN_KEY};

use super::answer::no;
use super::going::Going;
use super::{Compat1, Secret, Send1};
use crate::ask::answer_text_refusal;
use crate::blocks::ask::{Ask, AskAnswer, AskForm, AskReply};
use crate::blocks::outcome::{Done, NotDone, Refused};

impl Compat1 {
    /// Type an answer, if that question still waits.
    pub(super) fn start_answer(&mut self, operation: OperationId, answer: &AskAnswer) {
        let ready = self.asked(answer).and_then(|(pane, ask)| {
            let text = text(ask, &answer.reply)?;
            Ok((pane, text))
        });
        match ready {
            Ok((pane, text)) => {
                self.out.push(Send1::Answer {
                    operation,
                    pane,
                    ask: answer.ask.clone(),
                    text: Secret(text),
                });
                self.going.push(Going::typed(operation));
            }
            Err(why) => self.end_with(Going::typed(operation), Err(NotDone::Refused(why))),
        }
    }

    fn asked(&self, answer: &AskAnswer) -> Result<(ResourceId, &Ask), Box<Refused>> {
        let late = || no("too_late", "that question no longer waits");
        let pane = self.handle(answer.block).ok_or_else(late)?;
        let ask = self.facts.get(&pane).and_then(|facts| facts.asks());
        let meant = (&answer.ask, answer.revision);
        let same = |ask: &&Ask| (&ask.id, ask.revision) == meant;
        let ask = ask.filter(same).ok_or_else(late)?;
        Ok((pane, ask))
    }

    /// An answer was typed, or was not. `Err`: why, and nothing was. `None`:
    /// nobody knows.
    pub fn typed(&mut self, operation: OperationId, result: Option<Result<(), String>>) {
        let mut going = self.going.iter();
        let at = going.position(|going| going.operation() == operation && going.is_typed());
        let Some(at) = at else {
            return;
        };
        let going = self.going.remove(at);
        let result = match result {
            Some(Ok(())) => Ok(Done::default()),
            Some(Err(why)) => Err(NotDone::Refused(no("too_late", why))),
            None => Err(NotDone::Unknown),
        };
        self.end_with(going, result);
    }

    /// Say which panes a person can see now.
    pub(super) fn show(&mut self, blocks: &[BlockKey]) {
        let now: BTreeSet<_> = blocks.iter().filter_map(|key| self.handle(*key)).collect();
        let old = std::mem::replace(&mut self.showing, now.clone());
        let mut say = |pane: &ResourceId, value| {
            self.out.push(Send1::Set {
                pane: pane.clone(),
                key: RESOURCE_IN_VIEW_KEY,
                value,
            });
        };
        old.difference(&now).for_each(|pane| say(pane, "false"));
        now.difference(&old).for_each(|pane| say(pane, "true"));
    }

    /// Clear marks, unless something happened since they were read.
    pub(super) fn mark_seen(&mut self, blocks: &[(BlockKey, Stamp)]) {
        for (block, since) in blocks {
            let Some(pane) = self.handle(*block) else {
                continue;
            };
            let mark = self.facts.get(&pane).and_then(|facts| facts.unseen());
            if mark.is_some_and(|mark| mark.since == *since) {
                let key = RESOURCE_UNSEEN_KEY;
                self.out.push(Send1::Delete { pane, key });
            }
        }
    }
}

/// What a person would type.
fn text(ask: &Ask, reply: &AskReply) -> Result<String, Box<Refused>> {
    let invalid = || no("invalid", "that does not answer the question");
    let text = match (reply, ask.form.known()) {
        (AskReply::Text(text), _) => text.clone(),
        (AskReply::Choice { chosen, custom }, Some(AskForm::Choice { options, .. })) => {
            let mut options = options.iter();
            let picked = options.find(|option| chosen.contains(&option.id));
            let picked = picked.map(|option| option.label.clone());
            picked.or_else(|| custom.clone()).ok_or_else(invalid)?
        }
        _ => return Err(invalid()),
    };
    answer_text_refusal(&text).map_or(Ok(text), |why| Err(no("invalid", why)))
}

//! The part of an answer that the keyboard writes into. A phone's own
//! keyboard names a field and then edits it, so it has to be found again.

use std::collections::HashSet;

use phux_client::blocks::Computer;
use phux_client_core::blocks::{Ask, AskForm};
use rune::TextEdit;

use super::{Answers, AskKey, Spot, waiting};

/// A field to write in, and the question that it answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Writing {
    pub(crate) key: AskKey,
    pub(crate) ask: Ask,
    spot: Spot,
}

impl AskKey {
    /// What the field at `spot` is called among what is drawn.
    pub(crate) fn field(&self, spot: &Spot) -> String {
        format!("inbox-two-{}-{}-{spot}-text", self.block, self.ask)
    }
}

impl Writing {
    /// Whether Return makes a new line.
    pub(crate) const fn is_multiline(&self) -> bool {
        matches!(
            self.ask.form.known(),
            Some(AskForm::Text { multiline: true })
        )
    }

    /// Whether this is all there is to answer, so that Return sends it.
    pub(crate) fn is_whole(&self) -> bool {
        self.spot == Spot::default()
    }
}

impl Answers {
    /// The field that is drawn as `name`, while its question is asked and no
    /// answer to it is on its way.
    pub(crate) fn named(&self, computer: &Computer, name: &str) -> Option<Writing> {
        self.find(computer, |key, spot, _| key.field(spot) == name)
    }

    /// The one that is written in.
    pub(crate) fn focused(&self, computer: &Computer) -> Option<Writing> {
        self.find(computer, |_, _, text| text.focused)
    }

    fn find(
        &self,
        computer: &Computer,
        is_it: impl Fn(&AskKey, &Spot, &TextEdit) -> bool,
    ) -> Option<Writing> {
        let drafts = self.drafts.iter().filter(|(_, draft)| !draft.is_sending());
        let mut parts = drafts.flat_map(|(key, draft)| {
            let parts = draft.parts.iter();
            parts.map(move |(spot, part)| (key, spot, &part.text))
        });
        let (key, spot, _) = parts.find(|(key, spot, text)| is_it(key, spot, text))?;
        let mut asked = waiting(computer).into_iter();
        let ask = asked.find(|one| one.key().as_ref() == Some(key))?.ask?;
        Some(Writing {
            key: key.clone(),
            ask,
            spot: spot.clone(),
        })
    }

    /// What the one that is written in is called among what is drawn.
    pub(crate) fn written(&self) -> Option<String> {
        self.drafts.iter().find_map(|(key, draft)| {
            let mut parts = draft.parts.iter();
            let (spot, _) = parts.find(|(_, part)| part.text.focused)?;
            Some(key.field(spot))
        })
    }

    pub(crate) fn text(&self, of: &Writing) -> Option<&TextEdit> {
        let draft = self.drafts.get(&of.key).filter(|one| !one.is_sending())?;
        Some(&draft.part(&of.spot)?.text)
    }

    pub(crate) fn writes(&mut self, of: &Writing) -> Option<&mut TextEdit> {
        let draft = self.drafts.get_mut(&of.key);
        let draft = draft.filter(|draft| !draft.is_sending())?;
        Some(&mut draft.parts.get_mut(&of.spot)?.text)
    }

    /// Whether a field that is not among those `drawn` still has the keyboard.
    pub(crate) fn is_left(&self, drawn: &HashSet<String>) -> bool {
        self.drafts.iter().any(|(key, draft)| {
            let mut parts = draft.parts.iter();
            parts.any(|(spot, part)| {
                let held = part.text.focused || part.text.is_composing();
                held && !drawn.contains(&key.field(spot))
            })
        })
    }

    /// Nobody writes any more. What was written stays.
    pub(crate) fn blur(&mut self) {
        let drafts = self.drafts.values_mut();
        for part in drafts.flat_map(|draft| draft.parts.values_mut()) {
            part.text.focused = false;
            part.text.cancel_composition();
        }
    }
}

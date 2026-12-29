//! What waits for the person, and the answers they are giving.

pub(crate) mod form;
pub(crate) mod writing;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use phux_client::blocks::{Became, Computer, Once, same};
use phux_client_core::blocks::{Ask, AskForm, AskReply, SessionView, questions, rows, title};
use phux_core::SessionKey;
use phux_core::block::{Block, BlockKey, Open};
use phux_protocol::v2 as wire;
use rune::TextEdit;

/// One thing that waits: a question, or a block that needs somebody and says
/// no more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Waiting {
    pub(crate) session: SessionKey,
    /// What the session is called.
    pub(crate) place: String,
    pub(crate) block: BlockKey,
    /// What the block is called.
    pub(crate) who: String,
    pub(crate) ask: Option<Ask>,
}

/// Names a question among those of a computer.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct AskKey {
    pub(crate) block: BlockKey,
    pub(crate) ask: String,
}

/// Where a part of an answer goes.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Spot {
    /// The item of [`AskForm::Several`]; that of a single question is "".
    item: String,
    /// The field, where the question is a form.
    field: Option<String>,
}

impl Spot {
    pub(crate) fn item(id: &str) -> Self {
        let item = id.to_owned();
        Self { item, field: None }
    }

    pub(crate) fn field(&self, id: &str) -> Self {
        Self {
            item: self.item.clone(),
            field: Some(id.to_owned()),
        }
    }
}

/// How it is named in what is drawn.
impl fmt::Display for Spot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.item)?;
        let field = self.field.as_ref();
        field.map_or(Ok(()), |field| write!(f, "/{field}"))
    }
}

/// An answer that a person is giving.
#[derive(Debug, Default)]
pub(crate) struct Draft {
    /// The revision that its choices are of.
    revision: u64,
    parts: BTreeMap<Spot, Part>,
    /// It is on its way under this name.
    sent: Option<wire::OperationId>,
}

/// The answer to one question so far.
#[derive(Debug)]
pub(crate) struct Part {
    pub(crate) chosen: BTreeSet<String>,
    pub(crate) text: TextEdit,
}

impl Default for Part {
    fn default() -> Self {
        Self {
            chosen: BTreeSet::new(),
            text: TextEdit::new(""),
        }
    }
}

/// What a yes or a no is called among the choices.
pub(crate) const YES: &str = "yes";
pub(crate) const NO: &str = "no";

/// Every answer that was begun.
#[derive(Debug, Default)]
pub(crate) struct Answers {
    drafts: BTreeMap<AskKey, Draft>,
}

impl Waiting {
    pub(crate) fn key(&self) -> Option<AskKey> {
        let ask = self.ask.as_ref()?.id.clone();
        let block = self.block;
        Some(AskKey { block, ask })
    }
}

/// Everything that waits on a computer, in the sessions that were read.
pub(crate) fn waiting(computer: &Computer) -> Vec<Waiting> {
    computer.records(|records| records.followed().flat_map(in_session).collect())
}

fn in_session(view: &SessionView) -> Vec<Waiting> {
    let of = |block, ask| Waiting {
        session: view.session().key,
        place: view.session().name.clone(),
        block,
        who: title(view, block),
        ask,
    };
    let counts = |block| view.block(block).is_none_or(Block::is_counted);
    let asked: Vec<_> = questions(view)
        .into_iter()
        .filter(|question| counts(question.block))
        .map(|question| of(question.block, Some(question.ask.clone())))
        .collect();
    let silent = rows(view)
        .into_iter()
        .filter(|row| row.needs_you && counts(row.block))
        .filter(|row| !asked.iter().any(|asked| asked.block == row.block));
    let silent: Vec<_> = silent.map(|row| of(row.block, None)).collect();
    asked.into_iter().chain(silent).collect()
}

impl Draft {
    /// Whether everything that is asked has an answer.
    pub(crate) fn answers(&self, ask: &Ask) -> bool {
        let form = ask.form.known();
        form.is_some_and(|form| self.reply(form).is_some())
    }

    pub(crate) const fn is_sending(&self) -> bool {
        self.sent.is_some()
    }

    pub(crate) fn part(&self, spot: &Spot) -> Option<&Part> {
        self.parts.get(spot)
    }

    /// What was filled in, as an answer to `form`. `None` while something is
    /// missing.
    fn reply(&self, form: &AskForm) -> Option<AskReply> {
        let AskForm::Several { items } = form else {
            return self.reply_at(&Spot::default(), form);
        };
        let one = |item: &phux_client_core::blocks::AskItem| {
            let reply = self.reply_at(&Spot::item(&item.id), item.form.known()?)?;
            Some((item.id.clone(), reply))
        };
        let all: Option<BTreeMap<_, _>> = items.iter().map(one).collect();
        all.map(AskReply::Several)
    }

    fn reply_at(&self, spot: &Spot, form: &AskForm) -> Option<AskReply> {
        let AskForm::Fields { schema } = form else {
            return self.part(spot)?.reply(form);
        };
        let values = form::reply(schema, |id| self.part(&spot.field(id)));
        values.map(AskReply::Fields)
    }
}

impl Part {
    fn reply(&self, form: &AskForm) -> Option<AskReply> {
        let text = Some(self.text.text.clone()).filter(|text| !text.trim().is_empty());
        match form {
            AskForm::Confirm | AskForm::OpenLink => {
                let yes = self.chosen.contains(YES);
                (yes || self.chosen.contains(NO)).then_some(AskReply::Confirm(yes))
            }
            AskForm::Choice { custom, .. } => {
                let custom = text.filter(|_| *custom);
                let chosen = self.chosen.clone();
                (custom.is_some() || !chosen.is_empty())
                    .then_some(AskReply::Choice { chosen, custom })
            }
            AskForm::Text { .. } => text.map(AskReply::Text),
            AskForm::Several { .. } | AskForm::Fields { .. } => None,
        }
    }
}

/// Whether this phone has the controls for every part of a question. What it
/// lacks is answered in the block itself.
pub(crate) fn can_answer(ask: &Ask) -> bool {
    let simple = |form: &Open<AskForm>| {
        let form = form.known();
        form.is_some_and(|form| match form {
            AskForm::Several { .. } => false,
            AskForm::Fields { schema } => form::entries(schema).is_some(),
            _ => true,
        })
    };
    let form = match &ask.form {
        Open::Known(AskForm::Several { items }) => items.iter().all(|item| simple(&item.form)),
        form => simple(form),
    };
    form && ask.takes_answer(true)
}

/// Whether a tap on a choice is the whole answer.
pub(crate) const fn is_one_tap(form: &AskForm) -> bool {
    matches!(
        form,
        AskForm::Confirm | AskForm::OpenLink | AskForm::Choice { many: false, .. }
    )
}

/// Whether there is an answer that is written or put together, and so sent
/// with a button.
pub(crate) const fn is_sent(form: &AskForm) -> bool {
    !matches!(
        form,
        AskForm::Confirm
            | AskForm::OpenLink
            | AskForm::Choice {
                many: false,
                custom: false,
                ..
            }
    )
}

impl Answers {
    pub(crate) fn draft(&self, key: &AskKey) -> Option<&Draft> {
        self.drafts.get(key)
    }

    /// The text of one part, to edit.
    pub(crate) fn text_mut(&mut self, key: &AskKey, spot: &Spot) -> &mut TextEdit {
        &mut self.part_mut(key, spot).text
    }

    fn part_mut(&mut self, key: &AskKey, spot: &Spot) -> &mut Part {
        let draft = self.drafts.entry(key.clone()).or_default();
        draft.parts.entry(spot.clone()).or_default()
    }

    /// Pick an option, or take it back when several may be picked.
    pub(crate) fn choose(
        &mut self,
        key: &AskKey,
        revision: u64,
        spot: &Spot,
        (option, many): (&str, bool),
    ) {
        self.drafts.entry(key.clone()).or_default().revision = revision;
        let chosen = &mut self.part_mut(key, spot).chosen;
        if many && chosen.remove(option) {
            return;
        }
        if !many {
            chosen.clear();
        }
        chosen.insert(option.to_owned());
    }

    /// The answer to `ask` as it was filled in, unless one is on its way.
    pub(super) fn ready(&self, computer: &Computer, key: &AskKey, ask: &Ask) -> Option<Once> {
        let draft = self.drafts.get(key).filter(|draft| !draft.is_sending())?;
        let reply = draft.reply(ask.form.known()?)?;
        answer(computer, key.block, ask, reply)
    }

    pub(super) fn is_sent(&mut self, key: &AskKey, revision: u64, operation: wire::OperationId) {
        if let Some(draft) = self.drafts.get_mut(key) {
            draft.revision = revision;
            draft.sent = Some(operation);
        }
    }

    /// One that was not taken can be sent again. One that was stays on its
    /// way until its question is gone.
    pub(super) fn became(&mut self, operation: wire::OperationId, how: &Became) {
        if matches!(how, Became::Done(_)) {
            return;
        }
        for draft in self.drafts.values_mut() {
            draft.sent = draft.sent.filter(|sent| *sent != operation);
        }
    }

    /// Forget the answers to what nobody asks any more, and what was chosen
    /// for a question that is another now.
    pub(super) fn keep(&mut self, computer: &Computer) {
        if self.drafts.is_empty() {
            return;
        }
        let asked: BTreeMap<_, _> = waiting(computer)
            .into_iter()
            .filter_map(|one| Some((one.key()?, one.ask?.revision)))
            .collect();
        self.drafts.retain(|key, _| asked.contains_key(key));
        for (key, draft) in &mut self.drafts {
            let now = asked.get(key).copied().unwrap_or_default();
            if draft.revision != now {
                draft.revision = now;
                draft.sent = None;
                draft
                    .parts
                    .values_mut()
                    .for_each(|part| part.chosen.clear());
            }
        }
    }
}

fn answer(computer: &Computer, block: BlockKey, ask: &Ask, reply: AskReply) -> Option<Once> {
    let answer = ask.answer(block, reply).ok()?;
    let host = computer.records(|records| Some(records.host()?.host()))?;
    let host = wire::HostKey::from_bytes(*host.as_bytes());
    Some(Once::Answer {
        block: super::block_ref(host, block),
        ask: same(&answer.ask).ok()?,
        revision: answer.revision,
        reply: same(&answer.reply).ok()?,
    })
}

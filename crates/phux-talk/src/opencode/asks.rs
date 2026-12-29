//! What `OpenCode` asks a person, and what their answer is to it.
//!
//! A person who agrees has to see to what. So a question is shown whole or it
//! can't be answered here, and characters that would hide a part of it are
//! written out.

use phux_core::block::Open;
use phux_protocol::text::plain_message;
use phux_protocol::v2::talk::MAX_NAME_BYTES;
use phux_resource::creator::{
    AskForm, AskId, AskItem, AskOption, MAX_OPEN_ASKS, MAX_OPEN_ASKS_BYTES, Reply,
};
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Map, Value, json};

use super::message::name;
use crate::Question;

/// Most bytes in the body of a question.
const MAX_BODY_BYTES: usize = 16 * 1024;
/// Most bytes in the list of what "always" allows. Longer, nobody reads it.
const MAX_SAVED_BYTES: usize = 2 * 1024;

const ONCE: &str = "once";
const ALWAYS: &str = "always";
const REJECT: &str = "reject";

/// The agent may not do something without a yes.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct Permission {
    id: String,
    #[serde(rename = "sessionID")]
    pub(super) session: String,
    action: String,
    #[serde(default)]
    resources: Vec<String>,
    #[serde(default)]
    save: Vec<String>,
    message: Option<String>,
}

/// It wants to know something.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct Form {
    id: String,
    #[serde(rename = "sessionID")]
    pub(super) session: String,
    #[serde(default)]
    title: String,
    fields: Vec<Field>,
}

#[derive(Debug, Clone, Deserialize)]
struct Field {
    key: String,
    #[serde(rename = "type")]
    kind: String,
    title: Option<String>,
    description: Option<String>,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    hidden: bool,
    #[serde(default)]
    when: Vec<IgnoredAny>,
    #[serde(default)]
    options: Vec<Choice>,
    #[serde(default)]
    custom: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct Choice {
    value: String,
    label: String,
    description: Option<String>,
}

/// All that is asked now, the first first.
#[derive(Debug, Default)]
pub(super) struct Asks(Vec<Asked>);

/// One of them.
#[derive(Debug, Clone)]
pub(super) struct Asked {
    question: Question,
    session: String,
    /// The fields of a form. A permission has none.
    form: Option<Vec<Field>>,
}

/// What to send for an answer.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Sent {
    pub(super) path: [String; 5],
    pub(super) body: Value,
}

impl Asks {
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    /// Ask this too, or again. `child` when one asks that the agent started.
    pub(super) fn permission(&mut self, asked: Permission, child: bool) {
        let session = asked.session.clone();
        if let Some(question) = asked.question(child) {
            self.put(Asked {
                question,
                session,
                form: None,
            });
        }
    }

    pub(super) fn form(&mut self, asked: Form) {
        let session = asked.session.clone();
        let form = Some(asked.fields.clone());
        if let Some(question) = asked.question() {
            self.put(Asked {
                question,
                session,
                form,
            });
        }
    }

    fn put(&mut self, asked: Asked) {
        let had = self
            .0
            .iter_mut()
            .find(|h| h.question.id == asked.question.id);
        match had {
            Some(had) => *had = asked,
            None => self.0.push(asked),
        }
    }

    /// This one is over.
    pub(super) fn remove(&mut self, id: &str) {
        self.0.retain(|asked| asked.question.id.as_str() != id);
    }

    /// All of this session are over.
    pub(super) fn remove_of(&mut self, session: &str) {
        self.0.retain(|asked| asked.session != session);
    }

    pub(super) fn has_of(&self, session: &str) -> bool {
        self.0.iter().any(|asked| asked.session == session)
    }

    /// What says no to every permission.
    pub(super) fn rejections(&self) -> Vec<Sent> {
        let permissions = self.0.iter().filter(|asked| asked.form.is_none());
        permissions
            .map(|asked| asked.send("permission", json!({ "decision": REJECT })))
            .collect()
    }

    pub(super) fn get(&self, id: &AskId) -> Option<Asked> {
        self.0
            .iter()
            .find(|asked| asked.question.id == *id)
            .cloned()
    }

    /// As many as a block may ask at once, the first first. The others come when
    /// these are over.
    pub(super) fn questions(&self) -> Vec<Question> {
        let mut bytes = 0;
        let all = self.0.iter().map(|asked| asked.question.clone());
        let fits = |question: &Question| {
            let json = serde_json::to_vec(&question.clone().ask(1));
            bytes += json.map_or(MAX_OPEN_ASKS_BYTES, |json| json.len());
            bytes < MAX_OPEN_ASKS_BYTES
        };
        all.take(MAX_OPEN_ASKS).take_while(fits).collect()
    }
}

impl Asked {
    /// What `reply` is to `OpenCode`.
    ///
    /// # Errors
    ///
    /// Why it is no answer, for a person.
    pub(super) fn sent(&self, reply: &Reply) -> Result<Sent, String> {
        if !self.question.answerable {
            return Err(ELSEWHERE.to_owned());
        }
        let (kind, body) = match &self.form {
            None => ("permission", json!({ "decision": decision(reply)? })),
            Some(fields) => ("form", json!({ "answer": filled(fields, reply)? })),
        };
        Ok(self.send(kind, body))
    }

    fn send(&self, kind: &str, body: Value) -> Sent {
        let id = self.question.id.as_str();
        let path = ["session", &self.session, kind, id, "reply"].map(str::to_owned);
        Sent { path, body }
    }
}

const UNFIT: &str = "the answer does not fit the question";
const ELSEWHERE: &str = "Answer it in the agent's terminal.";

fn decision(reply: &Reply) -> Result<&str, String> {
    let Reply::Choice { chosen, .. } = reply else {
        return Err(UNFIT.to_owned());
    };
    let known = |id: &&str| [ONCE, ALWAYS, REJECT].contains(id);
    let mut chosen = chosen.iter().map(String::as_str).filter(known);
    chosen.next().ok_or_else(|| UNFIT.to_owned())
}

fn filled(fields: &[Field], reply: &Reply) -> Result<Map<String, Value>, String> {
    let mut answer = Map::new();
    for field in fields {
        let reply = match reply {
            Reply::Several(replies) => replies.get(&field.key).and_then(Open::known),
            reply => Some(reply),
        };
        let value = field.value(reply.ok_or(UNFIT)?)?;
        if let Some(value) = value {
            answer.insert(field.key.clone(), value);
        }
    }
    Ok(answer)
}

impl Permission {
    fn question(self, child: bool) -> Option<Question> {
        let mut body = Vec::new();
        if child {
            body.push("Asked by an agent that this one started".to_owned());
        }
        body.extend(self.message.as_deref().map(plain_message));
        body.extend(self.resources.iter().map(|what| plain_message(what)));
        let mut options = vec![option(ONCE, "Allow once", None)];
        let saved: Vec<_> = self.save.iter().map(|what| plain_message(what)).collect();
        let saved = saved.join(", ");
        if !saved.is_empty() && saved.len() <= MAX_SAVED_BYTES {
            let note = format!("From now on, without a question: {saved}");
            options.push(option(ALWAYS, "Always allow", Some(note)));
        }
        options.push(option(REJECT, "Reject", None));
        let question = Question {
            id: named(&self.id)?,
            title: name(&format!("Allow {}?", self.action)),
            body: some(body.join("\n")),
            form: AskForm::Choice {
                options,
                many: false,
                custom: false,
            },
            answerable: true,
        };
        Some(whole(question))
    }
}

impl Form {
    fn question(self) -> Option<Question> {
        let id = named(&self.id)?;
        let simple = self.fields.iter().all(Field::is_simple);
        let (title, body, form) = match self.fields.as_slice() {
            [field] => {
                let (title, body) = field.titles(&self.title);
                (title, body, field.form())
            }
            fields => {
                let items = fields.iter().map(Field::item).collect();
                (plain_message(&self.title), None, AskForm::Several { items })
            }
        };
        let question = Question {
            id,
            title,
            body,
            form,
            answerable: true,
        };
        if simple {
            return Some(whole(question));
        }
        Some(short(question))
    }
}

impl Field {
    /// Whether phux can ask it: it does not depend on another one, and is not
    /// answered somewhere else.
    fn is_simple(&self) -> bool {
        let known = ["string", "number", "integer", "boolean", "multiselect"];
        let exact = |choice: &Choice| {
            choice.value.len() <= MAX_NAME_BYTES && plain_message(&choice.value) == choice.value
        };
        known.contains(&self.kind.as_str())
            && !self.hidden
            && self.when.is_empty()
            && self.options.iter().all(exact)
    }

    /// The question in one line, and more about it.
    fn titles(&self, form: &str) -> (String, Option<String>) {
        let title = self
            .title
            .as_deref()
            .and_then(|title| some(plain_message(title)));
        let more = self.description.as_deref();
        let more = more.and_then(|more| some(plain_message(more)));
        match (title, more) {
            (title, Some(more)) if is_title(&more) => (more, title),
            (Some(title), more) => (title, more),
            (None, more) => (
                some(plain_message(form)).unwrap_or_else(|| self.key.clone()),
                more,
            ),
        }
    }

    fn item(&self) -> AskItem {
        let (title, more) = self.titles("");
        AskItem {
            id: self.key.clone(),
            title: more.map_or_else(|| title.clone(), |more| format!("{title}\n{more}")),
            form: self.form().into(),
        }
    }

    fn form(&self) -> AskForm {
        let many = self.kind == "multiselect";
        if self.kind == "boolean" {
            return AskForm::Confirm;
        }
        if self.options.is_empty() && !many {
            return AskForm::Text { multiline: false };
        }
        let options = self.options.iter().map(|choice| {
            let note = choice.description.as_deref().map(plain_message);
            option(&choice.value, &plain_message(&choice.label), note)
        });
        AskForm::Choice {
            options: options.collect(),
            many,
            custom: self.custom,
        }
    }

    /// What it is filled with. `None` leaves it empty.
    fn value(&self, reply: &Reply) -> Result<Option<Value>, String> {
        match (self.kind.as_str(), reply) {
            ("boolean", Reply::Confirm(yes)) => Ok(Some(json!(yes))),
            ("string", Reply::Choice { chosen, custom }) => Ok(custom
                .as_ref()
                .or_else(|| chosen.first())
                .map(|text| json!(text))),
            ("multiselect", Reply::Choice { chosen, custom }) => {
                Ok(Some(chosen.iter().chain(custom).cloned().collect()))
            }
            (_, Reply::Text(text)) if text.trim().is_empty() && !self.required => Ok(None),
            ("string", Reply::Text(text)) => Ok(Some(json!(text))),
            ("number", Reply::Text(text)) => {
                let number = text.trim().parse::<f64>().ok().filter(|n| n.is_finite());
                number
                    .map(|n| Some(json!(n)))
                    .ok_or_else(|| "It asks for a number".to_owned())
            }
            ("integer", Reply::Text(text)) => {
                let number = text.trim().parse::<i64>().ok();
                let why = || "It asks for a whole number".to_owned();
                number.map(|n| Some(json!(n))).ok_or_else(why)
            }
            _ => Err(UNFIT.to_owned()),
        }
    }
}

fn option(id: &str, label: &str, note: Option<String>) -> AskOption {
    AskOption {
        id: id.to_owned(),
        label: label.to_owned(),
        note,
    }
}

fn named(id: &str) -> Option<AskId> {
    AskId::new(id).ok()
}

fn some(text: String) -> Option<String> {
    (!text.trim().is_empty()).then_some(text)
}

fn is_title(text: &str) -> bool {
    text.len() <= MAX_NAME_BYTES && !text.contains('\n')
}

/// It, when all of it can be shown.
fn whole(question: Question) -> Question {
    let body = question.body.as_ref().map_or(0, String::len);
    let fits = body <= MAX_BODY_BYTES
        && is_title(&question.title)
        && question.clone().ask(1).check().is_ok();
    if fits { question } else { short(question) }
}

/// That it asks something, and no more.
fn short(question: Question) -> Question {
    let title = name(&question.title);
    Question {
        id: question.id,
        title: some(title).unwrap_or_else(|| "It asks something".to_owned()),
        body: Some(ELSEWHERE.to_owned()),
        form: AskForm::Confirm,
        answerable: false,
    }
}

#[cfg(test)]
#[path = "asks_tests.rs"]
mod tests;

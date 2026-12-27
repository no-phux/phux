//! A question whose answer is a form: its fields are read from their JSON
//! Schema, as the form of a 1.x question is.

use phux_client_core::blocks::AskOption;
use serde_json::{Map, Value};

use super::Part;
use crate::desk::questions::response::{
    by_name, form_value, required, schema_options, selected_array,
};

/// One field to fill in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// What an answer names.
    pub(crate) id: String,
    /// What a person reads.
    pub(crate) title: String,
    /// More about it.
    pub(crate) about: Option<String>,
    pub(crate) needed: bool,
    /// The choices, where not everything will do.
    pub(crate) options: Option<Vec<AskOption>>,
    /// Several of them may be chosen.
    pub(crate) many: bool,
    schema: Value,
}

/// The fields of a form. `None` when this phone lacks the controls for one.
pub(crate) fn entries(schema: &str) -> Option<Vec<Entry>> {
    let form: Value = serde_json::from_str(schema).ok()?;
    let fields = by_name(form.get("properties")?.as_object()?);
    let entries = fields.into_iter();
    entries.map(|(id, field)| entry(&form, id, field)).collect()
}

fn entry(form: &Value, id: &str, schema: &Value) -> Option<Entry> {
    let text = |key: &str| schema.get(key).and_then(Value::as_str).map(str::to_owned);
    let options = schema_options(schema);
    let is_typed = match schema.get("type") {
        None => true,
        Some(kind) => matches!(kind.as_str()?, "string" | "number" | "integer"),
    };
    if options.is_none() && !is_typed {
        return None;
    }
    let is_yes_or_no = schema.get("type").and_then(Value::as_str) == Some("boolean");
    let options = options.map(|options| {
        let options = options.into_iter();
        let option = options.map(|option| AskOption {
            id: option.id,
            label: match option.label.as_str() {
                "true" if is_yes_or_no => "Yes".to_owned(),
                "false" if is_yes_or_no => "No".to_owned(),
                _ => option.label,
            },
            note: option.description,
        });
        option.collect()
    });
    Some(Entry {
        id: id.to_owned(),
        title: text("title").unwrap_or_else(|| id.to_owned()),
        about: text("description"),
        needed: required(form, id),
        many: schema.get("type").and_then(Value::as_str) == Some("array"),
        options,
        schema: schema.clone(),
    })
}

/// What is in a field.
enum Filled {
    With(Value),
    Nothing,
    /// Something that will not do, or nothing where something is needed.
    Wrong,
}

impl Entry {
    fn filled(&self, part: Option<&Part>) -> Filled {
        let chosen: Vec<_> = part.into_iter().flat_map(|p| p.chosen.clone()).collect();
        let text = part.map_or("", |part| part.text.text.as_str());
        if chosen.is_empty() && text.trim().is_empty() {
            return match (self.needed, self.may_be_none()) {
                (false, _) => Filled::Nothing,
                (true, true) => Filled::With(Value::Array(Vec::new())),
                (true, false) => Filled::Wrong,
            };
        }
        let value = if self.many {
            selected_array(&chosen)
        } else {
            let number = self.is_number();
            let text = if number { text.trim() } else { text };
            form_value(&self.schema, text, chosen.first().map(String::as_str))
        };
        value.map_or(Filled::Wrong, Filled::With)
    }

    /// Whether choosing none of several is an answer.
    fn may_be_none(&self) -> bool {
        let least = self.schema.get("minItems").and_then(Value::as_u64);
        self.many && least.unwrap_or(0) == 0
    }

    fn is_number(&self) -> bool {
        let kind = self.schema.get("type").and_then(Value::as_str);
        matches!(kind, Some("number" | "integer"))
    }

    /// What to say of words that will not do.
    pub(crate) fn wrong(&self, part: Option<&Part>) -> Option<&'static str> {
        let is_written = part.is_some_and(|part| !part.text.text.trim().is_empty());
        if !is_written || !matches!(self.filled(part), Filled::Wrong) {
            return None;
        }
        let whole = self.schema.get("type").and_then(Value::as_str) == Some("integer");
        Some(if whole {
            "Write a whole number."
        } else {
            "Write a number."
        })
    }
}

/// What was filled in. `None` while something is missing or will not do.
pub(super) fn reply<'a>(schema: &str, part: impl Fn(&str) -> Option<&'a Part>) -> Option<Value> {
    let mut values = Map::new();
    for entry in entries(schema)? {
        match entry.filled(part(&entry.id)) {
            Filled::With(value) => {
                values.insert(entry.id, value);
            }
            Filled::Nothing => {}
            Filled::Wrong => return None,
        }
    }
    Some(Value::Object(values))
}

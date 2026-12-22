//! What a difference looks like in a log: which request, which records by
//! key, and which of their fields. Never what is in one: that can be a name,
//! a path or a command.

use std::fmt;

use phux_core::Op;
use phux_core::block::{Refusal, Rule};
use serde_json::Value;

use super::{Differs, Lost, Off};

/// How many records or fields are named before the rest is only counted.
const SHOWN: usize = 4;

/// What a request is called.
pub(crate) fn word(op: &Op) -> String {
    first_word(op)
}

/// The name of an enum's variant, from its debug form.
fn first_word(value: &impl fmt::Debug) -> String {
    let text = format!("{value:?}");
    let end = text.find(|c: char| !c.is_alphanumeric());
    text[..end.unwrap_or(text.len())].to_owned()
}

impl Off {
    /// This difference, after `op`.
    pub(crate) fn describe(&self, op: &Op) -> String {
        let after = word(op);
        match self {
            Self::NoRequest => format!("after {after}: the model has no request for it"),
            Self::Refused { op, why } => {
                let (asked, why) = (first_word(op), reason(why));
                format!("after {after}: the model refused {asked}: {why}")
            }
            Self::Differs(differs) => format!("after {after}: {}", list(differs)),
        }
    }
}

/// A refusal names keys, and in a few places what someone wrote.
fn reason(why: &Refusal) -> String {
    match why {
        Refusal::Breaks(broken) => {
            let rule = match &broken.rule {
                Rule::BadName => "BadName".to_owned(),
                rule => format!("{rule:?}"),
            };
            format!("{:?} breaks {rule}", broken.record)
        }
        // A fixed text.
        Refusal::Invalid(why) => (*why).to_owned(),
        Refusal::NameReserved(_) => "NameReserved".to_owned(),
        Refusal::Unwritable { .. } => "Unwritable".to_owned(),
        why => format!("{why:?}"),
    }
}

fn list<T: fmt::Display>(all: &[T]) -> String {
    let mut shown: Vec<_> = all.iter().take(SHOWN).map(ToString::to_string).collect();
    let rest = all.len().saturating_sub(SHOWN);
    if rest > 0 {
        shown.push(format!("and {rest} more"));
    }
    shown.join("; ")
}

impl fmt::Display for Lost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Broken(broken) => f.write_str(&list(broken)),
            Self::Differs(records) => f.write_str(&list(records)),
        }
    }
}

impl fmt::Display for Differs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.record)?;
        match &self.fields[..] {
            [] => Ok(()),
            fields => write!(f, " ({})", list(fields)),
        }
    }
}

/// The fields in which two records differ, by where they are.
pub(super) fn fields<T: serde::Serialize>(model: Option<&T>, old: Option<&T>) -> Vec<String> {
    let value = |row: Option<&T>| row.and_then(|row| serde_json::to_value(row).ok());
    match (value(model), value(old)) {
        (Some(model), Some(old)) => {
            let mut found = Vec::new();
            compare("", &model, &old, &mut found);
            found
        }
        (None, Some(_)) => vec!["only in 1.x".to_owned()],
        (Some(_), None) => vec!["only in the model".to_owned()],
        (None, None) => Vec::new(),
    }
}

fn compare(at: &str, a: &Value, b: &Value, found: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(a), Value::Object(b)) => {
            let mut names: Vec<_> = a.keys().chain(b.keys()).collect();
            names.sort_unstable();
            names.dedup();
            for name in names {
                let none = &Value::Null;
                let (a, b) = (a.get(name).unwrap_or(none), b.get(name).unwrap_or(none));
                compare(&format!("{at}/{name}"), a, b, found);
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (n, (a, b)) in a.iter().zip(b).enumerate() {
                compare(&format!("{at}/{n}"), a, b, found);
            }
        }
        (a, b) if a != b => found.push(at.to_owned()),
        _ => {}
    }
}

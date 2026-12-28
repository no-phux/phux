//! What the links of phux do that a creator writes in a document, as
//! `blood/client/paper/goal.blood` reads them.

use std::collections::BTreeMap;

/// What a link does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Goal {
    /// Have the block that shows the document do something.
    Do {
        method: String,
        args: BTreeMap<String, String>,
    },
    /// A block by its number, on a computer that is linked where it has one.
    Block {
        computer: Option<String>,
        number: u32,
    },
    Session(String),
}

/// By what a word means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Tone {
    Good,
    Warn,
    Bad,
    Busy,
    Quiet,
}

pub(crate) fn goal_of(link: &str) -> Option<Goal> {
    if let Some(asked) = link.strip_prefix("phux:do/") {
        return deed(asked);
    }
    let (kind, rest) = link.strip_prefix("phux://")?.split_once('/')?;
    let address = unescaped(rest)?;
    let address = address.trim_end_matches('/');
    match kind {
        "pane" => block(address),
        "session" if !address.is_empty() && block(address).is_none() => {
            Some(Goal::Session(address.to_owned()))
        }
        _ => None,
    }
}

/// The colour that a link gives its words.
pub(super) fn tone_of(link: &str) -> Option<Tone> {
    Some(match link.strip_prefix("phux:as/")? {
        "good" => Tone::Good,
        "warn" => Tone::Warn,
        "bad" => Tone::Bad,
        "busy" => Tone::Busy,
        "quiet" => Tone::Quiet,
        _ => return None,
    })
}

/// `take?task=3&why=late`: the method, and its arguments, all of them texts.
fn deed(asked: &str) -> Option<Goal> {
    let (method, asked) = asked.split_once('?').unwrap_or((asked, ""));
    let is_method = |b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-');
    if method.is_empty() || !method.bytes().all(is_method) {
        return None;
    }
    let mut args = BTreeMap::new();
    for pair in asked.split('&').filter(|_| !asked.is_empty()) {
        let (name, value) = pair.split_once('=')?;
        let name = unescaped(name).filter(|name| !name.is_empty())?;
        if args.insert(name, unescaped(value)?).is_some() {
            return None;
        }
    }
    let method = method.to_owned();
    Some(Goal::Do { method, args })
}

/// `@31`, or `box/@31`.
fn block(address: &str) -> Option<Goal> {
    let (before, number) = address.rsplit_once('@')?;
    let is_number = number.bytes().all(|b| b.is_ascii_digit());
    let number = number.parse().ok().filter(|_| is_number)?;
    let computer = match before {
        "" => None,
        _ => Some(before.strip_suffix('/').filter(|name| !name.is_empty())?),
    };
    Some(Goal::Block {
        computer: computer.map(str::to_owned),
        number,
    })
}

/// With `%41` read as `A`. `None` when that is no text, or has a control
/// character.
pub(super) fn unescaped(text: &str) -> Option<String> {
    let mut said = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let byte = after.get(..2).filter(|_| first == b'%').and_then(hex);
        said.push(byte.unwrap_or(first));
        rest = byte.map_or(after, |_| &after[2..]);
    }
    let said = String::from_utf8(said).ok()?;
    let is_odd = |c| c < ' ' || c == '\u{7f}' || c == char::REPLACEMENT_CHARACTER;
    (!said.contains(is_odd)).then_some(said)
}

fn hex(server: &[u8]) -> Option<u8> {
    let digit = |b: u8| char::from(b).to_digit(16);
    let value = digit(server[0])? * 16 + digit(server[1])?;
    u8::try_from(value).ok()
}

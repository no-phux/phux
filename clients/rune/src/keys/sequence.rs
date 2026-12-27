//! `[rune.keys]` sequences, such as `"ctrl+b>v"`, and the key modes of
//! `[rune.keys.modes.NAME]`: what a key does once a sequence has started,
//! or while a mode is on.

use std::collections::BTreeMap;

use rune::{Key, KeyEvent, PhysicalKeyCode};

use super::Shortcut;

/// What a sequence's last key, or a mode's key, does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    Run(Shortcut),
    /// `"enter-mode:NAME"`.
    EnterMode(String),
    /// `"exit-mode"`.
    ExitMode,
    /// `"none"`: nothing, and the key is still taken.
    Nothing,
}

/// The sequences and modes a window's `[rune.keys]` binds.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Sequences {
    /// Each sequence's keys (two or more), and what its last one does.
    binds: Vec<(Vec<String>, Target)>,
    modes: BTreeMap<String, Vec<(String, Target)>>,
}

/// Where the keys typed so far lead.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Next<'a> {
    /// A whole sequence: run it.
    Done(&'a Target),
    /// The start of one or more: wait for the next key.
    More,
    /// Nothing starts so.
    Miss,
}

/// A key as a sequence or a mode spells it, in Rune's canonical form:
/// `"ctrl+b"`, `"v"`, `"shift+5"`, `"left"`.
pub(crate) fn step(spelled: &str) -> Option<String> {
    let spelled = spelled.trim();
    let mut chars = spelled.chars();
    // A lone character is the key that types it: `V` is Shift-V, as the
    // TUI's keys read.
    let spelled = match (chars.next(), chars.next()) {
        (Some(c), None) => typed_char(c, false),
        _ => spelled.to_owned(),
    };
    Some(spelled.parse::<rune::Shortcut>().ok()?.to_string())
}

/// What a typed character spells: `V` is `shift+v`, `%` is `shift+5`.
fn typed_char(c: char, ctrl: bool) -> String {
    let (key, shifted) = match c {
        '\u{1}'..='\u{1a}' => (char::from(c as u8 + b'`'), false),
        c if c.is_ascii_uppercase() => (c.to_ascii_lowercase(), true),
        c => shifted_symbol(c).map_or((c, false), |key| (key, true)),
    };
    let ctrl = ctrl || c.is_ascii_control();
    let name = match key {
        ' ' => "space".to_owned(),
        key => key.to_string(),
    };
    let mods = [(ctrl, "ctrl+"), (shifted, "shift+")];
    let held = mods.iter().filter(|(on, _)| *on).map(|(_, m)| *m);
    held.chain([name.as_str()]).collect()
}

/// Each shifted symbol and the US key it sits on.
const SHIFTED: [(char, char); 21] = [
    ('!', '1'),
    ('@', '2'),
    ('#', '3'),
    ('$', '4'),
    ('%', '5'),
    ('^', '6'),
    ('&', '7'),
    ('*', '8'),
    ('(', '9'),
    (')', '0'),
    ('_', '-'),
    ('+', '='),
    ('{', '['),
    ('}', ']'),
    ('|', '\\'),
    (':', ';'),
    ('"', '\''),
    ('<', ','),
    ('>', '.'),
    ('?', '/'),
    ('~', '`'),
];

/// The US key a shifted symbol sits on.
fn shifted_symbol(c: char) -> Option<char> {
    SHIFTED
        .iter()
        .find(|(symbol, _)| *symbol == c)
        .map(|(_, key)| *key)
}

/// The step a key press spells, chord or plain typing alike; `None` for a
/// key no sequence can name (a lone modifier). `base` and `physical` as in `typed`.
pub(crate) fn event_step(
    event: &KeyEvent,
    base: Option<char>,
    physical: Option<PhysicalKeyCode>,
) -> Option<String> {
    let mods = event.mods;
    let named = match &event.key {
        Key::Escape => Some("escape"),
        Key::Tab => Some("tab"),
        Key::Backspace => Some("backspace"),
        Key::Delete => Some("delete"),
        _ => None,
    };
    if let Some(name) = named {
        let held = [
            (mods.ctrl, "ctrl+"),
            (mods.alt, "alt+"),
            (mods.shift, "shift+"),
        ];
        let held = held.iter().filter(|(on, _)| *on).map(|(_, m)| *m);
        return step(&held.chain([name]).collect::<String>());
    }
    if let Some(chord) = super::event_chord(&event.key, mods, base, physical) {
        return step(&chord.accelerator());
    }
    let Key::Text(text) = &event.key else {
        return None;
    };
    let mut chars = text.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return None;
    };
    // The key under a shifted symbol, where the platform says which.
    let c = match physical.and_then(super::us_char) {
        Some(key) if mods.shift && !c.is_ascii_alphabetic() => {
            return step(&format!("shift+{key}"));
        }
        _ => c,
    };
    let spelled = typed_char(c, mods.ctrl);
    let spelled = if mods.alt && !spelled.contains("alt+") {
        format!("alt+{spelled}")
    } else {
        spelled
    };
    step(&spelled)
}

/// What `name` runs; `None` for a command this app lacks, as the computer's
/// app reads the same file.
fn target(name: &str) -> Result<Option<Target>, String> {
    Ok(match name {
        "none" => Some(Target::Nothing),
        "exit-mode" => Some(Target::ExitMode),
        name => match name.strip_prefix("enter-mode:") {
            Some("") => return Err("enter-mode needs a mode: enter-mode:NAME".to_owned()),
            Some(mode) => Some(Target::EnterMode(mode.to_owned())),
            None => super::commands::named(name).map(Target::Run),
        },
    })
}

impl Sequences {
    /// The sequences of `[rune.keys]` (keys holding `>`) and its modes,
    /// and a line for each one not understood.
    pub(crate) fn read(keys: &phux_config_core::RuneKeys) -> (Self, Vec<String>) {
        let mut problems = Vec::new();
        let mut binds = Vec::new();
        for (spelled, name) in keys.iter().filter(|(spelled, _)| spelled.contains('>')) {
            let steps: Option<Vec<_>> = spelled.split('>').map(step).collect();
            let Some(steps) = steps.filter(|steps| steps.len() > 1) else {
                problems.push(format!("{spelled}: invalid key sequence"));
                continue;
            };
            match target(name) {
                Ok(target) => binds.extend(target.map(|target| (steps, target))),
                Err(why) => problems.push(format!("{spelled}: {why}")),
            }
        }
        for (keys, _) in &binds {
            if binds
                .iter()
                .any(|(b, _)| b.len() > keys.len() && b.starts_with(keys))
            {
                let at = keys.join(">");
                problems.push(format!("{at}: ambiguous prefix of a longer sequence"));
            }
        }
        let mut modes = BTreeMap::new();
        for (mode, table) in &keys.modes {
            let mut bound = Vec::new();
            for (spelled, name) in table {
                match (step(spelled), target(name)) {
                    (Some(key), Ok(target)) => bound.extend(target.map(|target| (key, target))),
                    (None, _) => problems.push(format!("modes.{mode}.{spelled}: invalid key")),
                    (_, Err(why)) => problems.push(format!("modes.{mode}.{spelled}: {why}")),
                }
            }
            modes.insert(mode.clone(), bound);
        }
        let entered =
            (binds.iter().map(|(_, t)| t)).chain(modes.values().flatten().map(|(_, t)| t));
        for target in entered {
            if let Target::EnterMode(mode) = target
                && !modes.contains_key(mode)
            {
                problems.push(format!("enter-mode:{mode}: no [rune.keys.modes.{mode}]"));
            }
        }
        (Self { binds, modes }, problems)
    }

    /// Whether any key starts a sequence.
    pub(crate) const fn any(&self) -> bool {
        !self.binds.is_empty()
    }

    /// Where `typed` leads: a whole sequence wins over a longer one.
    pub(crate) fn next(&self, typed: &[String]) -> Next<'_> {
        if let Some((_, target)) = self.binds.iter().find(|(keys, _)| keys == typed) {
            return Next::Done(target);
        }
        let starts = |(keys, _): &&(Vec<String>, Target)| {
            keys.len() > typed.len() && keys.starts_with(typed)
        };
        if self.binds.iter().any(|bind| starts(&bind)) {
            Next::More
        } else {
            Next::Miss
        }
    }

    /// The keys mode `name` binds, if there is such a mode.
    pub(crate) fn mode(&self, name: &str) -> Option<&[(String, Target)]> {
        self.modes.get(name).map(Vec::as_slice)
    }

    /// Each sequence that runs `action`, spelled as `[rune.keys]` writes it.
    pub(crate) fn spelled(&self, action: Shortcut) -> impl Iterator<Item = String> + '_ {
        (self.binds.iter())
            .filter(move |(_, target)| *target == Target::Run(action))
            .map(|(keys, _)| keys.join(">"))
    }
}

/// The window's place in a sequence, and the mode that is on.
#[derive(Debug, Default)]
pub(crate) struct Typing {
    /// The keys of a sequence typed so far.
    pub(crate) typed: Vec<String>,
    /// The key mode that is on.
    pub(crate) mode: Option<String>,
}

impl Typing {
    /// Leave the sequence; the mode stays.
    pub(crate) fn cancel(&mut self) -> bool {
        let was = !self.typed.is_empty();
        self.typed.clear();
        was
    }
}

#[cfg(test)]
#[path = "sequence_tests.rs"]
mod tests;

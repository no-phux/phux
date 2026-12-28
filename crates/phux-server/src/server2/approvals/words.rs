//! What a request would do, in words for the person who decides.
//!
//! Names are quoted: whoever asks may have chosen them.

use phux_core::block::{Block, BlockKey, CloseTarget, Op, TabKey};
use phux_core::{SessionKey, escape_command};
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::ModSet;
use phux_protocol::text::{plain_message, quoted};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{BlockCall, Target};
use phux_protocol::v2::terminal::{EVENT, EVENTS, read_event, read_events};
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::creator::StartSummary;

use super::Reach;
use crate::edge2::{Asked, No};
use crate::server2::host::Server;

/// So many are named, and more are counted.
const NAMED: usize = 3;

/// What it reaches, as a grant would name it.
pub(super) fn subjects(reach: &Reach) -> Vec<String> {
    let sessions = reach.sessions.iter().map(|key| format!("session:{key}"));
    let blocks = reach
        .blocks
        .iter()
        .map(|(key, _)| format!("resource:{key}"));
    let all: Vec<_> = sessions.chain(blocks).collect();
    if all.is_empty() {
        return vec!["global".to_owned()];
    }
    all
}

/// A call of a method.
pub(super) fn calls(ask: &BlockCall) -> String {
    match &*ask.to {
        Target::Host => format!("Use {} of this computer", quoted(&ask.method)),
        Target::Creator(name) => {
            format!("Use {} of {}", quoted(&ask.method), quoted(name.as_str()))
        }
        Target::Block(_) => format!("Use {} on", quoted(&ask.method)),
    }
}

/// Whether a key that is called `name` writes this character by itself.
fn is_its_own(plain: u32, name: &str) -> bool {
    let name = name
        .strip_prefix("Digit")
        .unwrap_or(name)
        .to_ascii_lowercase();
    let mut letters = name.chars();
    letters.next().map(u32::from) == Some(plain) && letters.next().is_none()
}

/// What a hand did, as a person reads it.
fn does(event: &InputEvent) -> Option<String> {
    let names = |mods: ModSet| {
        let names: Vec<_> = mods.iter_names().map(|(name, _)| name).collect();
        names.join("+")
    };
    let held = |mods: ModSet| {
        if mods.is_empty() {
            String::new()
        } else {
            format!(" with {}", names(mods))
        }
    };
    let one = |text: &str| escape_command(&[text.to_owned()]);
    Some(match event {
        InputEvent::Key(key) => {
            let (action, name, mods) = (key.action, format!("{:?}", key.key), held(key.mods));
            let used = key.consumed_mods.difference(ModSet::SHIFT);
            let used = if used.is_empty() {
                String::new()
            } else {
                format!(", for its text {}", names(used))
            };
            // For some chords this is what is sent, whatever the key is called.
            let plain = key
                .unshifted_codepoint
                .filter(|plain| !is_its_own(*plain, &name));
            let plain = plain.map_or_else(String::new, |plain| {
                let shown = char::from_u32(plain).map(quoted);
                format!(
                    ", sends it as {}",
                    shown.unwrap_or_else(|| plain.to_string())
                )
            });
            let text = key.text.as_ref();
            let text = text.map_or_else(String::new, |text| format!(": {}", one(text)));
            let part = if key.composing {
                ", part of a character"
            } else {
                ""
            };
            format!("{action:?} {name}{mods}{used}{plain}{part}{text}")
        }
        InputEvent::Mouse(mouse) => {
            let (action, button, mods) = (mouse.action, mouse.button, held(mouse.mods));
            format!("{action:?} {button:?}{mods} at {}, {}", mouse.x, mouse.y)
        }
        InputEvent::Paste(paste) => {
            format!("Paste {}", one(std::str::from_utf8(&paste.data).ok()?))
        }
        InputEvent::Focus(focus) => format!("Focus {focus:?}"),
        _ => return None,
    })
}

/// What an opaque value says. Nobody says yes to what they can't read.
pub(super) fn text_of(value: &wire::Opaque) -> Result<String, No> {
    let said = |all: Vec<InputEvent>| {
        let all: Option<Vec<_>> = all.iter().map(does).collect();
        Some(all?.join("\n"))
    };
    let bytes = &value.bytes;
    let text = match value.format.as_str() {
        EVENT => read_event(bytes).and_then(|event| does(&event)),
        EVENTS => read_events(bytes).and_then(said),
        _ => std::str::from_utf8(bytes).ok().map(plain_message),
    };
    text.ok_or_else(|| {
        let format = quoted(value.format.as_str());
        let why = format!(
            "the owner has to read all of it before a yes, and this {format} is no text; what \
             comes as text or JSON can be approved"
        );
        No::new(ErrorCode::InvalidCommand, "unreadable", why)
    })
}

/// Something of this protocol, as it is written.
pub(super) fn json_of(sent: &impl serde::Serialize) -> String {
    serde_json::to_string(sent).map_or_else(|why| why.to_string(), |text| plain_message(&text))
}

/// All that a change says beside what it does to what: the request itself, and
/// the options that came with it, such as a program to run.
pub(super) fn sent_with(asked: &Asked) -> Result<String, No> {
    let mut all = Vec::new();
    for options in &asked.options {
        all.push(text_of(options)?);
    }
    all.push(json_of(&asked.command.op));
    Ok(all.join("\n"))
}

/// What a start runs, a line for each thing.
pub(super) fn runs(said: &StartSummary) -> String {
    let one = |text: &str| escape_command(&[text.to_owned()]);
    let argv = Some(escape_command(&said.argv)).filter(|argv| !argv.is_empty());
    let folder = said.directory.as_ref();
    let folder = folder.map(|folder| format!("in {}", one(&folder.to_string_lossy())));
    let names = Some(escape_command(&said.env_names)).filter(|names| !names.is_empty());
    let names = names.map(|names| format!("with {names} in its environment"));
    let note = said.note.as_deref().map(one);
    let whole = said.whole.as_deref().map(plain_message);
    let all = [argv, folder, names, note, whole].into_iter().flatten();
    let all: Vec<_> = all.collect();
    if all.is_empty() {
        return "what it was made with, which it does not say".to_owned();
    }
    all.join("\n")
}

impl Server {
    fn session_called(&self, key: SessionKey) -> String {
        let name = self.known.session(key).map(|session| &session.name);
        name.map_or_else(
            || "a session".to_owned(),
            |name| format!("session {}", quoted(name)),
        )
    }

    fn tab_called(&self, key: TabKey) -> String {
        let Some(tab) = self.known.tab(key) else {
            return "a tab".to_owned();
        };
        let session = self.session_called(tab.session);
        let name = tab.name.as_ref();
        name.map_or_else(
            || format!("a tab of {session}"),
            |name| format!("tab {} of {session}", quoted(name)),
        )
    }

    pub(super) fn block_called(&self, key: BlockKey) -> String {
        let Some(block) = self.known.block(key) else {
            return "what is gone".to_owned();
        };
        let (at, session) = (block.alias.0, self.session_called(block.session));
        self.title_of(block).map_or_else(
            || format!("@{at} in {session}"),
            |title| format!("{} (@{at}) in {session}", quoted(title)),
        )
    }

    fn title_of(&self, block: &Block) -> Option<String> {
        let own = block.name.clone();
        own.or_else(|| self.registry.status(block.key).title)
    }

    fn blocks_called(&self, blocks: &[BlockKey]) -> String {
        if blocks.len() > NAMED {
            return format!("{} blocks", blocks.len());
        }
        let blocks: Vec<_> = blocks.iter().map(|key| self.block_called(*key)).collect();
        blocks.join(", ")
    }

    /// `does` to all that it reaches.
    pub(super) fn with_things(&self, does: &str, reach: &Reach) -> String {
        let sessions = reach.sessions.iter().map(|key| self.session_called(*key));
        let blocks: Vec<_> = reach.blocks.iter().map(|(key, _)| *key).collect();
        let blocks = Some(self.blocks_called(&blocks)).filter(|blocks| !blocks.is_empty());
        let things: Vec<_> = sessions.chain(blocks).collect();
        format!("{does} {}", things.join(", "))
            .trim_end()
            .to_owned()
    }

    /// What a close takes with it.
    fn closes(&self, target: CloseTarget, reach: &Reach) -> String {
        let what = match target {
            CloseTarget::Session(key) => self.session_called(key),
            CloseTarget::Tab(key) => self.tab_called(key),
            CloseTarget::Block(key) => self.block_called(key),
        };
        let is_it = |key| target == CloseTarget::Block(key);
        let others = reach.blocks.iter().map(|(key, _)| *key);
        let others: Vec<_> = others.filter(|key| !is_it(*key)).collect();
        if others.is_empty() {
            return what;
        }
        format!("{what} with {}", self.blocks_called(&others))
    }

    /// A change of the records.
    pub(super) fn says_change(&self, op: &Op, reach: &Reach) -> String {
        let to = |name: &Option<String>| {
            let name = name.as_ref();
            name.map_or_else(
                || "to nothing".to_owned(),
                |name| format!("to {}", quoted(name)),
            )
        };
        match op {
            Op::SessionCreate { name, .. } | Op::SessionEnsure { name, .. } => {
                format!("Make session {}", quoted(name))
            }
            Op::SessionRename { session, name } => {
                let what = self.session_called(*session);
                format!("Rename {what} to {}", quoted(name))
            }
            Op::TabOpen { session, .. } => {
                format!("Open a tab in {}", self.session_called(*session))
            }
            Op::TabRename { tab, name } => format!("Rename {} {}", self.tab_called(*tab), to(name)),
            Op::TabMove { tab, to, .. } => {
                let to = self.session_called(*to);
                format!("Move {} to {to}", self.tab_called(*tab))
            }
            Op::Open { .. } => "Open something new".to_owned(),
            Op::Place { block, .. } => format!("Move {}", self.block_called(*block)),
            Op::BlockRename { block, name, .. } => {
                format!("Rename {} {}", self.block_called(*block), to(name))
            }
            Op::Close { target, .. } => format!("Close {}", self.closes(*target, reach)),
            Op::UndoClose { .. } => {
                let closes = self.known.closes();
                let undone = closes.filter(|close| reach.undone.contains(&close.close));
                let undone: Vec<_> = undone
                    .map(|close| self.closes(close.target, reach))
                    .collect();
                format!("Undo the close of {}", undone.join(", "))
            }
            Op::StopRun { block, .. } => format!("Stop {}", self.block_called(*block)),
            Op::RunAgain { block, .. } => format!("Run {} again", self.block_called(*block)),
            _ => self.with_things("Change", reach),
        }
    }
}

#[cfg(test)]
mod tests {
    use phux_protocol::input::key::{KeyAction, KeyEvent, PhysicalKey};
    use phux_protocol::input::mouse::{MouseAction, MouseButton, MouseEvent};
    use phux_protocol::input::paste::{PasteEvent, PasteTrust};
    use phux_protocol::v2::terminal::{event_bytes, events_bytes};

    use super::*;

    fn says(format: &str, bytes: impl Into<Vec<u8>>) -> Result<String, String> {
        text_of(&wire::Opaque::new(format, bytes.into())).map_err(|no| no.refusal.reason)
    }

    #[test]
    fn what_a_hand_does_is_said_in_words() -> Result<(), String> {
        let key = |key, mods, text: Option<&str>| {
            InputEvent::Key(KeyEvent {
                action: KeyAction::Press,
                key,
                mods,
                consumed_mods: ModSet::empty(),
                composing: false,
                text: text.map(str::to_owned),
                unshifted_codepoint: None,
            })
        };
        let paste = |data: &[u8]| {
            InputEvent::Paste(PasteEvent {
                trust: PasteTrust::Untrusted,
                data: data.to_vec(),
            })
        };
        let click = InputEvent::Mouse(MouseEvent {
            action: MouseAction::Press,
            button: MouseButton::Left,
            mods: ModSet::empty(),
            x: 10.5,
            y: 20.0,
        });
        // A key that writes something else than it is called shows both.
        let all = [
            key(PhysicalKey::Enter, ModSet::empty(), Some("a")),
            key(PhysicalKey::C, ModSet::CTRL, None),
            click,
            paste(b"rm x\n\x1b[2J"),
        ];
        let said = says(EVENTS, events_bytes(&all))?;
        let lines: Vec<_> = said.lines().collect();
        assert_eq!(lines.len(), 4, "{said}");
        assert_eq!(lines[0], "Press Enter: a");
        assert_eq!(lines[1], "Press C with CTRL");
        assert_eq!(lines[2], "Press Left at 10.5, 20");
        assert!(lines[3].starts_with("Paste 'rm x\\u{a}\\u{1b}"), "{said}");

        assert_eq!(says(EVENT, event_bytes(&all[0]))?, "Press Enter: a");
        for (format, bytes) in [
            (EVENT, event_bytes(&paste(b"\xff")).to_vec()),
            (EVENTS, b"no events".to_vec()),
            ("image/png", b"\x89PNG".to_vec()),
        ] {
            assert_eq!(says(format, bytes), Err("unreadable".to_owned()));
        }
        assert_eq!(says("text/plain", "ls"), Ok("ls".to_owned()));
        Ok(())
    }

    /// The engine writes the plain character of a key for some chords, and not
    /// its name or its text. Two that write different bytes read differently.
    #[test]
    fn what_a_key_writes_is_said_too() -> Result<(), String> {
        let ctrl_c = |plain: char| {
            InputEvent::Key(KeyEvent {
                action: KeyAction::Press,
                key: PhysicalKey::C,
                mods: ModSet::CTRL,
                consumed_mods: ModSet::empty(),
                composing: false,
                text: Some("C".to_owned()),
                unshifted_codepoint: Some(u32::from(plain)),
            })
        };
        let one = says(EVENT, event_bytes(&ctrl_c('c')))?;
        let other = says(EVENT, event_bytes(&ctrl_c('d')))?;
        assert_ne!(one, other);
        Ok(())
    }
}

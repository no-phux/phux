//! What a person knows a 1.x record by: its number, its name, what runs in it
//! and where it is on screen. Keys mean nothing to anybody.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use phux_core::block::{Alias, Block, BlockKey, Home, Rows, TabKey};
use phux_core::{EntryRef, LaunchSpec, Resource, ResourceKey, SessionKey};
use serde::{Serialize, Serializer};

use super::old::{Old, Strange};
use crate::legacy1::{block_key, tab_key};

/// A key, written as phux writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Text<T>(pub T);

impl<T: fmt::Display> Serialize for Text<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(&self.0)
    }
}

/// A session as it was in 1.x.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionAt {
    /// Its key, the same in 2.0.
    pub key: Text<SessionKey>,
    /// Its name.
    pub name: String,
}

/// A tab as it was in 1.x.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TabAt {
    /// Its key in 2.0.
    pub key: Text<TabKey>,
    /// The name of its session.
    pub session: String,
    /// Its place there, counted from zero as in `work:1`.
    pub at: usize,
    /// Its name.
    pub name: Option<String>,
    /// Whether it was locked.
    pub locked: bool,
}

/// A block, as the pane it was in 1.x.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BlockAt {
    /// Its key, the same in 2.0 unless it is gone.
    pub key: Text<BlockKey>,
    /// Its number in 2.0, which nearly always is the one it had.
    pub number: u32,
    /// Its name.
    pub name: Option<String>,
    /// What it is: the program that runs in it, without its arguments.
    pub what: String,
    /// The name of the session it was in.
    pub session: String,
    /// The first tab it was in, if it was in one.
    pub tab: Option<TabAt>,
}

/// Text from a store with everything written out that could move the cursor,
/// start a line or turn the text around. A long one is cut.
pub(super) struct Shown<'a>(pub(super) &'a str);

/// How much of a text is shown. No program anyone knows is called more.
const SHOWN: usize = 80;

impl fmt::Display for Shown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use fmt::Write as _;
        for c in self.0.chars().take(SHOWN) {
            match c {
                '"' | '\'' | '\\' => f.write_char(c)?,
                c => write!(f, "{}", c.escape_debug())?,
            }
        }
        let is_cut = self.0.chars().nth(SHOWN).is_some();
        f.write_str(if is_cut { "…" } else { "" })
    }
}

/// A name as it is typed: quoted only when it has to be.
struct Typed<'a>(&'a str);

impl fmt::Display for Typed<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let plain = |c: char| c.is_alphanumeric() || "-_.".contains(c);
        if !self.0.is_empty() && self.0.chars().all(plain) {
            f.write_str(self.0)
        } else {
            write!(f, "{:?}", self.0)
        }
    }
}

impl fmt::Display for SessionAt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "session {}", Typed(&self.name))
    }
}

impl fmt::Display for TabAt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "tab {}:{}", Typed(&self.session), self.at)?;
        if let Some(name) = &self.name {
            write!(f, " {name:?}")?;
        }
        if self.locked {
            f.write_str(" (locked)")?;
        }
        Ok(())
    }
}

impl BlockAt {
    /// The block without where it was.
    pub(super) fn alone(&self) -> impl fmt::Display + '_ {
        fmt::from_fn(|f| {
            write!(f, "@{}", self.number)?;
            if let Some(name) = &self.name {
                write!(f, " {name:?}")?;
            }
            write!(f, " ({})", Shown(&self.what))
        })
    }
}

impl fmt::Display for BlockAt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} in ", self.alone())?;
        match &self.tab {
            Some(tab) => write!(f, "{tab}"),
            None => write!(f, "session {}, in no tab", Typed(&self.session)),
        }
    }
}

/// Every name, collected before anything is changed.
pub(super) struct Names {
    sessions: BTreeMap<SessionKey, SessionAt>,
    tabs: BTreeMap<TabKey, TabAt>,
    /// Every tab a pane was in, once for each spot, in the order they are
    /// shown.
    spots: BTreeMap<BlockKey, Vec<TabKey>>,
    blocks: BTreeMap<BlockKey, BlockAt>,
}

impl Names {
    /// `rows` as the reader made them, with their numbers.
    pub(super) fn of(old: &Old, rows: &Rows) -> Self {
        let mut names = Self {
            sessions: BTreeMap::new(),
            tabs: BTreeMap::new(),
            spots: BTreeMap::new(),
            blocks: BTreeMap::new(),
        };
        for session in old.org.sessions() {
            let name = session.name.clone();
            let key = Text(session.key);
            names.sessions.insert(session.key, SessionAt { key, name });
            let layout = session
                .arrangement
                .and_then(|key| old.org.arrangement(&key));
            let groups = layout.map_or(&[][..], |layout| &layout.groups);
            for (at, group) in groups.iter().enumerate() {
                let key = tab_key(session.key, group.id);
                let leaves = group.tree.leaves().into_iter();
                for shown in leaves.flat_map(EntryRef::slot_entries) {
                    if let Some(block) = shown.resource() {
                        names.spots.entry(block_key(block)).or_default().push(key);
                    }
                }
                let tab = TabAt {
                    key: Text(key),
                    session: session.name.clone(),
                    at,
                    name: group.name.clone(),
                    locked: group.locked,
                };
                names.tabs.insert(key, tab);
            }
        }
        // Where a pane on another host is, only the new tabs say.
        for tab in &rows.tabs {
            for block in tab.blocks() {
                names.spots.entry(block).or_insert_with(|| vec![tab.key]);
            }
        }
        let numbers: BTreeMap<_, _> = rows.blocks.iter().map(|b| (b.key, b.alias)).collect();
        for block in &rows.blocks {
            let row = old
                .org
                .resource(&ResourceKey::from_bytes(*block.key.as_bytes()));
            let at = BlockAt {
                key: Text(block.key),
                number: block.alias.0,
                name: row.map_or_else(|| block.name.clone(), |row| row.name.clone()),
                what: what(old, block, row) + &of_pane(block, &numbers),
                session: names
                    .session(row.map_or(block.session, |row| row.session))
                    .name,
                tab: names.spots(block.key).first().copied().cloned(),
            };
            names.blocks.insert(block.key, at);
        }
        names
    }

    pub(super) fn session(&self, key: SessionKey) -> SessionAt {
        let (at, name) = (Text(key), String::new());
        let found = self.sessions.get(&key).cloned();
        found.unwrap_or(SessionAt { key: at, name })
    }

    pub(super) fn tab(&self, key: TabKey) -> Option<TabAt> {
        self.tabs.get(&key).cloned()
    }

    pub(super) fn block(&self, key: BlockKey) -> Option<BlockAt> {
        self.blocks.get(&key).cloned()
    }

    pub(super) fn blocks(&self, keys: impl IntoIterator<Item = BlockKey>) -> Vec<BlockAt> {
        keys.into_iter().filter_map(|key| self.block(key)).collect()
    }

    /// Every tab a block was in, once for each spot.
    pub(super) fn spots(&self, key: BlockKey) -> Vec<&TabAt> {
        let spots = self.spots.get(&key).map_or(&[][..], Vec::as_slice);
        spots.iter().filter_map(|tab| self.tabs.get(tab)).collect()
    }
}

/// Whose conversation it is: by itself it has no name and no place.
fn of_pane(block: &Block, numbers: &BTreeMap<BlockKey, Alias>) -> String {
    let pane = block.runs_in.and_then(|pane| numbers.get(&pane.block));
    pane.map_or_else(String::new, |number| format!(" of {number}"))
}

/// What a person would call it. Never an argument: that can be a secret.
fn what(old: &Old, block: &Block, row: Option<&Resource>) -> String {
    let Some(row) = row else {
        return match &block.home {
            Home::Unmatched { host_name, .. } => format!("a pane on {}", Typed(host_name)),
            _ => "a pane on another host".to_owned(),
        };
    };
    if let Some(Strange::Kind { kind, .. }) = old.strange.get(&row.key) {
        return kind.clone();
    }
    let program = |argv: &[String]| {
        let file = Path::new(argv.first()?).file_name()?;
        Some(file.to_string_lossy().into_owned())
    };
    let named = match &row.launch {
        Some(LaunchSpec::Terminal(launch)) if launch.argv.is_empty() => Some("shell".to_owned()),
        Some(LaunchSpec::Terminal(launch)) => program(&launch.argv),
        Some(LaunchSpec::Process(launch)) => program(&launch.argv),
        Some(LaunchSpec::Agent(launch)) => Some(format!("{} conversation", launch.provider)),
        Some(LaunchSpec::Tree(launch)) => Some(format!("tree of {}", Typed(&launch.target))),
        Some(LaunchSpec::Surface(launch)) => Some(format!("picture of {}", Typed(&launch.target))),
        Some(LaunchSpec::Document(launch)) => Some(launch.content_type.clone()),
        _ => None,
    };
    named.unwrap_or_else(|| row.kind.as_str().replace('-', " "))
}

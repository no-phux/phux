//! What people and programs type to say which block, tab or session, and
//! where to put one.
//!
//! There is one reader for these words. A command line, a tool's arguments
//! and `RESOLVE.words` all go through it, so a sentence means the same
//! wherever it is said.
//!
//! | Words | Mean |
//! | --- | --- |
//! | `self` | The block that is asking |
//! | `left`, `right`, `above`, `below` | What is on that side of it |
//! | `starter` | The block that opened it |
//! | `@7`, `studio/@7` | A block by its number, here or on another host |
//! | `^3fga2c`, `studio/^3fga2c` | A block, tab or session by the start of its key |
//! | `%tests`, `studio/%tests` | A block by its name |
//! | `#build` | Every block with that tag |
//! | `work:logs` | A tab by its name, in a session |
//! | `work` | A session, or a block, by its name |
//!
//! A slash before `@`, `^` or `%` ends the name of a host. What can't be said
//! by its name, such as a block called `a/@b`, still has a key.
//!
//! Reading decides only what was said. Which block that is now, whoever
//! answers `RESOLVE` decides, and never by guessing: a name that fits a
//! session and a block, or two of either, is several matches.

use std::fmt;
use std::str::FromStr;

use super::keys::Alias;
use super::layout::Side;
use crate::ids::{KEY_MIN_PREFIX, KEY_TEXT_LEN};

mod place;

pub use place::{Place, PlaceArgs, PlaceWord};

/// The words that are never a name. No session can be given one.
pub const WORDS: [&str; 6] = ["self", "right", "left", "above", "below", "starter"];

/// Longest name, in bytes.
const MAX_NAME_BYTES: usize = 256;

/// What someone named.
///
/// [`fmt::Display`] writes it the way it is read.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Target {
    /// `self`: the block that is asking.
    Asker,
    /// `starter`: the block that opened the one that is asking.
    Starter,
    /// `right` and the like: what is on that side.
    Beside(Side),
    /// `@7`: a block by its number.
    Number(Option<Host>, Alias),
    /// `^3fga2c`: a block, tab or session by the start of its key.
    Key(Option<Host>, KeyStart),
    /// `%tests`: a block by its name.
    Block(Option<Host>, Name),
    /// `#build`: every block with that tag.
    Tag(Name),
    /// `work:logs`: a tab by its name, in a session by its name.
    Tab(Name, Name),
    /// `work`: whatever has this name.
    Named(Name),
}

/// A host by what it is called here.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Host(Box<str>);

/// A name as it was given: 1 to 256 bytes without control characters.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Name(Box<str>);

/// The first 6 to 26 characters of a key.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KeyStart(Box<str>);

macro_rules! text {
    ($($name:ident)*) => {$(
        impl $name {
            /// The text.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    )*};
}
text! { Host Name KeyStart }

/// Words that say nothing, or something 2.0 does not take. The text says what
/// to write instead.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WordsError {
    /// There are no words.
    #[error("name a block, such as `right`, `@7` or `%tests`")]
    Empty,
    /// `.` meant a session, a pane or the caller, by the command.
    #[error("`.` is not used any more: say `self`, or name a block, tab or session")]
    Dot,
    /// `=` meant whatever had the keyboard before.
    #[error("`=` is not used any more: name a block, tab or session")]
    Equals,
    /// `work:1` counted from 0, and people count from 1.
    #[error(
        "`{0}` counts tabs, which is not done any more: use the tab's name, as in `work:logs`, \
         or its key, as in `^3fga2c`"
    )]
    Counted(String),
    /// Not a number after `@`.
    #[error("`{0}` is not a block's number: write `@7`")]
    Number(String),
    /// Not the start of a key after `^`.
    #[error("`{0}` is not the start of a key: that is `^` and 6 to 26 of a-z and 2-7")]
    Key(String),
    /// One of the six words, not quite as it is written.
    #[error(
        "`{0}` is written `{1}`; if something is called that, name it by its key, as in `^3fga2c`"
    )]
    Nearly(String, &'static str),
    /// Words phux answers with, and does not take.
    #[error("`{0}` says two things: give the side, and the block it starts from as `of`")]
    Answer(String),
    /// Nothing, too much, or something that can't be seen where a name goes.
    #[error("`{0}` has no usable name: 1 to 256 bytes, without control characters")]
    Name(String),
    /// A host is only named before `@`, `^` or `%`.
    #[error("`{0}`: a tag is only looked for on this host")]
    TagElsewhere(String),
    /// Where to start was said, and nothing starts there.
    #[error("`of` goes with left, right, above or below, and `{0}` is none of them")]
    NoStart(Target),
    /// A tool's argument for a place, not quite as it is written.
    #[error("`{0}` is no argument: write `{1}`")]
    Argument(String, &'static str),
    /// A tool's argument for a place that holds something else.
    #[error("`{0}` takes {1}")]
    ArgumentKind(&'static str, &'static str),
    /// `of` with no block after it.
    #[error("`{0}` needs a block after it, such as `@7`")]
    NoBlock(&'static str),
    /// Two blocks to start from.
    #[error("say once where to start, not both `{0}` and `{1}`")]
    TwoStarts(String, String),
    /// Two places for one block.
    #[error("say one place, not both `{0}` and `{1}`")]
    TwoPlaces(PlaceWord, PlaceWord),
    /// A place that takes no block was given one.
    #[error("`{0}` takes no block, and `{1}` was given")]
    PlaceAlone(PlaceWord, String),
    /// `of` without a side or a stack to go with it.
    #[error("`of` says where to start: add left, right, above, below or stack")]
    OnlyStart,
    /// It names something, but not one block.
    #[error("`{0}` names {1}, and this needs one block")]
    NotOneBlock(Target, &'static str),
}

impl WordsError {
    /// A stable word for a program.
    #[must_use]
    pub const fn reason(&self) -> &'static str {
        match self {
            Self::Empty => "no_target",
            Self::Dot | Self::Equals | Self::Counted(_) => "retired_target",
            Self::NotOneBlock(..) => "not_one_block",
            Self::TwoPlaces(..)
            | Self::PlaceAlone(..)
            | Self::OnlyStart
            | Self::TwoStarts(..)
            | Self::NoBlock(_)
            | Self::Argument(..)
            | Self::ArgumentKind(..) => "invalid_place",
            _ => "invalid_target",
        }
    }
}

impl FromStr for Target {
    type Err = WordsError;

    fn from_str(said: &str) -> Result<Self, WordsError> {
        match said {
            "" => return Err(WordsError::Empty),
            "." => return Err(WordsError::Dot),
            "=" => return Err(WordsError::Equals),
            "self" => return Ok(Self::Asker),
            "starter" => return Ok(Self::Starter),
            _ => {}
        }
        if let Some(side) = side(said) {
            return Ok(Self::Beside(side));
        }
        not_a_name(said)?;
        // The last mark after a slash: a host may be called anything.
        let (host, rest) = match host_ends(said) {
            Some(at) => (Some(Host(checked(&said[..at], said)?)), &said[at + 1..]),
            None => (None, said),
        };
        if let Some(target) = marked(rest, host, said)? {
            return Ok(target);
        }
        if said.contains("/#") {
            return Err(WordsError::TagElsewhere(shown(said)));
        }
        let Some((session, tab)) = said.split_once(':') else {
            return Ok(Self::Named(name(said, said)?));
        };
        // `work:1` and `work:1.0`.
        let counts = |c: char| c.is_ascii_digit() || c == '.';
        if tab.starts_with(|c: char| c.is_ascii_digit()) && tab.chars().all(counts) {
            return Err(WordsError::Counted(shown(said)));
        }
        Ok(Self::Tab(name(session, said)?, name(tab, said)?))
    }
}

/// Whether text is made of what keys are made of.
fn is_key(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes.all(|b| b.is_ascii_alphabetic() || (b'2'..=b'7').contains(&b))
}

/// Where the name of a host ends: at the last slash before a mark.
fn host_ends(said: &str) -> Option<usize> {
    let mut slashes = said.rmatch_indices('/');
    let marked = |at: usize| said[at + 1..].starts_with(['@', '^', '%']);
    slashes.find(|(at, _)| marked(*at)).map(|(at, _)| at)
}

/// Refuse what is so close to one of the six words, or to an answer of ours,
/// that it can't be meant as a name.
fn not_a_name(said: &str) -> Result<(), WordsError> {
    let mut parts = said.split_whitespace();
    let first = parts.next().unwrap_or_default();
    let word = WORDS.iter().find(|word| word.eq_ignore_ascii_case(first));
    let Some(word) = word else {
        return Ok(());
    };
    let more = parts.next();
    if more.is_none() {
        return Err(WordsError::Nearly(shown(said), word));
    }
    // `right of self`, `above @7`.
    let to = parts.next().filter(|_| more == Some("of")).or(more);
    let block = to.is_some_and(|to| is_plainly_a_block(to) || to.eq_ignore_ascii_case("of"));
    if side(word).is_some() && block {
        return Err(WordsError::Answer(shown(said)));
    }
    Ok(())
}

/// Whether a word can only name a block: one of the six, or one with a mark.
fn is_plainly_a_block(word: &str) -> bool {
    let marked = word.starts_with(['@', '^', '%', '#']) || host_ends(word).is_some();
    marked || WORDS.contains(&word)
}

/// What was said, short and without anything that could move a cursor.
fn shown(said: &str) -> String {
    const MOST: usize = 60;
    let mut short: String = said.chars().take(MOST).collect();
    if short.len() < said.len() {
        short.push('…');
    }
    short.replace(char::is_control, " ")
}

/// What a mark and the text after it name, or `None` without a mark.
fn marked(text: &str, host: Option<Host>, said: &str) -> Result<Option<Target>, WordsError> {
    let mut rest = text.chars();
    let mark = rest.next();
    let rest = rest.as_str();
    Ok(Some(match mark {
        Some('@') => {
            let digits = !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit());
            let number = rest.parse().ok().filter(|_| digits);
            let number = number.ok_or_else(|| WordsError::Number(shown(said)))?;
            Target::Number(host, Alias(number))
        }
        Some('^') => {
            let long = (KEY_MIN_PREFIX..=KEY_TEXT_LEN).contains(&rest.len());
            if !long || !is_key(rest) {
                return Err(WordsError::Key(shown(said)));
            }
            Target::Key(host, KeyStart(rest.to_ascii_lowercase().into()))
        }
        Some('%') => Target::Block(host, name(rest, said)?),
        Some('#') => Target::Tag(name(rest, said)?),
        _ => return Ok(None),
    }))
}

fn name(text: &str, said: &str) -> Result<Name, WordsError> {
    checked(text, said).map(Name)
}

fn checked(text: &str, said: &str) -> Result<Box<str>, WordsError> {
    let visible = !text.trim().is_empty() && !text.contains(char::is_control);
    if visible && text.len() <= MAX_NAME_BYTES {
        return Ok(text.into());
    }
    Err(WordsError::Name(shown(said)))
}

fn side(word: &str) -> Option<Side> {
    SIDES
        .iter()
        .find(|(name, _)| *name == word)
        .map(|(_, side)| *side)
}

const SIDES: [(&str, Side); 4] = [
    ("left", Side::Left),
    ("right", Side::Right),
    ("above", Side::Above),
    ("below", Side::Below),
];

fn side_word(side: Side) -> &'static str {
    let found = SIDES.iter().find(|(_, other)| *other == side);
    found.map_or("beside", |(name, _)| name)
}

impl Target {
    /// What to say as well when nothing is called this: it may have been
    /// meant in a way 2.0 does not take.
    #[must_use]
    pub fn hint(&self) -> Option<&'static str> {
        let counts = |tab: &str| {
            let end = tab.rsplit_once('.').map(|(_, end)| end);
            end.is_some_and(|end| !end.is_empty() && end.bytes().all(|b| b.is_ascii_digit()))
        };
        match self {
            Self::Named(name) if name.as_str() == "parent" => {
                Some("the block that opened you is `starter`")
            }
            Self::Named(name) if name.as_str().len() == KEY_TEXT_LEN && is_key(name.as_str()) => {
                Some("a key is written with `^` before it")
            }
            Self::Tab(_, tab) if counts(tab.as_str()) => {
                Some("blocks in a tab are not counted any more: use the block's name or number")
            }
            _ => None,
        }
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let on = |f: &mut fmt::Formatter<'_>, host: &Option<Host>| {
            let host = host.as_ref();
            host.map_or(Ok(()), |host| write!(f, "{host}/"))
        };
        match self {
            Self::Asker => f.write_str("self"),
            Self::Starter => f.write_str("starter"),
            Self::Beside(side) => f.write_str(side_word(*side)),
            Self::Number(host, number) => {
                on(f, host)?;
                write!(f, "@{}", number.0)
            }
            Self::Key(host, start) => {
                on(f, host)?;
                write!(f, "^{start}")
            }
            Self::Block(host, name) => {
                on(f, host)?;
                write!(f, "%{name}")
            }
            Self::Tag(tag) => write!(f, "#{tag}"),
            Self::Tab(session, tab) => write!(f, "{session}:{tab}"),
            Self::Named(name) => write!(f, "{name}"),
        }
    }
}

/// A [`Target`], and for a side where to look from.
///
/// This is what `RESOLVE` asks: `words` and `of`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Phrase {
    /// What was named.
    pub target: Target,
    /// Where a side starts, when that is not the block that is asking.
    pub of: Option<Target>,
}

impl Phrase {
    /// Read words, and where they start if that was said.
    ///
    /// # Errors
    ///
    /// [`WordsError`] says what to write instead.
    pub fn read(words: &str, of: Option<&str>) -> Result<Self, WordsError> {
        let target: Target = words.parse()?;
        let of: Option<Target> = of.map(str::parse).transpose()?;
        if of.is_some() && !matches!(target, Target::Beside(_)) {
            return Err(WordsError::NoStart(target));
        }
        Ok(Self { target, of })
    }

    /// Whether what it means depends on who is asking. It then can't be
    /// answered for a caller nobody confirmed, nor by another host.
    #[must_use]
    pub fn is_about_the_asker(&self) -> bool {
        let asks =
            |target: &Target| matches!(target, Target::Asker | Target::Starter | Target::Beside(_));
        self.of.as_ref().map_or_else(|| asks(&self.target), asks)
    }

    /// The same, for something that takes exactly one block. A name may
    /// still be a session's; only whoever looks it up can tell.
    ///
    /// # Errors
    ///
    /// [`WordsError::NotOneBlock`] for a tag or a tab.
    pub fn one_block(self) -> Result<Self, WordsError> {
        for target in std::iter::once(&self.target).chain(&self.of) {
            let what = match target {
                Target::Tag(_) => "every block with a tag",
                Target::Tab(..) => "a tab",
                _ => continue,
            };
            return Err(WordsError::NotOneBlock(target.clone(), what));
        }
        Ok(self)
    }
}

impl From<Target> for Phrase {
    fn from(target: Target) -> Self {
        Self { target, of: None }
    }
}

impl fmt::Display for Phrase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.target)?;
        let of = self.of.as_ref();
        of.map_or(Ok(()), |of| write!(f, " of {of}"))
    }
}

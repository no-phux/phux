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

use schemars::JsonSchema;
use serde::Deserialize;

use super::keys::Alias;
use super::layout::Side;
use crate::ids::{KEY_MIN_PREFIX, KEY_TEXT_LEN};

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
    /// Nothing, too much, or something that can't be seen where a name goes.
    #[error("`{0}` has no usable name: 1 to 256 bytes, without control characters")]
    Name(String),
    /// A host is only named before `@`, `^` or `%`.
    #[error("`{0}`: a tag is only looked for on this host")]
    TagElsewhere(String),
    /// Where to start was said, and nothing starts there.
    #[error("`of` goes with left, right, above or below, and `{0}` is none of them")]
    NoStart(Target),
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
            Self::TwoPlaces(..) | Self::PlaceAlone(..) | Self::OnlyStart => "invalid_place",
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
        // The last mark after a slash: a host may be called anything.
        let slash = said
            .rmatch_indices('/')
            .find(|(at, _)| said[at + 1..].starts_with(['@', '^', '%']));
        let (host, rest) = match slash {
            Some((at, _)) => (Some(Host(checked(&said[..at], said)?)), &said[at + 1..]),
            None => (None, said),
        };
        if let Some(target) = marked(rest, host, said)? {
            return Ok(target);
        }
        if said.contains("/#") {
            return Err(WordsError::TagElsewhere(said.to_owned()));
        }
        let Some((session, tab)) = said.split_once(':') else {
            return Ok(Self::Named(name(said, said)?));
        };
        // `work:1` and `work:1.0`.
        let counts = |c: char| c.is_ascii_digit() || c == '.';
        if tab.starts_with(|c: char| c.is_ascii_digit()) && tab.chars().all(counts) {
            return Err(WordsError::Counted(said.to_owned()));
        }
        Ok(Self::Tab(name(session, said)?, name(tab, said)?))
    }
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
            let number = number.ok_or_else(|| WordsError::Number(said.to_owned()))?;
            Target::Number(host, Alias(number))
        }
        Some('^') => {
            let long = (KEY_MIN_PREFIX..=KEY_TEXT_LEN).contains(&rest.len());
            let digit = |b: u8| b.is_ascii_alphabetic() || (b'2'..=b'7').contains(&b);
            if !long || !rest.bytes().all(digit) {
                return Err(WordsError::Key(said.to_owned()));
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
    Err(WordsError::Name(said.replace(char::is_control, " ")))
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
        let what = match &self.target {
            Target::Tag(_) => "every block with a tag",
            Target::Tab(..) => "a tab",
            _ => return Ok(self),
        };
        Err(WordsError::NotOneBlock(self.target, what))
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

/// Where to put a block.
///
/// [`fmt::Display`] is what an answer says about it: `right of self`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Place {
    /// On a side of a block's spot.
    Beside(Side, Phrase),
    /// Behind a block, in its spot.
    Stack(Phrase),
    /// In a tab of its own.
    NewTab,
    /// In no tab.
    Detached,
}

/// One word for a place, before the block it goes with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlaceWord {
    /// `--right`, `right_of` and the other sides.
    Side(Side),
    /// `--stack`, `stack_with`.
    Stack,
    /// `--tab`, `new_tab`.
    Tab,
    /// `--detached`, `detached`.
    Detached,
}

impl fmt::Display for PlaceWord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Side(side) => side_word(*side),
            Self::Stack => "stack",
            Self::Tab => "tab",
            Self::Detached => "detached",
        })
    }
}

impl Place {
    /// Read the places that were said, each with the block given to it, and
    /// where that starts. `None` when none was.
    ///
    /// Without a block, a side or a stack is the asker's own, or that of
    /// `of`.
    ///
    /// # Errors
    ///
    /// [`WordsError`] for more than one place, or for words that name no
    /// single block.
    pub fn read<'a>(
        said: impl IntoIterator<Item = (PlaceWord, Option<&'a str>)>,
        of: Option<&str>,
    ) -> Result<Option<Self>, WordsError> {
        let mut said = said.into_iter();
        let Some((word, block)) = said.next() else {
            return of.map_or(Ok(None), |_| Err(WordsError::OnlyStart));
        };
        if let Some((other, _)) = said.next() {
            return Err(WordsError::TwoPlaces(word, other));
        }
        let near = || match (block, of) {
            (None, None) => Ok(Target::Asker.into()),
            (None, Some(of)) => Phrase::read(of, None)?.one_block(),
            (Some(block), of) => Phrase::read(block, of)?.one_block(),
        };
        Ok(Some(match word {
            PlaceWord::Side(side) => Self::Beside(side, near()?),
            PlaceWord::Stack => Self::Stack(near()?),
            PlaceWord::Tab | PlaceWord::Detached => {
                if let Some(given) = block.or(of) {
                    return Err(WordsError::PlaceAlone(word, given.to_owned()));
                }
                if word == PlaceWord::Tab {
                    Self::NewTab
                } else {
                    Self::Detached
                }
            }
        }))
    }

    /// The block it is about, if it is about one.
    #[must_use]
    pub const fn near(&self) -> Option<&Phrase> {
        match self {
            Self::Beside(_, near) | Self::Stack(near) => Some(near),
            Self::NewTab | Self::Detached => None,
        }
    }
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Beside(side @ (Side::Left | Side::Right), near) => {
                write!(f, "{} of {near}", side_word(*side))
            }
            Self::Beside(side, near) => write!(f, "{} {near}", side_word(*side)),
            Self::Stack(near) => write!(f, "in a stack with {near}"),
            Self::NewTab => f.write_str("in a new tab"),
            Self::Detached => f.write_str("in no tab"),
        }
    }
}

/// A place as a tool's arguments say it: `{"right_of": "self"}`.
///
/// A tool puts these beside its own arguments.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PlaceArgs {
    /// Put it right of this block. `self` is the block you run in.
    pub right_of: Option<String>,
    /// Put it left of this block.
    pub left_of: Option<String>,
    /// Put it above this block.
    pub above: Option<String>,
    /// Put it below this block.
    pub below: Option<String>,
    /// Put it behind this block, in the same spot.
    pub stack_with: Option<String>,
    /// Put it in a tab of its own.
    pub new_tab: bool,
    /// Put it in no tab.
    pub detached: bool,
    /// When the block above is itself a side, such as `right`: the block that
    /// side starts from. Left out, it starts from `self`.
    pub of: Option<String>,
}

impl PlaceArgs {
    /// Read them.
    ///
    /// # Errors
    ///
    /// As [`Place::read`].
    pub fn read(&self) -> Result<Option<Place>, WordsError> {
        let near = [
            (PlaceWord::Side(Side::Right), &self.right_of),
            (PlaceWord::Side(Side::Left), &self.left_of),
            (PlaceWord::Side(Side::Above), &self.above),
            (PlaceWord::Side(Side::Below), &self.below),
            (PlaceWord::Stack, &self.stack_with),
        ];
        let near = near.into_iter();
        let near = near.filter_map(|(word, block)| Some((word, Some(block.as_deref()?))));
        let alone = [
            (PlaceWord::Tab, self.new_tab),
            (PlaceWord::Detached, self.detached),
        ];
        let alone = alone.into_iter().filter(|(_, said)| *said);
        Place::read(
            near.chain(alone.map(|(word, _)| (word, None))),
            self.of.as_deref(),
        )
    }
}

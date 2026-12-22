//! Where to put a block: the words for it, as a command's arguments and as a
//! tool's.

use std::fmt;

use schemars::JsonSchema;
use serde_json::{Map, Value};

use super::{Phrase, Target, WordsError, is_plainly_a_block, shown, side_word};
use crate::v2::layout::Side;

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
                    return Err(WordsError::PlaceAlone(word, shown(given)));
                }
                if word == PlaceWord::Tab {
                    Self::NewTab
                } else {
                    Self::Detached
                }
            }
        }))
    }

    /// Take the places out of a command's arguments, and leave the others as
    /// they are and in order.
    ///
    /// | Argument | Takes |
    /// | --- | --- |
    /// | `--right`, `--left`, `--above`, `--below`, `--stack` | The word after it, only when that can be nothing but a block: one of [`WORDS`](super::WORDS), or one with a mark. `--right=work` takes any |
    /// | `--right-of`, `--left-of`, `--stack-with`, `--of` | Always the word after it, unless that is another argument |
    /// | `--tab`, `--detached` | Nothing |
    ///
    /// So `--right claude` leaves `claude` to be opened, on the right of the
    /// one who asks. Everything after `--` is left alone.
    ///
    /// # Errors
    ///
    /// As [`Self::read`].
    pub fn take<'a>(
        args: impl IntoIterator<Item = &'a str>,
    ) -> Result<(Option<Self>, Vec<&'a str>), WordsError> {
        let mut args = args.into_iter().peekable();
        let (mut said, mut of, mut rest) = (Vec::new(), None, Vec::new());
        while let Some(arg) = args.next() {
            if arg == "--" {
                rest.push(arg);
                rest.extend(args);
                break;
            }
            let (flag, given) = match arg.split_once('=') {
                Some((flag, given)) => (flag, Some(given)),
                None => (arg, None),
            };
            let Some((name, takes, word)) = FLAGS.iter().find(|(name, ..)| *name == flag) else {
                rest.push(arg);
                continue;
            };
            let block = match takes {
                _ if given.is_some() => given,
                Takes::Always => {
                    let block = args.next().filter(|block| !block.starts_with("--"));
                    Some(block.ok_or(WordsError::NoBlock(name))?)
                }
                Takes::Blocks => args.next_if(|next| is_plainly_a_block(next)),
                Takes::Nothing => None,
            };
            match word {
                Some(word) => said.push((*word, block)),
                None => match (of, block) {
                    (Some(one), Some(two)) => {
                        return Err(WordsError::TwoStarts(shown(one), shown(two)));
                    }
                    _ => of = block,
                },
            }
        }
        Ok((Self::read(said, of)?, rest))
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

/// Whether an argument takes the word after it.
enum Takes {
    Always,
    /// Only what can be nothing but a block.
    Blocks,
    Nothing,
}

/// The arguments [`Place::take`] knows. The one without a place is `--of`.
const FLAGS: [(&str, Takes, Option<PlaceWord>); 11] = [
    ("--right", Takes::Blocks, Some(PlaceWord::Side(Side::Right))),
    ("--left", Takes::Blocks, Some(PlaceWord::Side(Side::Left))),
    ("--above", Takes::Blocks, Some(PlaceWord::Side(Side::Above))),
    ("--below", Takes::Blocks, Some(PlaceWord::Side(Side::Below))),
    ("--stack", Takes::Blocks, Some(PlaceWord::Stack)),
    (
        "--right-of",
        Takes::Always,
        Some(PlaceWord::Side(Side::Right)),
    ),
    (
        "--left-of",
        Takes::Always,
        Some(PlaceWord::Side(Side::Left)),
    ),
    ("--stack-with", Takes::Always, Some(PlaceWord::Stack)),
    ("--of", Takes::Always, None),
    ("--tab", Takes::Nothing, Some(PlaceWord::Tab)),
    ("--detached", Takes::Nothing, Some(PlaceWord::Detached)),
];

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

/// The arguments a tool takes for a place: `{"right_of": "self"}`.
///
/// This is only their schema. They are read with [`Self::take`], which leaves
/// a tool nothing to forget: a type a tool could put beside its own would
/// skip a misspelled one, and the block would open in no tab.
#[derive(Debug, Clone, Default, PartialEq, Eq, JsonSchema)]
#[schemars(deny_unknown_fields)]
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
    pub new_tab: Option<bool>,
    /// Put it in no tab.
    pub detached: Option<bool>,
    /// When the block above is itself a side, such as `right`: the block that
    /// side starts from. Left out, it starts from `self`.
    pub of: Option<String>,
}

/// The arguments that name a block, and those that are only said.
const NEAR: [(&str, PlaceWord); 5] = [
    ("right_of", PlaceWord::Side(Side::Right)),
    ("left_of", PlaceWord::Side(Side::Left)),
    ("above", PlaceWord::Side(Side::Above)),
    ("below", PlaceWord::Side(Side::Below)),
    ("stack_with", PlaceWord::Stack),
];
const ALONE: [(&str, PlaceWord); 2] = [
    ("new_tab", PlaceWord::Tab),
    ("detached", PlaceWord::Detached),
];

/// What someone may write instead of an argument.
const NEARLY: [(&str, &str); 8] = [
    ("right", "right_of"),
    ("left", "left_of"),
    ("above_of", "above"),
    ("below_of", "below"),
    ("stack", "stack_with"),
    ("tab", "new_tab"),
    ("place", "right_of"),
    ("side", "right_of"),
];

impl PlaceArgs {
    /// Take the place out of a tool's arguments. What is left is the tool's
    /// own; it must refuse any it does not know.
    ///
    /// # Errors
    ///
    /// As [`Place::read`], and for an argument that is nearly one of these.
    pub fn take(args: &mut Map<String, Value>) -> Result<Option<Place>, WordsError> {
        let known = |name: &str| {
            let mut all = NEAR.iter().chain(&ALONE).map(|(name, _)| *name);
            all.any(|other| other == name) || name == "of"
        };
        for name in args.keys().filter(|name| !known(name)) {
            let plain = name.to_ascii_lowercase().replace('-', "_");
            let nearly = NEARLY.iter().find(|(nearly, _)| *nearly == plain);
            let right = nearly.map(|(_, right)| *right).or_else(|| {
                let mut all = NEAR.iter().chain(&ALONE).map(|(name, _)| *name);
                all.find(|name| *name == plain)
            });
            if let Some(right) = right {
                return Err(WordsError::Argument(shown(name), right));
            }
        }
        let mut said = Vec::new();
        for (name, word) in NEAR {
            if let Some(block) = text(args, name)? {
                said.push((word, Some(block)));
            }
        }
        for (name, word) in ALONE {
            match args.remove(name) {
                None | Some(Value::Null | Value::Bool(false)) => {}
                Some(Value::Bool(true)) => said.push((word, None)),
                Some(_) => return Err(WordsError::ArgumentKind(name, "true or false")),
            }
        }
        let of = text(args, "of")?;
        let said = said.iter().map(|(word, block)| (*word, block.as_deref()));
        Place::read(said, of.as_deref())
    }
}

fn text(args: &mut Map<String, Value>, name: &'static str) -> Result<Option<String>, WordsError> {
    match args.remove(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text)),
        Some(_) => Err(WordsError::ArgumentKind(name, "text that names a block")),
    }
}

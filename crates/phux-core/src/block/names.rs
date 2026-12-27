//! Names a creator or a plugin chooses. They are open strings, not enums:
//! a valid name nobody knows is ordinary data, and nothing in core may
//! match on one.

use std::fmt;

use serde::{Deserialize, Serialize, Serializer};
use thiserror::Error;

/// Why a name was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum NameError {
    /// The name's length in bytes is outside its range.
    #[error("must be {min} to {max} bytes, got {got}")]
    Length {
        /// Fewest bytes.
        min: usize,
        /// Most bytes.
        max: usize,
        /// Bytes given.
        got: usize,
    },
    /// The name does not have the required form.
    #[error("must be {0}")]
    Form(&'static str),
}

const fn check_length(text: &str, min: usize, max: usize) -> Result<(), NameError> {
    let got = text.len();
    if got < min || got > max {
        return Err(NameError::Length { min, max, got });
    }
    Ok(())
}

/// Lowercase letters and digits, in groups joined by single hyphens.
fn is_kebab(text: &str) -> bool {
    text.split('-').all(|group| {
        !group.is_empty()
            && group
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    })
}

fn check_creator(text: &str) -> Result<(), NameError> {
    check_length(text, 3, 128)?;
    let part = |part: &str| part.starts_with(|c: char| c.is_ascii_lowercase()) && is_kebab(part);
    if text.contains('.') && text.split('.').all(part) {
        return Ok(());
    }
    Err(NameError::Form(
        "two or more dot-separated kebab-case parts, each starting with a letter",
    ))
}

fn check_flavor(text: &str) -> Result<(), NameError> {
    check_length(text, 1, 64)?;
    if is_kebab(text) {
        return Ok(());
    }
    Err(NameError::Form("kebab-case"))
}

/// The manifest id rule (`normalize_id` in `phux-config`), without its
/// trimming.
fn check_plugin(text: &str) -> Result<(), NameError> {
    check_length(text, 1, 120)?;
    let allowed = |b: u8| b.is_ascii_alphanumeric() || b"_-:.".contains(&b);
    let reserved = text.eq_ignore_ascii_case("server") || text.bytes().all(|b| b == b'.');
    if text.bytes().all(allowed) && !reserved {
        return Ok(());
    }
    Err(NameError::Form("a plugin manifest id"))
}

const fn check_external(text: &str) -> Result<(), NameError> {
    check_length(text, 1, 256)
}

/// A tag, as 1.x stores one and as `#tag` can name one: 1 to 256 bytes, not
/// blank, and no control character. The same rule as a block's own name.
fn check_tag(text: &str) -> Result<(), NameError> {
    check_length(text, 1, crate::session::MAX_NAME_BYTES)?;
    if !text.trim().is_empty() && !text.chars().any(char::is_control) {
        return Ok(());
    }
    Err(NameError::Form("not blank, and free of control characters"))
}

macro_rules! name {
    ($(#[$doc:meta])* $name:ident, $check:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize)]
        #[serde(try_from = "String")]
        pub struct $name(Box<str>);

        impl $name {
            /// Check `text` and wrap it.
            ///
            /// # Errors
            ///
            /// [`NameError`] when `text` breaks the rule above.
            pub fn new(text: impl Into<Box<str>>) -> Result<Self, NameError> {
                let text = text.into();
                $check(&text)?;
                Ok(Self(text))
            }

            /// The text.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(&self.0)
            }
        }

        impl TryFrom<String> for $name {
            type Error = NameError;

            fn try_from(text: String) -> Result<Self, Self::Error> {
                Self::new(text)
            }
        }

        impl std::str::FromStr for $name {
            type Err = NameError;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                Self::new(text)
            }
        }

        impl From<$name> for String {
            fn from(name: $name) -> Self {
                name.0.into()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

name!(
    /// Who makes a block: `phux.terminal`, `acme.board`.
    ///
    /// 3 to 128 bytes: two or more dot-separated kebab-case parts, each
    /// starting with a letter. `phux.` is reserved for first-party creators;
    /// registration enforces that, not this type.
    CreatorName,
    check_creator
);
name!(
    /// A preset a creator offers: `shell`, `mirror`. 1 to 64 bytes,
    /// kebab-case.
    FlavorName,
    check_flavor
);
name!(
    /// A creator's own id for something: 1 to 256 bytes of its choosing.
    /// Core compares it and never reads meaning into it.
    ExternalId,
    check_external
);
name!(
    /// A plugin's manifest id: 1 to 120 ASCII letters, digits, `_`, `-`,
    /// `:` or `.`; neither `server` nor only dots.
    PluginId,
    check_plugin
);
name!(
    /// A tag on a block: what `#build` names. 1 to 256 bytes, not blank,
    /// and no control character. The same rule as a block's own name, which
    /// is what 1.x tags are checked against when they are read back.
    TagName,
    check_tag
);

/// The exact preset that made a block, and who contributed it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FlavorRef {
    /// The creator.
    pub creator: CreatorName,
    /// Its preset.
    pub flavor: FlavorName,
    /// The plugin that contributed the flavor, if not the creator itself.
    pub from: Option<PluginId>,
    /// The flavor of the creator's own that a contributed one stands on: its
    /// facts and outputs. Absent when `flavor` is the creator's own.
    ///
    /// The server checks that the creator declares it when the block opens.
    /// It never changes for that block, so a block whose plugin is gone goes
    /// on under its own flavor name.
    #[serde(default)]
    pub base: Option<FlavorName>,
}

impl FlavorRef {
    /// The flavor of the creator's own that this one is or stands on.
    #[must_use]
    pub fn stands_on(&self) -> &FlavorName {
        self.base.as_ref().unwrap_or(&self.flavor)
    }
}

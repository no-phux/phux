//! Short names and byte bodies the contract passes around.

use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use bytes::Bytes;
use phux_core::block::NameError;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A short name a creator chose: a format, an output, a method, an event.
///
/// 1 to 128 visible ASCII characters. The text is shared, so naming a format
/// on every key a person types costs no allocation.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Tag(Arc<str>);

impl Tag {
    /// Check `text` and wrap it.
    ///
    /// # Errors
    ///
    /// [`NameError`] when `text` breaks the rule above.
    pub fn new(text: impl AsRef<str>) -> Result<Self, NameError> {
        let text = text.as_ref();
        check_length(text, 128)?;
        if text.bytes().all(|b| b.is_ascii_graphic()) {
            return Ok(Self(text.into()));
        }
        Err(NameError::Form("visible ASCII without spaces"))
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Names a question, unique within its run: 1 to 128 bytes without control
/// characters.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AskId(Arc<str>);

impl AskId {
    /// Check `text` and wrap it.
    ///
    /// # Errors
    ///
    /// [`NameError`] when `text` breaks the rule above.
    pub fn new(text: impl AsRef<str>) -> Result<Self, NameError> {
        let text = text.as_ref();
        check_length(text, 128)?;
        if text.chars().any(char::is_control) {
            return Err(NameError::Form("free of control characters"));
        }
        Ok(Self(text.into()))
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

const fn check_length(text: &str, max: usize) -> Result<(), NameError> {
    let got = text.len();
    if got == 0 || got > max {
        return Err(NameError::Length { min: 1, max, got });
    }
    Ok(())
}

macro_rules! text {
    ($name:ident) => {
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Debug::fmt(self.as_str(), f)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl std::str::FromStr for $name {
            type Err = NameError;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                Self::new(text)
            }
        }

        impl PartialEq<str> for $name {
            fn eq(&self, other: &str) -> bool {
                self.as_str() == other
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(self.as_str())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let text = String::deserialize(d)?;
                Self::new(text).map_err(serde::de::Error::custom)
            }
        }
    };
}

text!(Tag);
text!(AskId);

/// Bytes only a creator and its clients understand.
///
/// Printing one shows its size and never its bytes: they hold what people
/// type and what private conversations say. In a text message they are
/// base64.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct Body(pub Bytes);

impl fmt::Debug for Body {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} bytes", self.0.len())
    }
}

impl Deref for Body {
    type Target = Bytes;

    fn deref(&self) -> &Bytes {
        &self.0
    }
}

impl<T: Into<Bytes>> From<T> for Body {
    fn from(bytes: T) -> Self {
        Self(bytes.into())
    }
}

impl Serialize for Body {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        super::text::base64::serialize(&self.0, s)
    }
}

impl<'de> Deserialize<'de> for Body {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        super::text::base64::deserialize(d).map(Self)
    }
}
